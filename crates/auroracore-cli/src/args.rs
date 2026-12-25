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
  tcc <0..15>
  boost <on|off>
  mux <on|off>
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
        _ => Err("usage: auroracore-cli tcc <0..15>".to_string()),
    }
}

fn parse_tcc_value(val: &str) -> Result<u8, String> {
    let offset = val
        .parse::<u8>()
        .map_err(|_| format!("invalid TCC offset '{val}': expected 0..=15"))?;
    if offset > 15 {
        return Err(format!("TCC offset {offset} out of range 0..=15"));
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
            parse_args(&["tcc".into(), "15".into()]),
            Ok(CliCommand::SetTcc(15))
        );
        assert!(parse_args(&["tcc".into(), "16".into()]).is_err());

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
            "16".into(),
        ])
        .is_err());
        assert_eq!(
            parse_args(&["profile".into(), "remove".into(), "Cyberpunk2077.exe".into()]),
            Ok(CliCommand::ProfileRemove("Cyberpunk2077.exe".into()))
        );
        assert!(parse_args(&[]).is_err());
        assert!(parse_args(&["unknown".into()]).is_err());
    }
}
