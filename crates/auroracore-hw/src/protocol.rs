use crate::model::{ControlEntry, HwError, ThermalMode};

const FAN_ID_RANGE: std::ops::RangeInclusive<u8> = 50..=99;
const SENSOR_ID_RANGE: std::ops::RangeInclusive<u8> = 1..=48;

fn validate_fan_id(fan_id: u8) -> Result<u32, HwError> {
    if FAN_ID_RANGE.contains(&fan_id) {
        Ok(u32::from(fan_id))
    } else {
        Err(HwError::InvalidArgument(format!(
            "fan_id {fan_id} out of range 50..=99"
        )))
    }
}

fn validate_sensor_id(sensor_id: u8) -> Result<u32, HwError> {
    if SENSOR_ID_RANGE.contains(&sensor_id) {
        Ok(u32::from(sensor_id))
    } else {
        Err(HwError::InvalidArgument(format!(
            "sensor_id {sensor_id} out of range 1..=48"
        )))
    }
}

fn encode_fan_info(fan_id: u8, subfunction: u32) -> Result<u32, HwError> {
    let id = validate_fan_id(fan_id)?;
    Ok((id << 8) | subfunction)
}

fn encode_switch_set(enable: bool) -> u32 {
    let value: u32 = if enable { 2 } else { 1 };
    (value << 8) | 0x02
}

/// Decodes a raw WMI `argr` output value, rejecting the `0xFFFF_FFFF` (`-1i32`) sentinel.
pub fn decode_wmi_argr(argr: u32) -> Result<u32, HwError> {
    if argr == u32::MAX {
        Err(HwError::UnsupportedOrFailed)
    } else {
        Ok(argr)
    }
}

/// Encodes `Thermal_Control` `arg2` to apply a thermal mode.
pub fn encode_thermal_mode(mode: ThermalMode) -> u32 {
    (u32::from(mode.id()) << 8) | 0x01
}

/// Encodes `Thermal_Control` `arg2` to set a fan speed offset (`fan_id` in `50..=99`, `addon_percent` in `0..=100`).
pub fn encode_fan_offset(fan_id: u8, addon_percent: u8) -> Result<u32, HwError> {
    let id = validate_fan_id(fan_id)?;
    if addon_percent > 100 {
        return Err(HwError::InvalidArgument(format!(
            "addon_percent {addon_percent} out of range 0..=100"
        )));
    }
    Ok((u32::from(addon_percent) << 16) | (id << 8) | 0x02)
}

/// Encodes `Thermal_Information` `arg2` to read a sensor temperature (`sensor_id` in `1..=48`).
pub fn encode_sensor_temp(sensor_id: u8) -> Result<u32, HwError> {
    let id = validate_sensor_id(sensor_id)?;
    Ok((id << 8) | 0x04)
}

/// Encodes `Thermal_Information` `arg2` to read a fan's current RPM (`fan_id` in `50..=99`).
pub fn encode_fan_rpm(fan_id: u8) -> Result<u32, HwError> {
    encode_fan_info(fan_id, 0x05)
}

/// Encodes `Thermal_Information` `arg2` to read a fan's current percentage (`fan_id` in `50..=99`).
pub fn encode_fan_percent(fan_id: u8) -> Result<u32, HwError> {
    encode_fan_info(fan_id, 0x06)
}

/// Encodes `Thermal_Information` `arg2` to read a fan's minimum RPM (`fan_id` in `50..=99`).
pub fn encode_fan_min_rpm(fan_id: u8) -> Result<u32, HwError> {
    encode_fan_info(fan_id, 0x08)
}

/// Encodes `Thermal_Information` `arg2` to read a fan's maximum RPM (`fan_id` in `50..=99`).
pub fn encode_fan_max_rpm(fan_id: u8) -> Result<u32, HwError> {
    encode_fan_info(fan_id, 0x09)
}

/// Encodes `Thermal_Information` `arg2` to query a control entry by index.
pub fn encode_control_by_index(index: u8) -> u32 {
    (u32::from(index) << 8) | 0x03
}

/// Encodes `GetFanSensors` `arg2` to query the number of sensors associated with a fan.
pub fn encode_fan_sensor_count(fan_id: u8) -> Result<u32, HwError> {
    encode_fan_info(fan_id, 0x01)
}

/// Encodes `GetFanSensors` `arg2` to query sensor `index` associated with `fan_id`.
pub fn encode_fan_sensor_at(fan_id: u8, index: u8) -> Result<u32, HwError> {
    let id = validate_fan_id(fan_id)?;
    Ok((u32::from(index) << 16) | (id << 8) | 0x02)
}

/// Encodes `TccControl` `arg2` to set the TCC temperature offset (`0..=100`).
pub fn encode_tcc_set(offset: u8) -> Result<u32, HwError> {
    if offset > 100 {
        return Err(HwError::InvalidArgument(format!(
            "tcc offset {offset} out of range 0..=100"
        )));
    }
    Ok((u32::from(offset) << 8) | 0x04)
}

/// Encodes `MUXSwitch` `arg2` to enable or disable the MUX switch.
pub fn encode_mux_set(enable: bool) -> u32 {
    encode_switch_set(enable)
}

/// Encodes `IntelBoostSwitch` `arg2` to enable or disable Intel Boost.
pub fn encode_intel_boost_set(enable: bool) -> u32 {
    encode_switch_set(enable)
}

