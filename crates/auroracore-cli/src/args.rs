use auroracore_hw::curve::FanControlMode;
use auroracore_hw::model::ThermalMode;

/// CLI usage summary shown on `--help` or invalid invocations.
pub const USAGE: &str = "\
Usage: auroracore-cli <command> [args]

Commands:
  status [--json]
  mode <quiet|balanced|cool|performance|full_speed|custom>
  gmode <on|off|toggle>
  fan <50|51> <auto|offset <0..100>>
  tcc <0..25>
  boost <on|off>
  mux <on|off>
  touchpad <on|off>
  bootsound <on|off>
  gpu-oc <status|set <core_mhz> <mem_mhz>|reset|apply-saved>
  scan-games [--json]
  overlay <toggle|off>
  fx <list|color <RRGGBB>|dim <0..100>>
  profile list
  profile add <exe> <ac_mode> <dc_mode> [tcc]
  profile remove <exe>";

/// Parsed CLI command for `auroracore-cli`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    Status {
        json: bool,
    },
    SetMode(ThermalMode),
    GModeSet(bool),
    GModeToggle,
    SetFan {
        fan_id: u8,
        mode: FanControlMode,
    },
    SetTcc(u8),
    SetBoost(bool),
    SetMux(bool),
    SetTouchpadBacklight(bool),
    SetBootSound(bool),
    GpuOcStatus,
    GpuOcSet {
        core_mhz: i32,
        mem_mhz: i32,
    },
    GpuOcReset,
    GpuOcApplySaved,
    ScanGames {
        json: bool,
    },
    Overlay {
        close: bool,
    },
    FxList,
    FxColor {
        r: u8,
        g: u8,
        b: u8,
    },
    FxDim(u8),
    ProfileList,
    ProfileAdd {
        exe: String,
        ac_mode: ThermalMode,
        dc_mode: ThermalMode,
        tcc: Option<u8>,
    },
    ProfileRemove(String),
}

/// Parses CLI arguments (excluding binary name) into a [`CliCommand`].
pub fn parse_args(args: &[String]) -> Result<CliCommand, String> {
    let Some((cmd, rest)) = args.split_first() else {
        return Err(format!("missing command\n\n{USAGE}"));
    };

    match cmd.as_str() {
        "status" => parse_status(rest),
        "mode" => parse_mode(rest),
        "gmode" => parse_gmode(rest),
        "fan" => parse_fan(rest),
        "tcc" => parse_tcc_cmd(rest),
        "boost" => parse_on_off_cmd(rest, "boost").map(CliCommand::SetBoost),
        "mux" => parse_on_off_cmd(rest, "mux").map(CliCommand::SetMux),
        "touchpad" => parse_on_off_cmd(rest, "touchpad").map(CliCommand::SetTouchpadBacklight),
        "bootsound" => parse_on_off_cmd(rest, "bootsound").map(CliCommand::SetBootSound),
        "gpu-oc" => parse_gpu_oc(rest),
        "scan-games" => parse_scan_games(rest),
        "overlay" => parse_overlay(rest),
        "fx" => parse_fx(rest),
        "profile" => parse_profile(rest),
        other => Err(format!("unknown command '{other}'\n\n{USAGE}")),
    }
}

fn parse_status(rest: &[String]) -> Result<CliCommand, String> {
    match rest {
        [] => Ok(CliCommand::Status { json: false }),
        [flag] if flag == "--json" => Ok(CliCommand::Status { json: true }),
        _ => Err("usage: auroracore-cli status [--json]".to_string()),
    }
}

fn parse_mode(rest: &[String]) -> Result<CliCommand, String> {
    match rest {
        [mode] => parse_thermal_mode(mode, false).map(CliCommand::SetMode),
        _ => Err(
            "usage: auroracore-cli mode <quiet|balanced|cool|performance|full_speed|custom>"
                .to_string(),
        ),
    }
}

fn parse_gmode(rest: &[String]) -> Result<CliCommand, String> {
    match rest {
        [arg] => match arg.to_ascii_lowercase().as_str() {
            "on" => Ok(CliCommand::GModeSet(true)),
            "off" => Ok(CliCommand::GModeSet(false)),
            "toggle" => Ok(CliCommand::GModeToggle),
            _ => Err("usage: auroracore-cli gmode <on|off|toggle>".to_string()),
        },
        _ => Err("usage: auroracore-cli gmode <on|off|toggle>".to_string()),
    }
}

