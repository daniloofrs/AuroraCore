use crate::ddv;
use crate::model::{
    BiosExtras, ControlEntry, CoolingType, FanReading, FanSpec, HardwareSnapshot, HwError,
    PowerAdapterState, SensorReading, TccState, ThermalMode,
};
use crate::nvml::NvmlProbe;
use crate::protocol::{
    decode_control_counts, decode_control_entry, decode_wmi_argr, encode_boot_sound_set,
    encode_control_by_index, encode_fan_max_rpm, encode_fan_min_rpm, encode_fan_offset,
    encode_fan_percent, encode_fan_rpm, encode_fan_sensor_at, encode_fan_sensor_count,
    encode_intel_boost_set, encode_mux_set, encode_sensor_temp, encode_tcc_set,
    encode_thermal_mode, encode_touchpad_backlight_set,
};
use crate::wmi::WmiTransport;
use std::collections::HashMap;
use std::sync::Mutex;

const GPU_COOLER_FAN_ID: u8 = 51;
const MAX_SENSORS_PER_FAN: u32 = 48;
const MAX_POWER_ADAPTERS: u32 = 8;

/// Abstraction over hardware discovery, telemetry polling, and thermal/power controls.
pub trait HardwareBackend: Send + Sync {
    fn fans(&self) -> &[FanSpec];
    fn supported_modes(&self) -> &[ThermalMode];
    fn poll_snapshot(&self) -> Result<HardwareSnapshot, HwError>;
    fn apply_thermal_mode(&self, mode: ThermalMode) -> Result<(), HwError>;
    fn set_fan_offset(&self, fan_id: u8, addon_percent: u8) -> Result<(), HwError>;
    fn set_tcc_offset(&self, offset: u8) -> Result<(), HwError>;
    fn set_mux_switch(&self, enable: bool) -> Result<(), HwError>;
    fn set_intel_boost(&self, enable: bool) -> Result<(), HwError>;
    fn set_touchpad_backlight(&self, _enable: bool) -> Result<(), HwError> {
        Err(HwError::UnsupportedOrFailed)
    }
    fn set_boot_sound(&self, _enable: bool) -> Result<(), HwError> {
        Err(HwError::UnsupportedOrFailed)
    }
}

/// Alienware 16 Aurora hardware backend backed by a [`WmiTransport`] and optional [`NvmlProbe`].
pub struct AuroraHardware<T: WmiTransport> {
    transport: T,
    nvml: Option<NvmlProbe>,
    cooling_type: CoolingType,
    default_mode: Option<ThermalMode>,
    active_mode: Mutex<Option<ThermalMode>>,
    fans: Vec<FanSpec>,
    sensor_ids: Vec<u8>,
    supported_modes: Vec<ThermalMode>,
    chassis_color: Option<u32>,
    platform_properties: Option<u32>,
}