/// Encodes `TouchpadBacklightStatus` `arg2` to enable or disable touchpad backlight.
pub fn encode_touchpad_backlight_set(enable: bool) -> u32 {
    encode_switch_set(enable)
}

/// Encodes `SystemSoundBootupAnimationStatus` `arg2` to enable or disable boot sound.
pub fn encode_boot_sound_set(enable: bool) -> u32 {
    encode_switch_set(enable)
}

/// Decodes `Thermal_Information(0x02)` control count by summing all 4 bytes of `argr`.
pub fn decode_control_counts(argr: u32) -> u32 {
    argr.to_le_bytes().into_iter().map(u32::from).sum()
}

/// Decodes `Thermal_Information((index << 8) | 0x03)` control entry from `argr`.
pub fn decode_control_entry(argr: u32) -> Result<ControlEntry, HwError> {
    let value = decode_wmi_argr(argr)?;
    let id = (value & 0xFF) as u8;
    let read_only = ((value >> 8) & 0xFF) > 0;

    match id {
        1..=48 => Ok(ControlEntry::Sensor { id }),
        50..=99 => Ok(ControlEntry::Fan { id, read_only }),
        0 | 150..=199 => ThermalMode::try_from(id).map(ControlEntry::Mode),
        _ => Err(HwError::InvalidArgument(format!(
            "unknown control entry id: {id}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ControlEntry, HwError, ThermalMode};

    #[test]
    fn test_decode_wmi_argr_rejects_sentinel_u32_max() {
        assert_eq!(
            decode_wmi_argr(0xFFFF_FFFF),
            Err(HwError::UnsupportedOrFailed)
        );
        assert_eq!(decode_wmi_argr(0), Ok(0));
        assert_eq!(decode_wmi_argr(42), Ok(42));
    }

    #[test]
    fn test_encode_thermal_and_fan_commands() {
        // Thermal_Control: (mode << 8) | 1
        assert_eq!(
            encode_thermal_mode(ThermalMode::UsttBalanced),
            (160 << 8) | 1
        );
        assert_eq!(encode_thermal_mode(ThermalMode::GMode), (171 << 8) | 1);
        assert_eq!(encode_thermal_mode(ThermalMode::Custom), 1);

        // Thermal_Control: (offset << 16) | (fan_id << 8) | 2
        assert_eq!(encode_fan_offset(50, 75), Ok((75 << 16) | (50 << 8) | 2));
        assert!(encode_fan_offset(49, 50).is_err());
        assert!(encode_fan_offset(51, 101).is_err());

        // Thermal_Information & GetFanSensors queries
        assert_eq!(encode_sensor_temp(1), Ok((1 << 8) | 4));
        assert!(encode_sensor_temp(0).is_err());
        assert!(encode_sensor_temp(49).is_err());
        assert_eq!(encode_fan_rpm(50), Ok((50 << 8) | 5));
        assert_eq!(encode_fan_percent(51), Ok((51 << 8) | 6));
        assert_eq!(encode_fan_min_rpm(50), Ok((50 << 8) | 8));
        assert_eq!(encode_fan_max_rpm(51), Ok((51 << 8) | 9));
        assert_eq!(encode_control_by_index(2), (2 << 8) | 3);
        assert_eq!(encode_fan_sensor_count(50), Ok((50 << 8) | 1));
        assert_eq!(encode_fan_sensor_at(51, 0), Ok((51 << 8) | 2));
        assert_eq!(encode_fan_sensor_at(51, 1), Ok((1 << 16) | (51 << 8) | 2));
    }

    #[test]
    fn test_decode_control_counts_and_entries() {
        assert_eq!(decode_control_counts(0x0005_0202), 9);
        assert_eq!(
            decode_control_entry((1 << 8) | 50),
            Ok(ControlEntry::Fan {
                id: 50,
                read_only: true
            })
        );
        assert_eq!(
            decode_control_entry(51),
            Ok(ControlEntry::Fan {
                id: 51,
                read_only: false
            })
        );
        assert_eq!(decode_control_entry(6), Ok(ControlEntry::Sensor { id: 6 }));
        assert_eq!(
            decode_control_entry(160),
            Ok(ControlEntry::Mode(ThermalMode::UsttBalanced))
        );
        assert_eq!(
            decode_control_entry(0xFFFF_FFFF),
            Err(HwError::UnsupportedOrFailed)
        );
        assert!(decode_control_entry(49).is_err());
    }

    #[test]
    fn test_encode_tcc_mux_and_boost() {
        assert_eq!(encode_tcc_set(15), Ok((15 << 8) | 4));
        assert!(encode_tcc_set(101).is_err());
        assert_eq!(encode_mux_set(true), (2 << 8) | 2);
        assert_eq!(encode_mux_set(false), (1 << 8) | 2);
        assert_eq!(encode_intel_boost_set(true), (2 << 8) | 2);
        assert_eq!(encode_intel_boost_set(false), (1 << 8) | 2);
        assert_eq!(encode_touchpad_backlight_set(true), (2 << 8) | 2);
        assert_eq!(encode_touchpad_backlight_set(false), (1 << 8) | 2);
        assert_eq!(encode_boot_sound_set(true), (2 << 8) | 2);
        assert_eq!(encode_boot_sound_set(false), (1 << 8) | 2);
    }
}
