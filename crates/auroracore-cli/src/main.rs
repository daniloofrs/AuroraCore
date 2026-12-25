use auroracore_cli::args::{parse_args, CliCommand, USAGE};
use auroracore_hw::model::ThermalMode;
use auroracore_ipc::config::{FanConfigEntry, GameProfileRule};
use auroracore_ipc::messages::{IpcRequest, IpcResponse, ServiceStatus};
use auroracore_ipc::pipe::send_request;
use std::fmt::Write as _;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(
        args.as_slice(),
        [flag] if flag == "--help" || flag == "-h" || flag == "help"
    ) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }

    let cmd = match parse_args(&args) {
        Ok(cmd) => cmd,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    };

    if let CliCommand::ProfileAdd {
        tcc: Some(_), ..
    } = &cmd
    {
        eprintln!(
            "note: per-game TCC offset is not stored by GameProfileRule in IPC v1; applying mode rule only"
        );
    }

    if let Some(exit) = handle_v2_command(&cmd) {
        return exit;
    }

    let req = command_to_request(&cmd);
    let mut resp = match send_request(&req) {
        Ok(resp) => resp,
        Err(err) => {
            eprintln!("IPC error: {err}");
            return ExitCode::FAILURE;
        }
    };

    if matches!(cmd, CliCommand::Status { .. }) {
        if let IpcResponse::Status(ref mut status) = resp {
            if status.snapshot.gpu.is_none() {
                status.snapshot.gpu = auroracore_hw::nvml::read_gpu_report();
            }
        }
    }

    match render_response(&cmd, resp) {
        Ok(output) => {
            if !output.is_empty() {
                println!("{output}");
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}

fn command_to_request(cmd: &CliCommand) -> IpcRequest {
    match cmd {
        CliCommand::Status { .. } | CliCommand::ProfileList => IpcRequest::GetStatus,
        CliCommand::SetMode(mode) => IpcRequest::SetThermalMode(*mode),
        CliCommand::GModeSet(enable) => IpcRequest::SetGMode(*enable),
        CliCommand::GModeToggle => IpcRequest::ToggleGMode,
        CliCommand::SetFan { fan_id, mode } => IpcRequest::SetFanConfig(FanConfigEntry {
            fan_id: *fan_id,
            sensor_id: None,
            mode: mode.clone(),
            hysteresis_percent: 3,
        }),
        CliCommand::SetTcc(offset) => IpcRequest::SetTccOffset(*offset),
        CliCommand::SetBoost(enable) => IpcRequest::SetIntelBoost(*enable),
        CliCommand::SetMux(enable) => IpcRequest::SetMuxSwitch(*enable),
        CliCommand::SetTouchpadBacklight(enable) => IpcRequest::SetTouchpadBacklight(*enable),
        CliCommand::SetBootSound(enable) => IpcRequest::SetBootSound(*enable),
        CliCommand::ProfileAdd {
            exe,
            ac_mode,
            dc_mode,
            ..
        } => IpcRequest::UpsertGameRule(GameProfileRule {
            exe_name: exe.clone(),
            thermal_mode: *ac_mode,
            dc_mode: Some(*dc_mode),
            g_mode: *ac_mode == ThermalMode::GMode,
            enabled: true,
        }),
        CliCommand::ProfileRemove(exe) => IpcRequest::RemoveGameRule(exe.clone()),
        _ => unreachable!("v2 command handled before command_to_request"),
    }
}

fn handle_v2_command(cmd: &CliCommand) -> Option<ExitCode> {
    match cmd {
        CliCommand::GpuOcStatus => {
            let live = auroracore_hw::nvapi::read_gpu_oc_state();
            let saved = match send_request(&IpcRequest::GetStatus) {
                Ok(IpcResponse::Status(s)) => {
                    Some((s.config.gpu_core_offset_mhz, s.config.gpu_mem_offset_mhz))
                }
                _ => None,
            };
            match live {
                Some(state) => {
                    println!(
                        "GPU OC supported: {} | Core: {:+} MHz ({}..={}) | Mem: {:+} MHz ({}..={})",
                        state.supported,
                        state.core_offset_mhz,
                        state.core_range.min_mhz,
                        state.core_range.max_mhz,
                        state.mem_offset_mhz,
                        state.mem_range.min_mhz,
                        state.mem_range.max_mhz
                    );
                }
                None => println!("GPU OC: unavailable (nvapi64.dll not loaded or unsupported)"),
            }
            if let Some((c, m)) = saved {
                println!("Saved config offsets: Core {:+} MHz, Mem {:+} MHz", c, m);
            }
            Some(ExitCode::SUCCESS)
        }
        CliCommand::GpuOcSet { core_mhz, mem_mhz } => {
            Some(apply_and_persist_gpu_oc(*core_mhz, *mem_mhz))
        }
        CliCommand::GpuOcReset => Some(apply_and_persist_gpu_oc(0, 0)),
        CliCommand::GpuOcApplySaved => {
            let (core, mem) = match send_request(&IpcRequest::GetStatus) {
                Ok(IpcResponse::Status(s)) => {
                    (s.config.gpu_core_offset_mhz, s.config.gpu_mem_offset_mhz)
                }
                Ok(IpcResponse::Error(e)) => {
                    eprintln!("service error: {e}");
                    return Some(ExitCode::FAILURE);
                }
                Err(e) => {
                    eprintln!("IPC error: {e}");
                    return Some(ExitCode::FAILURE);
                }
                _ => return Some(ExitCode::FAILURE),
            };
            if core == 0 && mem == 0 {
                return Some(ExitCode::SUCCESS);
            }
            match auroracore_hw::nvapi::apply_gpu_oc_offsets(core, mem) {
                Ok(state) => {
                    println!(
                        "Applied saved GPU OC: Core {:+} MHz, Mem {:+} MHz",
                        state.core_offset_mhz, state.mem_offset_mhz
                    );
                    Some(ExitCode::SUCCESS)
                }
                Err(e) => {
                    eprintln!("NvAPI error: {e}");
                    Some(ExitCode::FAILURE)
                }
            }
        }
        CliCommand::ScanGames { json } => {
            let games = auroracore_hw::games::scan_installed_games();
            if *json {
                match serde_json::to_string_pretty(&games) {
                    Ok(out) => println!("{out}"),
                    Err(e) => {
                        eprintln!("JSON error: {e}");
                        return Some(ExitCode::FAILURE);
                    }
                }
            } else if games.is_empty() {
                println!("(no installed games found)");
            } else {
                for g in games {
                    println!("{}\t[{:?}]\t{}", g.name, g.launcher, g.exe_name);
                }
            }
            Some(ExitCode::SUCCESS)
        }
        CliCommand::Overlay { close } => {
            let Ok(exe) = std::env::current_exe() else {
                eprintln!("failed to resolve current exe");
                return Some(ExitCode::FAILURE);
            };
            let Some(overlay) = exe.parent().map(|d| d.join("auroracore-overlay.exe")) else {
                return Some(ExitCode::FAILURE);
            };
            let mut proc = std::process::Command::new(overlay);
            if *close {
                proc.arg("--close");
            }
            match proc.spawn() {
                Ok(_) => {
                    println!("OK");
                    Some(ExitCode::SUCCESS)
                }
                Err(e) => {
                    eprintln!("failed to launch auroracore-overlay.exe: {e}");
                    Some(ExitCode::FAILURE)
                }
            }
        }
        CliCommand::FxList => {
            let devs = auroracore_hw::alienfx::enumerate_devices();
            if devs.is_empty() {
                println!("(no VID_187C AlienFX HID devices detected)");
            } else {
                for d in devs {
                    println!("VID_{:04X} PID_{:04X}  {}  ({})", d.vid, d.pid, d.product_name, d.path);
                }
            }
            Some(ExitCode::SUCCESS)
        }
        CliCommand::FxColor { r, g, b } => match auroracore_hw::alienfx::set_all_color(*r, *g, *b) {
            Ok(n) => {
                println!("Updated {n} AlienFX device(s)");
                Some(ExitCode::SUCCESS)
            }
            Err(e) => {
                eprintln!("AlienFX error: {e}");
                Some(ExitCode::FAILURE)
            }
        },
        CliCommand::FxDim(pct) => match auroracore_hw::alienfx::set_all_dim(*pct) {
            Ok(n) => {
                println!("Updated {n} AlienFX device(s)");
                Some(ExitCode::SUCCESS)
            }
            Err(e) => {
                eprintln!("AlienFX error: {e}");
                Some(ExitCode::FAILURE)
            }
        },
        _ => None,
    }
}

fn apply_and_persist_gpu_oc(core_mhz: i32, mem_mhz: i32) -> ExitCode {
    let applied = match auroracore_hw::nvapi::apply_gpu_oc_offsets(core_mhz, mem_mhz) {
        Ok(state) => state,
        Err(e) => {
            eprintln!("NvAPI error: {e}");
            return ExitCode::FAILURE;
        }
    };
    match send_request(&IpcRequest::SetGpuOcConfig {
        core_offset_mhz: applied.core_offset_mhz,
        mem_offset_mhz: applied.mem_offset_mhz,
    }) {
        Ok(IpcResponse::Ok) => {
            println!(
                "GPU OC applied & saved: Core {:+} MHz, Mem {:+} MHz",
                applied.core_offset_mhz, applied.mem_offset_mhz
            );
            ExitCode::SUCCESS
        }
        Ok(IpcResponse::Error(e)) => {
            eprintln!("service error: {e}");
            ExitCode::FAILURE
        }
        Ok(_) => {
            eprintln!("unexpected service response");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("IPC error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn render_response(cmd: &CliCommand, resp: IpcResponse) -> Result<String, String> {
    match resp {
        IpcResponse::Error(msg) => Err(format!("service error: {msg}")),
        IpcResponse::Status(status) => match cmd {
            CliCommand::Status { json: true } => {
                serde_json::to_string_pretty(&status).map_err(|e| format!("JSON error: {e}"))
            }
            CliCommand::Status { json: false } => Ok(format_status(&status)),
            CliCommand::ProfileList => Ok(format_profiles(&status.config.game_rules)),
            _ => Err("unexpected status response from service".to_string()),
        },
        IpcResponse::Ok | IpcResponse::Pong => Ok("OK".to_string()),
    }
}

fn format_status(status: &ServiceStatus) -> String {
    let mut out = String::new();
    let power_str = if status.on_ac_power { "AC" } else { "Battery" };
    let g_str = if status.g_mode_active { "on" } else { "off" };
    let _ = writeln!(out, "AuroraCore Service v{}", status.service_version);
    let _ = writeln!(
        out,
        "Power: {power_str} | Mode: {:?} | G-Mode: {g_str}",
        status.active_mode
    );
    if let Some(ref game) = status.active_game {
        let _ = writeln!(out, "Active Game: {game}");
    }
    let _ = writeln!(out, "Cooling: {:?}", status.snapshot.cooling_type);

    if let Some(tcc) = status.snapshot.tcc {
        let _ = writeln!(
            out,
            "TCC Offset: {} / {} C (TjMax {} C)",
            tcc.current_offset_c, tcc.max_offset_c, tcc.max_temp_c
        );
    }
    if let Some(mux) = status.snapshot.mux_enabled {
        let _ = writeln!(out, "MUX Switch: {}", if mux { "on" } else { "off" });
    }
    if let Some(boost) = status.snapshot.intel_boost_enabled {
        let _ = writeln!(out, "Intel Boost: {}", if boost { "on" } else { "off" });
    }
    if let Some(ref extras) = status.snapshot.bios_extras {
        if let Some(tp) = extras.touchpad_backlight_enabled {
            let _ = writeln!(out, "Touchpad Backlight: {}", if tp { "on" } else { "off" });
        }
        if let Some(bs) = extras.boot_sound_enabled {
            let _ = writeln!(out, "Boot Sound: {}", if bs { "on" } else { "off" });
        }
    }

    for fan in &status.snapshot.fans {
        let temp_suffix = fan
            .effective_temp_c
            .map(|t| format!(", {t} C"))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "Fan {}: {} RPM ({}%{temp_suffix})",
            fan.id, fan.rpm, fan.percent
        );
    }
    for sensor in &status.snapshot.sensors {
        let _ = writeln!(out, "Sensor {}: {} C", sensor.id, sensor.temp_c);
    }
    if let Some(ref gpu) = status.snapshot.gpu {
        let power_str = if gpu.power_mw > 0 {
            format!(", {:.1} W", gpu.power_mw as f64 / 1000.0)
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "GPU ({}): {} C, {}% util, {} MHz{power_str}",
            gpu.name,
            gpu.temp_c,
            gpu.utilization_percent,
            gpu.graphics_clock_mhz
        );
    }
    out.trim_end().to_string()
}

fn format_profiles(rules: &[GameProfileRule]) -> String {
    if rules.is_empty() {
        return "(no game profile rules configured)".to_string();
    }
    let mut out = String::new();
    for rule in rules {
        let dc_label = rule
            .dc_mode
            .map(|m| format!("{m:?}"))
            .unwrap_or_else(|| "auto".to_string());
        let _ = writeln!(
            out,
            "{}\tac_mode={:?}\tdc_mode={dc_label}\tg_mode={}\tenabled={}",
            rule.exe_name, rule.thermal_mode, rule.g_mode, rule.enabled
        );
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use auroracore_hw::curve::FanControlMode;
    use auroracore_hw::model::{CoolingType, FanReading, HardwareSnapshot, SensorReading};
    use auroracore_ipc::config::AuroraConfig;

    #[test]
    fn test_command_to_request_mapping() {
        assert_eq!(
            command_to_request(&CliCommand::Status { json: true }),
            IpcRequest::GetStatus
        );
        assert_eq!(
            command_to_request(&CliCommand::SetMode(ThermalMode::UsttPerformance)),
            IpcRequest::SetThermalMode(ThermalMode::UsttPerformance)
        );
        assert_eq!(
            command_to_request(&CliCommand::GModeToggle),
            IpcRequest::ToggleGMode
        );
        assert_eq!(
            command_to_request(&CliCommand::SetFan {
                fan_id: 50,
                mode: FanControlMode::Fixed { percent: 80 },
            }),
            IpcRequest::SetFanConfig(FanConfigEntry {
                fan_id: 50,
                sensor_id: None,
                mode: FanControlMode::Fixed { percent: 80 },
                hysteresis_percent: 3,
            })
        );
        assert_eq!(
            command_to_request(&CliCommand::ProfileAdd {
                exe: "game.exe".into(),
                ac_mode: ThermalMode::GMode,
                dc_mode: ThermalMode::UsttCool,
                tcc: None,
            }),
            IpcRequest::UpsertGameRule(GameProfileRule {
                exe_name: "game.exe".into(),
                thermal_mode: ThermalMode::GMode,
                dc_mode: Some(ThermalMode::UsttCool),
                g_mode: true,
                enabled: true,
            })
        );
    }

    #[test]
    fn test_render_status_json_and_text() {
        let status = ServiceStatus {
            service_version: "0.1.0".into(),
            on_ac_power: true,
            active_mode: ThermalMode::UsttBalanced,
            g_mode_active: false,
            active_game: None,
            snapshot: HardwareSnapshot {
                cooling_type: CoolingType::Air,
                active_mode: Some(ThermalMode::UsttBalanced),
                default_mode: Some(ThermalMode::UsttBalanced),
                fans: vec![FanReading {
                    id: 50,
                    rpm: 2400,
                    percent: 40,
                    effective_temp_c: Some(52),
                }],
                sensors: vec![SensorReading { id: 1, temp_c: 52 }],
                tcc: None,
                power: None,
                battery: None,
                gpu: None,
                mux_enabled: Some(true),
                intel_boost_enabled: Some(false),
                bios_extras: None,
            },
            config: AuroraConfig::default(),
        };

        let json_out = render_response(
            &CliCommand::Status { json: true },
            IpcResponse::Status(status.clone()),
        )
        .unwrap();
        let parsed: ServiceStatus = serde_json::from_str(&json_out).unwrap();
        assert_eq!(parsed, status);

        let text_out = render_response(
            &CliCommand::Status { json: false },
            IpcResponse::Status(status),
        )
        .unwrap();
        assert!(text_out.contains("Fan 50: 2400 RPM (40%, 52 C)"));
        assert!(text_out.contains("Sensor 1: 52 C"));
    }
}