impl<T: WmiTransport> AuroraHardware<T> {
    /// Discovers BIOS fans, sensors, and thermal modes using the supplied transport.
    pub fn new_with_transport(transport: T, nvml: Option<NvmlProbe>) -> Result<Self, HwError> {
        let cooling_type = transport
            .invoke_awcc("Thermal_Information", 0x01)
            .and_then(decode_wmi_argr)
            .map(CoolingType::from)
            .unwrap_or(CoolingType::Unknown);

        let raw_counts = decode_wmi_argr(transport.invoke_awcc("Thermal_Information", 0x02)?)?;
        let total_controls = decode_control_counts(raw_counts);

        let default_mode = transport
            .invoke_awcc("Thermal_Information", 0x0A)
            .and_then(decode_wmi_argr)
            .ok()
            .and_then(|v| ThermalMode::try_from((v & 0xFF) as u8).ok());

        let mut fans = Vec::new();
        let mut sensor_ids = Vec::new();
        let mut supported_modes = Vec::new();

        for idx in 0..total_controls {
            let index = u8::try_from(idx).map_err(|_| {
                HwError::InvalidArgument(format!("control index {idx} exceeds u8"))
            })?;
            let raw_entry =
                transport.invoke_awcc("Thermal_Information", encode_control_by_index(index))?;
            match decode_control_entry(raw_entry)? {
                ControlEntry::Fan { id, read_only } => {
                    let min_rpm = transport
                        .invoke_awcc("Thermal_Information", encode_fan_min_rpm(id)?)
                        .and_then(decode_wmi_argr)
                        .unwrap_or(0);
                    let max_rpm = transport
                        .invoke_awcc("Thermal_Information", encode_fan_max_rpm(id)?)
                        .and_then(decode_wmi_argr)
                        .unwrap_or(0);
                    let sensor_count = transport
                        .invoke_awcc("GetFanSensors", encode_fan_sensor_count(id)?)
                        .and_then(decode_wmi_argr)
                        .unwrap_or(0);
                    if sensor_count > MAX_SENSORS_PER_FAN {
                        return Err(HwError::InvalidArgument(format!(
                            "fan {id} reported {sensor_count} sensors (max {MAX_SENSORS_PER_FAN})"
                        )));
                    }

                    let mut fan_sensors = Vec::with_capacity(sensor_count as usize);
                    for s_idx in 0..sensor_count {
                        let s_idx_u8 = u8::try_from(s_idx).map_err(|_| {
                            HwError::InvalidArgument(format!("sensor index {s_idx} exceeds u8"))
                        })?;
                        if let Ok(sid) = transport
                            .invoke_awcc("GetFanSensors", encode_fan_sensor_at(id, s_idx_u8)?)
                            .and_then(decode_wmi_argr)
                        {
                            fan_sensors.push((sid & 0xFF) as u8);
                        }
                    }

                    fans.push(FanSpec {
                        id,
                        is_gpu_cooler: id == GPU_COOLER_FAN_ID,
                        read_only,
                        min_rpm,
                        max_rpm,
                        sensor_ids: fan_sensors,
                    });
                }
                ControlEntry::Sensor { id } => sensor_ids.push(id),
                ControlEntry::Mode(mode) => supported_modes.push(mode),
            }
        }

        let chassis_color = transport
            .invoke_awcc("ReadChassisColor", 0)
            .and_then(decode_wmi_argr)
            .ok();
        let platform_properties = transport
            .invoke_awcc("ReadPlatformProperties", 0)
            .and_then(decode_wmi_argr)
            .ok();

        Ok(Self {
            transport,
            nvml,
            cooling_type,
            default_mode,
            active_mode: Mutex::new(default_mode),
            fans,
            sensor_ids,
            supported_modes,
            chassis_color,
            platform_properties,
        })
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn cooling_type(&self) -> CoolingType {
        self.cooling_type
    }

    pub fn default_mode(&self) -> Option<ThermalMode> {
        self.default_mode
    }

    pub fn sensor_ids(&self) -> &[u8] {
        &self.sensor_ids
    }

    fn read_tcc(&self) -> Option<TccState> {
        let max_temp_c = self
            .transport
            .invoke_awcc("TccControl", 1)
            .and_then(decode_wmi_argr)
            .unwrap_or(100);
        let max_offset_c = self
            .transport
            .invoke_awcc("TccControl", 2)
            .and_then(decode_wmi_argr)
            .ok()?;
        if max_offset_c == 0 {
            return None;
        }
        let current_offset_c = self
            .transport
            .invoke_awcc("TccControl", 3)
            .and_then(decode_wmi_argr)
            .ok()?;
        Some(TccState {
            max_temp_c,
            max_offset_c,
            current_offset_c,
        })
    }

    fn read_power(&self) -> Option<PowerAdapterState> {
        let adapter_count = self
            .transport
            .invoke_awcc("PowerInformation", 1)
            .and_then(decode_wmi_argr)
            .ok()?;
        if adapter_count > MAX_POWER_ADAPTERS {
            return None;
        }
        let mut watts = Vec::with_capacity(adapter_count as usize);
        for idx in 0..adapter_count {
            let w = self
                .transport
                .invoke_awcc("PowerInformation", (idx << 8) | 2)
                .and_then(decode_wmi_argr)
                .unwrap_or(0);
            watts.push(w);
        }
        let status = self
            .transport
            .invoke_awcc("PowerInformation", 4)
            .and_then(decode_wmi_argr)
            .unwrap_or(0);
        Some(PowerAdapterState {
            adapter_count,
            watts,
            status,
        })
    }

    fn read_switch(&self, method: &str) -> Option<bool> {
        let val = self
            .transport
            .invoke_awcc(method, 1)
            .and_then(decode_wmi_argr)
            .ok()?;
        match val {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        }
    }
}

impl<T: WmiTransport> HardwareBackend for AuroraHardware<T> {
    fn fans(&self) -> &[FanSpec] {
        &self.fans
    }

