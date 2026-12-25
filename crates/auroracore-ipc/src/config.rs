use auroracore_hw::curve::FanControlMode;
use auroracore_hw::model::ThermalMode;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

/// Default persistent configuration path used by the AuroraCore Windows Service.
pub const DEFAULT_CONFIG_PATH: &str = r"C:\ProgramData\AuroraCore\config.toml";

/// Per-fan control configuration persisted in `config.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanConfigEntry {
    pub fan_id: u8,
    #[serde(default)]
    pub sensor_id: Option<u8>,
    #[serde(default)]
    pub mode: FanControlMode,
    #[serde(default = "default_hysteresis_percent")]
    pub hysteresis_percent: u8,
}

const fn default_hysteresis_percent() -> u8 {
    3
}

/// Per-game automatic thermal/G-Mode switching rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameProfileRule {
    pub exe_name: String,
    pub thermal_mode: ThermalMode,
    #[serde(default)]
    pub g_mode: bool,
    #[serde(default = "default_rule_enabled")]
    pub enabled: bool,
}

const fn default_rule_enabled() -> bool {
    true
}

/// Persistent AuroraCore service configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuroraConfig {
    #[serde(default = "default_ac_mode")]
    pub ac_default_mode: ThermalMode,
    #[serde(default = "default_dc_mode")]
    pub dc_default_mode: ThermalMode,
    #[serde(default)]
    pub tcc_offset: u8,
    #[serde(default)]
    pub intel_boost_enabled: Option<bool>,
    #[serde(default)]
    pub mux_enabled: Option<bool>,
    #[serde(default)]
    pub fans: Vec<FanConfigEntry>,
    #[serde(default)]
    pub game_rules: Vec<GameProfileRule>,
}

const fn default_ac_mode() -> ThermalMode {
    ThermalMode::Balanced
}

const fn default_dc_mode() -> ThermalMode {
    ThermalMode::Quiet
}

impl Default for AuroraConfig {
    fn default() -> Self {
        Self {
            ac_default_mode: default_ac_mode(),
            dc_default_mode: default_dc_mode(),
            tcc_offset: 0,
            intel_boost_enabled: None,
            mux_enabled: None,
            fans: Vec::new(),
            game_rules: Vec::new(),
        }
    }
}

/// Errors produced when loading or saving [`AuroraConfig`].
#[derive(Debug)]
pub enum ConfigError {
    Io(io::Error),
    TomlDeserialize(toml::de::Error),
    TomlSerialize(toml::ser::Error),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "config I/O error: {err}"),
            Self::TomlDeserialize(err) => write!(f, "config TOML parse error: {err}"),
            Self::TomlSerialize(err) => write!(f, "config TOML serialize error: {err}"),
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::TomlDeserialize(err) => Some(err),
            Self::TomlSerialize(err) => Some(err),
        }
    }
}

impl From<io::Error> for ConfigError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<toml::de::Error> for ConfigError {
    fn from(err: toml::de::Error) -> Self {
        Self::TomlDeserialize(err)
    }
}

impl From<toml::ser::Error> for ConfigError {
    fn from(err: toml::ser::Error) -> Self {
        Self::TomlSerialize(err)
    }
}

impl AuroraConfig {
    /// Loads configuration from `path`, returning [`AuroraConfig::default`] if the file does not exist.
    pub fn load_or_default(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        match fs::read_to_string(path.as_ref()) {
            Ok(contents) => Ok(toml::from_str(&contents)?),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(ConfigError::Io(err)),
        }
    }

    /// Persists configuration to `path`, creating parent directories if needed.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ConfigError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let serialized = toml::to_string_pretty(self)?;
        let tmp_path = path.with_extension("toml.tmp");
        fs::write(&tmp_path, serialized)?;
        if let Err(rename_err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(ConfigError::Io(rename_err));
        }
        Ok(())
    }

    /// Inserts or updates a game profile rule matching `exe_name` case-insensitively.
    pub fn upsert_game_rule(&mut self, rule: GameProfileRule) {
        if let Some(existing) = self
            .game_rules
            .iter_mut()
            .find(|r| r.exe_name.eq_ignore_ascii_case(&rule.exe_name))
        {
            *existing = rule;
        } else {
            self.game_rules.push(rule);
        }
    }

    /// Removes a game profile rule matching `exe_name` case-insensitively.
    pub fn remove_game_rule(&mut self, exe_name: &str) -> bool {
        let before = self.game_rules.len();
        self.game_rules
            .retain(|r| !r.exe_name.eq_ignore_ascii_case(exe_name));
        self.game_rules.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auroracore_hw::curve::CurvePoint;

    #[test]
    fn test_config_toml_roundtrip() {
        let mut cfg = AuroraConfig::default();
        cfg.tcc_offset = 10;
        cfg.intel_boost_enabled = Some(false);
        cfg.mux_enabled = Some(true);
        cfg.fans.push(FanConfigEntry {
            fan_id: 0,
            sensor_id: Some(1),
            mode: FanControlMode::Curve {
                points: vec![
                    CurvePoint {
                        temp_c: 45,
                        percent: 20,
                    },
                    CurvePoint {
                        temp_c: 80,
                        percent: 90,
                    },
                ],
            },
            hysteresis_percent: 4,
        });
        cfg.upsert_game_rule(GameProfileRule {
            exe_name: "Cyberpunk2077.exe".to_string(),
            thermal_mode: ThermalMode::Performance,
            g_mode: true,
            enabled: true,
        });

        let text = toml::to_string_pretty(&cfg).unwrap();
        let parsed: AuroraConfig = toml::from_str(&text).unwrap();
        assert_eq!(cfg, parsed);
    }

    #[test]
    fn test_load_or_default_missing_and_save_roundtrip() {
        let temp_dir = std::env::temp_dir().join(format!(
            "auroracore-ipc-cfg-test-{}",
            std::process::id()
        ));
        let cfg_path = temp_dir.join("nested").join("config.toml");
        let _ = fs::remove_dir_all(&temp_dir);

        let missing = AuroraConfig::load_or_default(&cfg_path).unwrap();
        assert_eq!(missing, AuroraConfig::default());

        let mut modified = missing;
        modified.ac_default_mode = ThermalMode::Performance;
        modified.tcc_offset = 5;
        modified.save(&cfg_path).unwrap();

        let reloaded = AuroraConfig::load_or_default(&cfg_path).unwrap();
        assert_eq!(reloaded, modified);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_game_rule_upsert_and_remove_case_insensitive() {
        let mut cfg = AuroraConfig::default();
        cfg.upsert_game_rule(GameProfileRule {
            exe_name: "Game.exe".to_string(),
            thermal_mode: ThermalMode::Balanced,
            g_mode: false,
            enabled: true,
        });
        cfg.upsert_game_rule(GameProfileRule {
            exe_name: "game.exe".to_string(),
            thermal_mode: ThermalMode::Performance,
            g_mode: true,
            enabled: true,
        });
        assert_eq!(cfg.game_rules.len(), 1);
        assert_eq!(cfg.game_rules[0].thermal_mode, ThermalMode::Performance);
        assert!(cfg.game_rules[0].g_mode);

        assert!(cfg.remove_game_rule("GAME.EXE"));
        assert!(cfg.game_rules.is_empty());
        assert!(!cfg.remove_game_rule("GAME.EXE"));
    }
}
