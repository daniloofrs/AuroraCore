use crate::model::BatteryReport;
use crate::protocol::decode_wmi_argr;
use crate::wmi::WmiTransport;

fn query_ddv<T: WmiTransport>(transport: &T, method: &str) -> Option<u32> {
    transport
        .invoke_ddv(method, 0)
        .ok()
        .and_then(|raw| decode_wmi_argr(raw).ok())
}

/// Reads battery telemetry from `DDVWmiMethodFunction`, returning `None` if unavailable.
pub fn read_battery_report<T: WmiTransport>(transport: &T) -> Option<BatteryReport> {
    let design_capacity = query_ddv(transport, "BatteryDesignCapacity")?;
    let full_charge_capacity = query_ddv(transport, "BatteryFullChargeCapacity")?;
    let relative_state_of_charge = query_ddv(transport, "BatteryRelativeStateOfCharge")?;
    let cycle_count = query_ddv(transport, "BatteryCycleCount").unwrap_or(0);
    let temperature_c = query_ddv(transport, "BatteryTemperature").and_then(|raw| {
        if raw > 1000 {
            Some((raw as f32 / 10.0) - 273.15)
        } else {
            None
        }
    });
    let voltage_mv = query_ddv(transport, "BatteryVoltage").unwrap_or(0);
    let design_voltage_mv = query_ddv(transport, "BatteryDesignVoltage").unwrap_or(0);
    let current_ma = query_ddv(transport, "BatteryCurrent").map(|raw| raw as i32);

    Some(BatteryReport {
        design_capacity,
        full_charge_capacity,
        relative_state_of_charge,
        cycle_count,
        temperature_c,
        voltage_mv,
        design_voltage_mv,
        current_ma,
    })
}