    fn supported_modes(&self) -> &[ThermalMode] {
        &self.supported_modes
    }

    fn poll_snapshot(&self) -> Result<HardwareSnapshot, HwError> {
        let mut sensors = Vec::with_capacity(self.sensor_ids.len());
        let mut temp_map = HashMap::with_capacity(self.sensor_ids.len());

        for &id in &self.sensor_ids {
            if let Ok(temp_c) = self
                .transport
                .invoke_awcc("Thermal_Information", encode_sensor_temp(id)?)
                .and_then(decode_wmi_argr)
            {
                sensors.push(SensorReading { id, temp_c });
                temp_map.insert(id, temp_c);
            }
        }

        let mut fan_readings = Vec::with_capacity(self.fans.len());
        for fan in &self.fans {
            let rpm = self
                .transport
                .invoke_awcc("Thermal_Information", encode_fan_rpm(fan.id)?)
                .and_then(decode_wmi_argr)
                .unwrap_or(0);
            let raw_percent = self
                .transport
                .invoke_awcc("Thermal_Information", encode_fan_percent(fan.id)?)
                .and_then(decode_wmi_argr)
                .map(|v| v.min(100) as u8)
                .unwrap_or(0);
            let percent = if fan.max_rpm > 0
                && raw_percent >= 100
                && rpm < (fan.max_rpm * 95 / 100)
            {
                ((u64::from(rpm) * 100) / u64::from(fan.max_rpm)).min(100) as u8
            } else {
                raw_percent
            };
            let effective_temp_c = fan
                .sensor_ids
                .iter()
                .filter_map(|sid| temp_map.get(sid).copied())
                .max();
            fan_readings.push(FanReading {
                id: fan.id,
                rpm,
                percent,
                effective_temp_c,
            });
        }

        let active_mode = *self.active_mode.lock().unwrap_or_else(|e| e.into_inner());
        let touchpad_backlight_enabled = self.read_switch("TouchpadBacklightStatus");
        let boot_sound_enabled = self.read_switch("SystemSoundBootupAnimationStatus");
        let bios_extras = if touchpad_backlight_enabled.is_some()
            || boot_sound_enabled.is_some()
            || self.chassis_color.is_some()
            || self.platform_properties.is_some()
        {
            Some(BiosExtras {
                touchpad_backlight_enabled,
                boot_sound_enabled,
                chassis_color: self.chassis_color,
                platform_properties: self.platform_properties,
            })
        } else {
            None
        };

        Ok(HardwareSnapshot {
            cooling_type: self.cooling_type,
            active_mode,
            default_mode: self.default_mode,
            fans: fan_readings,
            sensors,
            tcc: self.read_tcc(),
            power: self.read_power(),
            battery: ddv::read_battery_report(&self.transport),
            gpu: self.nvml.as_ref().and_then(NvmlProbe::read_gpu_report),
            mux_enabled: self.read_switch("MUXSwitch"),
            intel_boost_enabled: self.read_switch("IntelBoostSwitch"),
            bios_extras,
        })
    }

    fn apply_thermal_mode(&self, mode: ThermalMode) -> Result<(), HwError> {
        let res = self
            .transport
            .invoke_awcc("Thermal_Control", encode_thermal_mode(mode))?;
        decode_wmi_argr(res)?;
        *self.active_mode.lock().unwrap_or_else(|e| e.into_inner()) = Some(mode);
        Ok(())
    }

    fn set_fan_offset(&self, fan_id: u8, addon_percent: u8) -> Result<(), HwError> {
        let arg2 = encode_fan_offset(fan_id, addon_percent)?;
        let res = self.transport.invoke_awcc("Thermal_Control", arg2)?;
        decode_wmi_argr(res)?;
        Ok(())
    }

    fn set_tcc_offset(&self, offset: u8) -> Result<(), HwError> {
        let arg2 = encode_tcc_set(offset)?;
        let res = self.transport.invoke_awcc("TccControl", arg2)?;
        decode_wmi_argr(res)?;
        Ok(())
    }

    fn set_mux_switch(&self, enable: bool) -> Result<(), HwError> {
        let res = self
            .transport
            .invoke_awcc("MUXSwitch", encode_mux_set(enable))?;
        decode_wmi_argr(res)?;
        Ok(())
    }

