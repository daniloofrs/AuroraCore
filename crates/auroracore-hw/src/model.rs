use serde::{Deserialize, Serialize};
use std::fmt;

/// Thermal operating modes exposed by `AWCCWmiMethodFunction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum ThermalMode {
    Custom = 0,
    Quiet = 150,
    Balanced = 151,
    Performance = 152,
    FullSpeed = 153,
    UsttBalanced = 160,
    UsttPerformance = 161,
    UsttCool = 162,
    UsttQuiet = 163,
    UsttFullSpeed = 164,
    UsttBatterySaver = 165,
    GMode = 171,
}

impl ThermalMode {
    /// Returns the raw WMI mode identifier.
    pub const fn id(self) -> u8 {
        self as u8
    }
}

impl TryFrom<u8> for ThermalMode {
    type Error = HwError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Custom),
            150 => Ok(Self::Quiet),
            151 => Ok(Self::Balanced),
            152 => Ok(Self::Performance),
            153 => Ok(Self::FullSpeed),
            160 => Ok(Self::UsttBalanced),
            161 => Ok(Self::UsttPerformance),
            162 => Ok(Self::UsttCool),
            163 => Ok(Self::UsttQuiet),
            164 => Ok(Self::UsttFullSpeed),
            165 => Ok(Self::UsttBatterySaver),
            171 => Ok(Self::GMode),
            _ => Err(HwError::InvalidArgument(format!(
                "unknown thermal mode id: {value}"
            ))),
        }
    }
}

/// Cooling system type reported by `Thermal_Information(0x01)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum CoolingType {
    Air = 1,
    Liquid = 2,
    Unknown = 15,
}

impl From<u32> for CoolingType {
    fn from(value: u32) -> Self {
        match value {
            1 => Self::Air,
            2 => Self::Liquid,
            _ => Self::Unknown,
        }
    }
}

/// Decoded control entry returned by `Thermal_Information((index << 8) | 0x03)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlEntry {
    Fan { id: u8, read_only: bool },
    Sensor { id: u8 },
    Mode(ThermalMode),
}

/// Static fan capabilities discovered from BIOS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanSpec {
    pub id: u8,
    pub is_gpu_cooler: bool,
    pub read_only: bool,
    pub min_rpm: u32,
    pub max_rpm: u32,
    pub sensor_ids: Vec<u8>,
}

/// Live telemetry reading for a single fan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanReading {
    pub id: u8,
    pub rpm: u32,
    pub percent: u8,
    pub effective_temp_c: Option<u32>,
}

/// Live telemetry reading for a thermal sensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SensorReading {
    pub id: u8,
    pub temp_c: u32,
}

/// Thermal Control Circuit (TCC) offset state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TccState {
    pub max_temp_c: u32,
    pub max_offset_c: u32,
    pub current_offset_c: u32,
}

/// AC power adapter state from `PowerInformation`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerAdapterState {
    pub adapter_count: u32,
    pub watts: Vec<u32>,
    pub status: u32,
}

/// Battery telemetry from `DDVWmiMethodFunction`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatteryReport {
    pub design_capacity: u32,
    pub full_charge_capacity: u32,
    pub relative_state_of_charge: u32,
    pub cycle_count: u32,
    pub temperature_c: Option<f32>,
    pub voltage_mv: u32,
    pub design_voltage_mv: u32,
    pub current_ma: Option<i32>,
}

/// Discrete GPU telemetry from optional NVML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuReport {
    pub name: String,
    pub temp_c: u32,
    pub utilization_percent: u32,
    pub graphics_clock_mhz: u32,
    pub power_mw: u32,
}

/// Allowed clock offset range in MHz for a GPU clock domain.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuOcRange {
    pub min_mhz: i32,
    pub max_mhz: i32,
}

/// Current GPU clock/memory offset state and driver-reported ranges from NvAPI.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuOcState {
    pub supported: bool,
    pub core_offset_mhz: i32,
    pub mem_offset_mhz: i32,
    pub core_range: GpuOcRange,
    pub mem_range: GpuOcRange,
}

/// Optional BIOS WMI extras from `AWCCWmiMethodFunction`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiosExtras {
    pub touchpad_backlight_enabled: Option<bool>,
    pub boot_sound_enabled: Option<bool>,
    pub chassis_color: Option<u32>,
    pub platform_properties: Option<u32>,
}

/// Complete hardware telemetry snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HardwareSnapshot {
    pub cooling_type: CoolingType,
    pub active_mode: Option<ThermalMode>,
    pub default_mode: Option<ThermalMode>,
    pub fans: Vec<FanReading>,
    pub sensors: Vec<SensorReading>,
    pub tcc: Option<TccState>,
    pub power: Option<PowerAdapterState>,
    pub battery: Option<BatteryReport>,
    pub gpu: Option<GpuReport>,
    pub mux_enabled: Option<bool>,
    pub intel_boost_enabled: Option<bool>,
    #[serde(default)]
    pub bios_extras: Option<BiosExtras>,
}

/// Errors produced by hardware protocol encoding/decoding or WMI calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HwError {
    UnsupportedOrFailed,
    InvalidArgument(String),
    Wmi(String),
}

impl fmt::Display for HwError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedOrFailed => write!(f, "WMI call unsupported or failed (0xFFFFFFFF)"),
            Self::InvalidArgument(msg) => write!(f, "invalid hardware argument: {msg}"),
            Self::Wmi(msg) => write!(f, "WMI error: {msg}"),
        }
    }
}

impl std::error::Error for HwError {}
