use auroracore_hw::curve::FanControlMode;
use auroracore_hw::model::ThermalMode;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

/// Default persistent configuration path used by the AuroraCore Windows Service.
pub const DEFAULT_CONFIG_PATH: &str = r"C:\ProgramData\AuroraCore\config.toml";

/// Maximum persisted game rules to keep `ServiceStatus` well under `MAX_IPC_FRAME_BYTES`.
pub const MAX_GAME_RULES: usize = 128;

/// Maximum UTF-8 byte length for a game rule executable name.
pub const MAX_EXE_NAME_BYTES: usize = 260;

/// Maximum persisted per-fan configurations.
pub const MAX_FANS: usize = 16;

/// Maximum control points allowed in a single fan curve.
pub const MAX_CURVE_POINTS: usize = 16;

/// Hard minimum and maximum GPU core/memory clock offsets (in MHz).
pub const GPU_CORE_OFFSET_MIN_MHZ: i32 = -500;
pub const GPU_CORE_OFFSET_MAX_MHZ: i32 = 500;
pub const GPU_MEM_OFFSET_MIN_MHZ: i32 = -1000;
pub const GPU_MEM_OFFSET_MAX_MHZ: i32 = 1500;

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
    pub dc_mode: Option<ThermalMode>,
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
    pub gpu_core_offset_mhz: i32,
    #[serde(default)]
    pub gpu_mem_offset_mhz: i32,
    #[serde(default)]
    pub touchpad_backlight_enabled: Option<bool>,
    #[serde(default)]
    pub boot_sound_enabled: Option<bool>,
    #[serde(default)]
    pub fans: Vec<FanConfigEntry>,
    #[serde(default)]
    pub game_rules: Vec<GameProfileRule>,
}

const fn default_ac_mode() -> ThermalMode {
    ThermalMode::UsttBalanced
}

const fn default_dc_mode() -> ThermalMode {
    ThermalMode::UsttQuiet
}

impl Default for AuroraConfig {
    fn default() -> Self {
        Self {
            ac_default_mode: default_ac_mode(),
            dc_default_mode: default_dc_mode(),
            tcc_offset: 0,
            intel_boost_enabled: None,
            mux_enabled: None,
            gpu_core_offset_mhz: 0,
            gpu_mem_offset_mhz: 0,
            touchpad_backlight_enabled: None,
            boot_sound_enabled: None,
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
    Validation(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "config I/O error: {err}"),
            Self::TomlDeserialize(err) => write!(f, "config TOML parse error: {err}"),
            Self::TomlSerialize(err) => write!(f, "config TOML serialize error: {err}"),
            Self::Validation(msg) => write!(f, "config validation error: {msg}"),
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::TomlDeserialize(err) => Some(err),
            Self::TomlSerialize(err) => Some(err),
            Self::Validation(_) => None,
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
    /// Validates structural bounds so persisted config stays bounded for IPC frames.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.game_rules.len() > MAX_GAME_RULES {
            return Err(ConfigError::Validation(format!(
                "game_rules count {} exceeds maximum of {MAX_GAME_RULES}",
                self.game_rules.len()
            )));
        }
        for rule in &self.game_rules {
            validate_game_rule(rule)?;
        }
        if self.fans.len() > MAX_FANS {
            return Err(ConfigError::Validation(format!(
                "fans count {} exceeds maximum of {MAX_FANS}",
                self.fans.len()
            )));
        }
        for fan in &self.fans {
            validate_fan_entry(fan)?;
        }
        if !(GPU_CORE_OFFSET_MIN_MHZ..=GPU_CORE_OFFSET_MAX_MHZ).contains(&self.gpu_core_offset_mhz)
        {
            return Err(ConfigError::Validation(format!(
                "gpu_core_offset_mhz {} out of range {GPU_CORE_OFFSET_MIN_MHZ}..={GPU_CORE_OFFSET_MAX_MHZ}",
                self.gpu_core_offset_mhz
            )));
        }
        if !(GPU_MEM_OFFSET_MIN_MHZ..=GPU_MEM_OFFSET_MAX_MHZ).contains(&self.gpu_mem_offset_mhz) {
            return Err(ConfigError::Validation(format!(
                "gpu_mem_offset_mhz {} out of range {GPU_MEM_OFFSET_MIN_MHZ}..={GPU_MEM_OFFSET_MAX_MHZ}",
                self.gpu_mem_offset_mhz
            )));
        }
        Ok(())
    }