fn parse_fan(rest: &[String]) -> Result<CliCommand, String> {
    let Some((fan_str, mode_args)) = rest.split_first() else {
        return Err("usage: auroracore-cli fan <50|51> <auto|offset <0..100>>".to_string());
    };

    let fan_id = match fan_str.as_str() {
        "50" => 50,
        "51" => 51,
        _ => {
            return Err(format!(
                "invalid fan id '{fan_str}': expected 50 (CPU) or 51 (GPU)"
            ))
        }
    };

    let mode = match mode_args {
        [arg] if arg.eq_ignore_ascii_case("auto") => FanControlMode::Auto,
        [cmd, pct_str] if cmd.eq_ignore_ascii_case("offset") => {
            let percent = pct_str
                .parse::<u8>()
                .map_err(|_| format!("invalid fan offset '{pct_str}': expected 0..=100"))?;
            if percent > 100 {
                return Err(format!("fan offset {percent} out of range 0..=100"));
            }
            FanControlMode::Fixed { percent }
        }
        _ => return Err("usage: auroracore-cli fan <50|51> <auto|offset <0..100>>".to_string()),
    };

    Ok(CliCommand::SetFan { fan_id, mode })
}

fn parse_tcc_cmd(rest: &[String]) -> Result<CliCommand, String> {
    match rest {
        [val] => parse_tcc_value(val).map(CliCommand::SetTcc),
        _ => Err("usage: auroracore-cli tcc <0..30>".to_string()),
    }
}

fn parse_tcc_value(val: &str) -> Result<u8, String> {
    let offset = val
        .parse::<u8>()
        .map_err(|_| format!("invalid TCC offset '{val}': expected 0..=30"))?;
    if offset > 30 {
        return Err(format!("TCC offset {offset} out of range 0..=30"));
    }
    Ok(offset)
}

fn parse_on_off_cmd(rest: &[String], name: &str) -> Result<bool, String> {
    match rest {
        [arg] if arg.eq_ignore_ascii_case("on") => Ok(true),
        [arg] if arg.eq_ignore_ascii_case("off") => Ok(false),
        _ => Err(format!("usage: auroracore-cli {name} <on|off>")),
    }
}

fn parse_profile(rest: &[String]) -> Result<CliCommand, String> {
    match rest {
        [sub] if sub == "list" => Ok(CliCommand::ProfileList),
        [sub, exe, ac_str, dc_str] if sub == "add" => {
            if exe.trim().is_empty() {
                return Err("profile executable name must not be empty".to_string());
            }
            let ac_mode = parse_thermal_mode(ac_str, true)?;
            let dc_mode = parse_thermal_mode(dc_str, false)?;
            Ok(CliCommand::ProfileAdd {
                exe: exe.clone(),
                ac_mode,
                dc_mode,
                tcc: None,
            })
        }
        [sub, exe, ac_str, dc_str, tcc_str] if sub == "add" => {
            if exe.trim().is_empty() {
                return Err("profile executable name must not be empty".to_string());
            }
            let ac_mode = parse_thermal_mode(ac_str, true)?;
            let dc_mode = parse_thermal_mode(dc_str, false)?;
            let tcc = parse_tcc_value(tcc_str)?;
            Ok(CliCommand::ProfileAdd {
                exe: exe.clone(),
                ac_mode,
                dc_mode,
                tcc: Some(tcc),
            })
        }
        [sub, exe] if sub == "remove" => {
            if exe.trim().is_empty() {
                return Err("profile executable name must not be empty".to_string());
            }
            Ok(CliCommand::ProfileRemove(exe.clone()))
        }
        _ => Err(
            "usage: auroracore-cli profile <list|add <exe> <ac_mode> <dc_mode> [tcc]|remove <exe>>"
                .to_string(),
        ),
    }
}

fn parse_thermal_mode(input: &str, allow_gmode: bool) -> Result<ThermalMode, String> {
    match input.to_ascii_lowercase().as_str() {
        "quiet" => Ok(ThermalMode::UsttQuiet),
        "balanced" => Ok(ThermalMode::UsttBalanced),
        "cool" => Ok(ThermalMode::UsttCool),
        "performance" => Ok(ThermalMode::UsttPerformance),
        "full_speed" => Ok(ThermalMode::UsttFullSpeed),
        "custom" => Ok(ThermalMode::Custom),
        "gmode" if allow_gmode => Ok(ThermalMode::GMode),
        _ => Err(format!(
            "invalid thermal mode '{input}': expected quiet|balanced|cool|performance|full_speed|custom"
        )),
    }
}

