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