    fn set_intel_boost(&self, enable: bool) -> Result<(), HwError> {
        let r1 = self.transport.invoke_awcc("Set_OCUIBIOSControl", 1)?;
        decode_wmi_argr(r1)?;
        let r2 = self.transport.invoke_awcc("BiosOCKnobs", 1)?;
        decode_wmi_argr(r2)?;
        let r3 = self
            .transport
            .invoke_awcc("IntelBoostSwitch", encode_intel_boost_set(enable))?;
        decode_wmi_argr(r3)?;
        Ok(())
    }

    fn set_touchpad_backlight(&self, enable: bool) -> Result<(), HwError> {
        let res = self
            .transport
            .invoke_awcc("TouchpadBacklightStatus", encode_touchpad_backlight_set(enable))?;
        decode_wmi_argr(res)?;
        Ok(())
    }

    fn set_boot_sound(&self, enable: bool) -> Result<(), HwError> {
        let res = self.transport.invoke_awcc(
            "SystemSoundBootupAnimationStatus",
            encode_boot_sound_set(enable),
        )?;
        decode_wmi_argr(res)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    struct MockWmi {
        awcc_responses: HashMap<(&'static str, u32), u32>,
        ddv_responses: HashMap<(&'static str, u32), u32>,
        writes: Mutex<Vec<(&'static str, u32)>>,
    }

    impl WmiTransport for MockWmi {
        fn invoke_awcc(&self, method: &str, arg2: u32) -> Result<u32, HwError> {
            match method {
                "Thermal_Control"
                | "Set_OCUIBIOSControl"
                | "BiosOCKnobs"
                | "IntelBoostSwitch"
                | "MUXSwitch"
                | "TccControl"
                | "TouchpadBacklightStatus"
                | "SystemSoundBootupAnimationStatus"
                    if !(method == "IntelBoostSwitch" && arg2 == 1)
                        && !(method == "MUXSwitch" && arg2 == 1)
                        && !(method == "TouchpadBacklightStatus" && arg2 == 1)
                        && !(method == "SystemSoundBootupAnimationStatus" && arg2 == 1)
                        && !(method == "TccControl" && matches!(arg2, 1 | 2 | 3)) =>
                {
                    let name = match method {
                        "Thermal_Control" => "Thermal_Control",
                        "Set_OCUIBIOSControl" => "Set_OCUIBIOSControl",
                        "BiosOCKnobs" => "BiosOCKnobs",
                        "IntelBoostSwitch" => "IntelBoostSwitch",
                        "MUXSwitch" => "MUXSwitch",
                        "TccControl" => "TccControl",
                        "TouchpadBacklightStatus" => "TouchpadBacklightStatus",
                        "SystemSoundBootupAnimationStatus" => "SystemSoundBootupAnimationStatus",
                        _ => unreachable!(),
                    };
                    self.writes.lock().unwrap().push((name, arg2));
                    Ok(0)
                }
                _ => self
                    .awcc_responses
                    .get(&(method, arg2))
                    .copied()
                    .ok_or(HwError::UnsupportedOrFailed),
            }
        }

        fn invoke_ddv(&self, method: &str, arg2: u32) -> Result<u32, HwError> {
            self.ddv_responses
                .get(&(method, arg2))
                .copied()
                .ok_or(HwError::UnsupportedOrFailed)
        }
    }

    fn ac16250_mock() -> MockWmi {
        let mut awcc = HashMap::new();
        awcc.insert(("Thermal_Information", 0x01), 1); // Air
        awcc.insert(("Thermal_Information", 0x02), 0x0005_0202); // 2+2+5 = 9
        awcc.insert(("Thermal_Information", 0x0A), 160); // UsttBalanced

        // Controls 0..9
        awcc.insert(("Thermal_Information", (0 << 8) | 0x03), 50);
        awcc.insert(("Thermal_Information", (1 << 8) | 0x03), 51);
        awcc.insert(("Thermal_Information", (2 << 8) | 0x03), 1);
        awcc.insert(("Thermal_Information", (3 << 8) | 0x03), 6);
        awcc.insert(("Thermal_Information", (4 << 8) | 0x03), 160);
        awcc.insert(("Thermal_Information", (5 << 8) | 0x03), 161);
        awcc.insert(("Thermal_Information", (6 << 8) | 0x03), 162);
        awcc.insert(("Thermal_Information", (7 << 8) | 0x03), 163);
        awcc.insert(("Thermal_Information", (8 << 8) | 0x03), 164);

        // Fan 50 & 51 limits and readings
        awcc.insert(("Thermal_Information", (50 << 8) | 0x05), 2400);
        awcc.insert(("Thermal_Information", (50 << 8) | 0x06), 40);
        awcc.insert(("Thermal_Information", (50 << 8) | 0x08), 0);
        awcc.insert(("Thermal_Information", (50 << 8) | 0x09), 6000);
        awcc.insert(("GetFanSensors", (50 << 8) | 0x01), 1);
        awcc.insert(("GetFanSensors", (50 << 8) | 0x02), 1);

        awcc.insert(("Thermal_Information", (51 << 8) | 0x05), 2100);
        awcc.insert(("Thermal_Information", (51 << 8) | 0x06), 35);
        awcc.insert(("Thermal_Information", (51 << 8) | 0x08), 0);
        awcc.insert(("Thermal_Information", (51 << 8) | 0x09), 6000);
        awcc.insert(("GetFanSensors", (51 << 8) | 0x01), 1);
        awcc.insert(("GetFanSensors", (51 << 8) | 0x02), 6);

        // Sensors
        awcc.insert(("Thermal_Information", (1 << 8) | 0x04), 62);
        awcc.insert(("Thermal_Information", (6 << 8) | 0x04), 55);

        // TCC
        awcc.insert(("TccControl", 1), 100);
        awcc.insert(("TccControl", 2), 15);
        awcc.insert(("TccControl", 3), 5);

        // Power
        awcc.insert(("PowerInformation", 1), 1);
        awcc.insert(("PowerInformation", 2), 180);
        awcc.insert(("PowerInformation", 4), 1);

        // Switches
        awcc.insert(("MUXSwitch", 1), 1);
        awcc.insert(("IntelBoostSwitch", 1), 2);

        let mut ddv = HashMap::new();
        ddv.insert(("BatteryDesignCapacity", 0), 96_000);
        ddv.insert(("BatteryFullChargeCapacity", 0), 92_500);
        ddv.insert(("BatteryRelativeStateOfCharge", 0), 85);
        ddv.insert(("BatteryCycleCount", 0), 12);
        ddv.insert(("BatteryTemperature", 0), 3050); // 305.0 K -> ~31.85 C
        ddv.insert(("BatteryVoltage", 0), 15_400);
        ddv.insert(("BatteryDesignVoltage", 0), 15_200);
        ddv.insert(("BatteryCurrent", 0), 1250);

        MockWmi {
            awcc_responses: awcc,
            ddv_responses: ddv,
            writes: Mutex::new(Vec::new()),
        }
    }

    #[test]
    fn test_discover_ac16250_fans_sensors_and_modes() {
        let mock = ac16250_mock();
        let hw = AuroraHardware::new_with_transport(mock, None).unwrap();
        assert_eq!(hw.fans().len(), 2);
        assert_eq!(hw.fans()[0].id, 50);
        assert!(!hw.fans()[0].is_gpu_cooler);
        assert_eq!(hw.fans()[0].max_rpm, 6000);
        assert_eq!(hw.fans()[0].sensor_ids, vec![1]);
        assert_eq!(hw.fans()[1].id, 51);
        assert!(hw.fans()[1].is_gpu_cooler);
        assert_eq!(hw.fans()[1].max_rpm, 6000);
        assert_eq!(hw.fans()[1].sensor_ids, vec![6]);
        assert_eq!(
            hw.supported_modes(),
            &[
                ThermalMode::UsttBalanced,
                ThermalMode::UsttPerformance,
                ThermalMode::UsttCool,
                ThermalMode::UsttQuiet,
                ThermalMode::UsttFullSpeed,
            ]
        );
    }

    #[test]
    fn test_intel_boost_write_sequence_unlocks_bios_knobs_first() {
        let mock = ac16250_mock();
        let hw = AuroraHardware::new_with_transport(mock, None).unwrap();
        hw.set_intel_boost(true).unwrap();
        let writes = hw.transport().writes.lock().unwrap();
        assert_eq!(
            writes.as_slice(),
            &[
                ("Set_OCUIBIOSControl", 1),
                ("BiosOCKnobs", 1),
                ("IntelBoostSwitch", (2 << 8) | 2),
            ]
        );
    }

    #[test]
    fn test_poll_snapshot_and_writes() {
        let mock = ac16250_mock();
        let hw = AuroraHardware::new_with_transport(mock, None).unwrap();
        let snap = hw.poll_snapshot().unwrap();
        assert_eq!(snap.cooling_type, CoolingType::Air);
        assert_eq!(snap.default_mode, Some(ThermalMode::UsttBalanced));
        assert_eq!(snap.fans.len(), 2);
        assert_eq!(snap.fans[0].rpm, 2400);
        assert_eq!(snap.fans[0].effective_temp_c, Some(62));
        assert_eq!(snap.fans[1].rpm, 2100);
        assert_eq!(snap.fans[1].effective_temp_c, Some(55));
        assert_eq!(
            snap.tcc,
            Some(TccState {
                max_temp_c: 100,
                max_offset_c: 15,
                current_offset_c: 5,
            })
        );
        assert!(snap.battery.is_some());
        assert_eq!(snap.mux_enabled, Some(false));
        assert_eq!(snap.intel_boost_enabled, Some(true));

        hw.apply_thermal_mode(ThermalMode::GMode).unwrap();
        hw.set_fan_offset(50, 80).unwrap();
        hw.set_tcc_offset(10).unwrap();
        hw.set_mux_switch(true).unwrap();
        let writes = hw.transport().writes.lock().unwrap();
        assert_eq!(
            writes.as_slice(),
            &[
                ("Thermal_Control", (171 << 8) | 1),
                ("Thermal_Control", (80 << 16) | (50 << 8) | 2),
                ("TccControl", (10 << 8) | 4),
                ("MUXSwitch", (2 << 8) | 2),
            ]
        );
    }

    #[test]
    fn test_sentinel_control_counts_rejected() {
        let mut mock = ac16250_mock();
        mock.awcc_responses
            .insert(("Thermal_Information", 0x02), 0xFFFF_FFFF);
        let res = AuroraHardware::new_with_transport(mock, None);
        assert!(matches!(res, Err(HwError::UnsupportedOrFailed)));
    }

    #[test]
    fn test_excessive_sensor_and_adapter_counts_bounded() {
        let mut mock = ac16250_mock();
        mock.awcc_responses
            .insert(("GetFanSensors", (50 << 8) | 0x01), MAX_SENSORS_PER_FAN + 1);
        let res = AuroraHardware::new_with_transport(mock, None);
        assert!(matches!(res, Err(HwError::InvalidArgument(_))));

        let mut mock2 = ac16250_mock();
        mock2
            .awcc_responses
            .insert(("PowerInformation", 1), MAX_POWER_ADAPTERS + 1);
        let hw = AuroraHardware::new_with_transport(mock2, None).unwrap();
        let snap = hw.poll_snapshot().unwrap();
        assert!(snap.power.is_none());
    }

    #[test]
    fn test_fan_percent_falls_back_to_rpm_ratio_when_bios_reports_100_at_low_rpm() {
        let mut mock = ac16250_mock();
        mock.awcc_responses
            .insert(("Thermal_Information", (50 << 8) | 0x05), 1800);
        mock.awcc_responses
            .insert(("Thermal_Information", (50 << 8) | 0x06), 100);
        let hw = AuroraHardware::new_with_transport(mock, None).unwrap();
        let snap = hw.poll_snapshot().unwrap();
        assert_eq!(snap.fans[0].rpm, 1800);
        assert_eq!(snap.fans[0].percent, 30);
    }

    #[test]
    fn test_bios_extras_poll_and_writes() {
        let mut mock = ac16250_mock();
        mock.awcc_responses.insert(("ReadChassisColor", 0), 3);
        mock.awcc_responses
            .insert(("ReadPlatformProperties", 0), 0x1234);
        mock.awcc_responses
            .insert(("TouchpadBacklightStatus", 1), 2);
        mock.awcc_responses
            .insert(("SystemSoundBootupAnimationStatus", 1), 1);

        let hw = AuroraHardware::new_with_transport(mock, None).unwrap();
        let snap = hw.poll_snapshot().unwrap();
        assert_eq!(
            snap.bios_extras,
            Some(BiosExtras {
                touchpad_backlight_enabled: Some(true),
                boot_sound_enabled: Some(false),
                chassis_color: Some(3),
                platform_properties: Some(0x1234),
            })
        );

        hw.set_touchpad_backlight(false).unwrap();
        hw.set_boot_sound(true).unwrap();
        let writes = hw.transport().writes.lock().unwrap();
        assert_eq!(
            writes.as_slice(),
            &[
                ("TouchpadBacklightStatus", (1 << 8) | 2),
                ("SystemSoundBootupAnimationStatus", (2 << 8) | 2),
            ]
        );
    }
}