fn parse_gpu_oc(rest: &[String]) -> Result<CliCommand, String> {
    match rest {
        [sub] if sub == "status" => Ok(CliCommand::GpuOcStatus),
        [sub] if sub == "reset" => Ok(CliCommand::GpuOcReset),
        [sub] if sub == "apply-saved" => Ok(CliCommand::GpuOcApplySaved),
        [sub, core_s, mem_s] if sub == "set" => {
            let core_mhz = core_s
                .parse::<i32>()
                .map_err(|_| format!("invalid core offset '{core_s}'"))?;
            let mem_mhz = mem_s
                .parse::<i32>()
                .map_err(|_| format!("invalid mem offset '{mem_s}'"))?;
            Ok(CliCommand::GpuOcSet { core_mhz, mem_mhz })
        }
        _ => Err("usage: auroracore-cli gpu-oc <status|set <core_mhz> <mem_mhz>|reset|apply-saved>".to_string()),
    }
}

fn parse_scan_games(rest: &[String]) -> Result<CliCommand, String> {
    match rest {
        [] => Ok(CliCommand::ScanGames { json: false }),
        [flag] if flag == "--json" => Ok(CliCommand::ScanGames { json: true }),
        _ => Err("usage: auroracore-cli scan-games [--json]".to_string()),
    }
}

fn parse_overlay(rest: &[String]) -> Result<CliCommand, String> {
    match rest {
        [] => Ok(CliCommand::Overlay { close: false }),
        [arg] if arg == "toggle" => Ok(CliCommand::Overlay { close: false }),
        [arg] if arg == "off" => Ok(CliCommand::Overlay { close: true }),
        _ => Err("usage: auroracore-cli overlay <toggle|off>".to_string()),
    }
}