    /// Loads configuration from `path`, returning [`AuroraConfig::default`] if the file does not exist.
    pub fn load_or_default(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        match fs::read_to_string(path.as_ref()) {
            Ok(contents) => {
                let cfg: Self = toml::from_str(&contents)?;
                cfg.validate()?;
                Ok(cfg)
            }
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

    /// Inserts or updates a fan configuration entry, enforcing [`MAX_FANS`] and [`MAX_CURVE_POINTS`].
    pub fn upsert_fan_config(&mut self, entry: FanConfigEntry) -> Result<(), ConfigError> {
        validate_fan_entry(&entry)?;
        if let Some(existing) = self.fans.iter_mut().find(|f| f.fan_id == entry.fan_id) {
            *existing = entry;
            Ok(())
        } else if self.fans.len() >= MAX_FANS {
            Err(ConfigError::Validation(format!(
                "cannot add fan {}: maximum of {MAX_FANS} fans reached",
                entry.fan_id
            )))
        } else {
            self.fans.push(entry);
            Ok(())
        }
    }

    /// Inserts or updates a game profile rule matching `exe_name` case-insensitively,
    /// enforcing [`MAX_GAME_RULES`] and [`MAX_EXE_NAME_BYTES`].
    pub fn upsert_game_rule(&mut self, rule: GameProfileRule) -> Result<(), ConfigError> {
        validate_game_rule(&rule)?;
        if let Some(existing) = self
            .game_rules
            .iter_mut()
            .find(|r| r.exe_name.eq_ignore_ascii_case(&rule.exe_name))
        {
            *existing = rule;
            Ok(())
        } else if self.game_rules.len() >= MAX_GAME_RULES {
            Err(ConfigError::Validation(format!(
                "cannot add game rule '{}': maximum of {MAX_GAME_RULES} rules reached",
                rule.exe_name
            )))
        } else {
            self.game_rules.push(rule);
            Ok(())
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

fn validate_game_rule(rule: &GameProfileRule) -> Result<(), ConfigError> {
    if rule.exe_name.trim().is_empty() {
        return Err(ConfigError::Validation(
            "game rule exe_name must not be empty".to_string(),
        ));
    }
    if rule.exe_name.len() > MAX_EXE_NAME_BYTES {
        return Err(ConfigError::Validation(format!(
            "game rule exe_name length {} exceeds maximum of {MAX_EXE_NAME_BYTES}",
            rule.exe_name.len()
        )));
    }
    Ok(())
}

fn validate_fan_entry(entry: &FanConfigEntry) -> Result<(), ConfigError> {
    if let FanControlMode::Curve { points } = &entry.mode {
        if points.len() > MAX_CURVE_POINTS {
            return Err(ConfigError::Validation(format!(
                "fan {} curve points count {} exceeds maximum of {MAX_CURVE_POINTS}",
                entry.fan_id,
                points.len()
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use auroracore_hw::curve::CurvePoint;

    #[test]
    fn test_default_modes_use_ac16250_ustt_ids() {
        let cfg = AuroraConfig::default();
        assert_eq!(cfg.ac_default_mode, ThermalMode::UsttBalanced);
        assert_eq!(cfg.dc_default_mode, ThermalMode::UsttQuiet);
    }

    #[test]
    fn test_config_toml_roundtrip() {
        let mut cfg = AuroraConfig::default();
        cfg.tcc_offset = 10;
        cfg.intel_boost_enabled = Some(false);
        cfg.mux_enabled = Some(true);
        cfg.upsert_fan_config(FanConfigEntry {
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
        })
        .unwrap();
        cfg.upsert_game_rule(GameProfileRule {
            exe_name: "Cyberpunk2077.exe".to_string(),
            thermal_mode: ThermalMode::UsttPerformance,
            dc_mode: Some(ThermalMode::UsttCool),
            g_mode: true,
            enabled: true,
        })
        .unwrap();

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
        modified.ac_default_mode = ThermalMode::UsttPerformance;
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
            thermal_mode: ThermalMode::UsttBalanced,
            dc_mode: None,
            g_mode: false,
            enabled: true,
        })
        .unwrap();
        cfg.upsert_game_rule(GameProfileRule {
            exe_name: "game.exe".to_string(),
            thermal_mode: ThermalMode::UsttPerformance,
            dc_mode: Some(ThermalMode::UsttCool),
            g_mode: true,
            enabled: true,
        })
        .unwrap();
        assert_eq!(cfg.game_rules.len(), 1);
        assert_eq!(cfg.game_rules[0].thermal_mode, ThermalMode::UsttPerformance);
        assert_eq!(cfg.game_rules[0].dc_mode, Some(ThermalMode::UsttCool));
        assert!(cfg.game_rules[0].g_mode);

        assert!(cfg.remove_game_rule("GAME.EXE"));
        assert!(cfg.game_rules.is_empty());
        assert!(!cfg.remove_game_rule("GAME.EXE"));
    }

    #[test]
    fn test_config_enforces_bounds() {
        let mut cfg = AuroraConfig::default();
        assert!(cfg
            .upsert_game_rule(GameProfileRule {
                exe_name: "a".repeat(MAX_EXE_NAME_BYTES + 1),
                thermal_mode: ThermalMode::UsttPerformance,
                dc_mode: None,
                g_mode: false,
                enabled: true,
            })
            .is_err());

        for idx in 0..MAX_GAME_RULES {
            cfg.upsert_game_rule(GameProfileRule {
                exe_name: format!("game-{idx}.exe"),
                thermal_mode: ThermalMode::UsttPerformance,
                dc_mode: None,
                g_mode: false,
                enabled: true,
            })
            .unwrap();
        }
        assert!(cfg
            .upsert_game_rule(GameProfileRule {
                exe_name: "overflow.exe".to_string(),
                thermal_mode: ThermalMode::UsttPerformance,
                dc_mode: None,
                g_mode: false,
                enabled: true,
            })
            .is_err());

        let too_many_points: Vec<CurvePoint> = (0..=MAX_CURVE_POINTS)
            .map(|i| CurvePoint {
                temp_c: 20 + i as u32,
                percent: (i * 5).min(100) as u8,
            })
            .collect();
        assert!(cfg
            .upsert_fan_config(FanConfigEntry {
                fan_id: 50,
                sensor_id: None,
                mode: FanControlMode::Curve {
                    points: too_many_points,
                },
                hysteresis_percent: 3,
            })
            .is_err());

        for fan_id in 0..MAX_FANS {
            cfg.upsert_fan_config(FanConfigEntry {
                fan_id: fan_id as u8,
                sensor_id: None,
                mode: FanControlMode::Auto,
                hysteresis_percent: 3,
            })
            .unwrap();
        }
        assert!(cfg
            .upsert_fan_config(FanConfigEntry {
                fan_id: 99,
                sensor_id: None,
                mode: FanControlMode::Auto,
                hysteresis_percent: 3,
            })
            .is_err());

        let mut bad_gpu_core = AuroraConfig::default();
        bad_gpu_core.gpu_core_offset_mhz = GPU_CORE_OFFSET_MAX_MHZ + 1;
        assert!(bad_gpu_core.validate().is_err());

        let mut bad_gpu_mem = AuroraConfig::default();
        bad_gpu_mem.gpu_mem_offset_mhz = GPU_MEM_OFFSET_MIN_MHZ - 1;
        assert!(bad_gpu_mem.validate().is_err());
    }

    #[test]
    fn test_config_deserializes_v1_toml_without_v2_fields() {
        let legacy_toml = r#"
ac_default_mode = "ustt_balanced"
dc_default_mode = "ustt_quiet"
tcc_offset = 10
"#;
        let parsed: AuroraConfig = toml::from_str(legacy_toml).unwrap();
        assert_eq!(parsed.tcc_offset, 10);
        assert_eq!(parsed.gpu_core_offset_mhz, 0);
        assert_eq!(parsed.gpu_mem_offset_mhz, 0);
        assert_eq!(parsed.touchpad_backlight_enabled, None);
        assert_eq!(parsed.boot_sound_enabled, None);
    }
}