fn parse_fx(rest: &[String]) -> Result<CliCommand, String> {
    match rest {
        [sub] if sub == "list" => Ok(CliCommand::FxList),
        [sub, hex] if sub == "color" => {
            let clean = hex.trim_start_matches('#');
            if clean.len() != 6 {
                return Err(format!("invalid hex color '{hex}': expected RRGGBB"));
            }
            let r = u8::from_str_radix(&clean[0..2], 16)
                .map_err(|_| format!("invalid hex color '{hex}'"))?;
            let g = u8::from_str_radix(&clean[2..4], 16)
                .map_err(|_| format!("invalid hex color '{hex}'"))?;
            let b = u8::from_str_radix(&clean[4..6], 16)
                .map_err(|_| format!("invalid hex color '{hex}'"))?;
            Ok(CliCommand::FxColor { r, g, b })
        }
        [sub, pct_s] if sub == "dim" => {
            let pct = pct_s
                .parse::<u8>()
                .map_err(|_| format!("invalid dim percent '{pct_s}': expected 0..=100"))?;
            if pct > 100 {
                return Err(format!("dim percent {pct} out of range 0..=100"));
            }
            Ok(CliCommand::FxDim(pct))
        }
        _ => Err("usage: auroracore-cli fx <list|color <RRGGBB>|dim <0..100>>".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_cli_commands() {
        assert_eq!(
            parse_args(&["status".into(), "--json".into()]),
            Ok(CliCommand::Status { json: true })
        );
        assert_eq!(
            parse_args(&["mode".into(), "performance".into()]),
            Ok(CliCommand::SetMode(ThermalMode::UsttPerformance))
        );
        assert_eq!(
            parse_args(&["gmode".into(), "toggle".into()]),
            Ok(CliCommand::GModeToggle)
        );
        assert_eq!(
            parse_args(&["tcc".into(), "10".into()]),
            Ok(CliCommand::SetTcc(10))
        );
        assert!(parse_args(&["mode".into(), "invalid".into()]).is_err());
    }

    #[test]
    fn test_parse_all_subcommands_and_validation() {
        assert_eq!(
            parse_args(&["status".into()]),
            Ok(CliCommand::Status { json: false })
        );
        assert!(parse_args(&["status".into(), "--bogus".into()]).is_err());

        for (arg, expected) in [
            ("quiet", ThermalMode::UsttQuiet),
            ("balanced", ThermalMode::UsttBalanced),
            ("cool", ThermalMode::UsttCool),
            ("performance", ThermalMode::UsttPerformance),
            ("full_speed", ThermalMode::UsttFullSpeed),
            ("custom", ThermalMode::Custom),
        ] {
            assert_eq!(
                parse_args(&["mode".into(), arg.into()]),
                Ok(CliCommand::SetMode(expected))
            );
        }

        assert_eq!(
            parse_args(&["gmode".into(), "on".into()]),
            Ok(CliCommand::GModeSet(true))
        );
        assert_eq!(
            parse_args(&["gmode".into(), "off".into()]),
            Ok(CliCommand::GModeSet(false))
        );
        assert!(parse_args(&["gmode".into(), "auto".into()]).is_err());

        assert_eq!(
            parse_args(&["fan".into(), "50".into(), "auto".into()]),
            Ok(CliCommand::SetFan {
                fan_id: 50,
                mode: FanControlMode::Auto,
            })
        );
        assert_eq!(
            parse_args(&["fan".into(), "51".into(), "offset".into(), "75".into()]),
            Ok(CliCommand::SetFan {
                fan_id: 51,
                mode: FanControlMode::Fixed { percent: 75 },
            })
        );
        assert!(parse_args(&["fan".into(), "49".into(), "auto".into()]).is_err());
        assert!(parse_args(&["fan".into(), "50".into(), "offset".into(), "101".into()]).is_err());
        assert!(parse_args(&["fan".into(), "50".into(), "offset".into()]).is_err());

        assert_eq!(
            parse_args(&["tcc".into(), "0".into()]),
            Ok(CliCommand::SetTcc(0))
        );
        assert_eq!(
            parse_args(&["tcc".into(), "25".into()]),
            Ok(CliCommand::SetTcc(25))
        );
        assert!(parse_args(&["tcc".into(), "31".into()]).is_err());

        assert_eq!(
            parse_args(&["boost".into(), "on".into()]),
            Ok(CliCommand::SetBoost(true))
        );
        assert_eq!(
            parse_args(&["boost".into(), "off".into()]),
            Ok(CliCommand::SetBoost(false))
        );
        assert_eq!(
            parse_args(&["mux".into(), "on".into()]),
            Ok(CliCommand::SetMux(true))
        );
        assert_eq!(
            parse_args(&["mux".into(), "off".into()]),
            Ok(CliCommand::SetMux(false))
        );

        assert_eq!(
            parse_args(&["profile".into(), "list".into()]),
            Ok(CliCommand::ProfileList)
        );
        assert_eq!(
            parse_args(&[
                "profile".into(),
                "add".into(),
                "Cyberpunk2077.exe".into(),
                "performance".into(),
                "cool".into(),
            ]),
            Ok(CliCommand::ProfileAdd {
                exe: "Cyberpunk2077.exe".into(),
                ac_mode: ThermalMode::UsttPerformance,
                dc_mode: ThermalMode::UsttCool,
                tcc: None,
            })
        );
        assert_eq!(
            parse_args(&[
                "profile".into(),
                "add".into(),
                "Cyberpunk2077.exe".into(),
                "gmode".into(),
                "cool".into(),
                "10".into(),
            ]),
            Ok(CliCommand::ProfileAdd {
                exe: "Cyberpunk2077.exe".into(),
                ac_mode: ThermalMode::GMode,
                dc_mode: ThermalMode::UsttCool,
                tcc: Some(10),
            })
        );
        assert!(parse_args(&["profile".into(), "add".into(), "game.exe".into()]).is_err());
        assert!(parse_args(&[
            "profile".into(),
            "add".into(),
            "game.exe".into(),
            "performance".into(),
            "cool".into(),
            "31".into(),
        ])
        .is_err());
        assert_eq!(
            parse_args(&["profile".into(), "remove".into(), "Cyberpunk2077.exe".into()]),
            Ok(CliCommand::ProfileRemove("Cyberpunk2077.exe".into()))
        );
        assert!(parse_args(&[]).is_err());
        assert!(parse_args(&["unknown".into()]).is_err());

        assert_eq!(
            parse_args(&["touchpad".into(), "on".into()]),
            Ok(CliCommand::SetTouchpadBacklight(true))
        );
        assert_eq!(
            parse_args(&["bootsound".into(), "off".into()]),
            Ok(CliCommand::SetBootSound(false))
        );
        assert_eq!(
            parse_args(&["gpu-oc".into(), "status".into()]),
            Ok(CliCommand::GpuOcStatus)
        );
        assert_eq!(
            parse_args(&["gpu-oc".into(), "set".into(), "120".into(), "250".into()]),
            Ok(CliCommand::GpuOcSet {
                core_mhz: 120,
                mem_mhz: 250,
            })
        );
        assert_eq!(
            parse_args(&["gpu-oc".into(), "reset".into()]),
            Ok(CliCommand::GpuOcReset)
        );
        assert_eq!(
            parse_args(&["scan-games".into(), "--json".into()]),
            Ok(CliCommand::ScanGames { json: true })
        );
        assert_eq!(
            parse_args(&["overlay".into(), "off".into()]),
            Ok(CliCommand::Overlay { close: true })
        );
        assert_eq!(
            parse_args(&["fx".into(), "color".into(), "38BDF8".into()]),
            Ok(CliCommand::FxColor {
                r: 0x38,
                g: 0xBD,
                b: 0xF8,
            })
        );
        assert_eq!(
            parse_args(&["fx".into(), "dim".into(), "80".into()]),
            Ok(CliCommand::FxDim(80))
        );
    }
}
