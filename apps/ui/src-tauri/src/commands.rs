use auroracore_hw::model::ThermalMode;
use auroracore_ipc::config::{FanConfigEntry, GameProfileRule};
use auroracore_ipc::messages::{IpcRequest, IpcResponse, ServiceStatus};
use auroracore_ipc::pipe::send_request;

#[cfg(test)]
pub fn roundtrip_ipc_json(req: &IpcRequest) -> Result<IpcRequest, String> {
    let json = serde_json::to_string(req).map_err(|e| format!("serialize error: {e}"))?;
    serde_json::from_str::<IpcRequest>(&json).map_err(|e| format!("deserialize error: {e}"))
}

fn send_expect_ok(req: IpcRequest) -> Result<(), String> {
    match send_request(&req).map_err(|e| format!("IPC error: {e}"))? {
        IpcResponse::Ok => Ok(()),
        IpcResponse::Error(msg) => Err(msg),
        other => Err(format!("unexpected IPC response: {other:?}")),
    }
}

#[tauri::command]
pub fn get_status() -> Result<ServiceStatus, String> {
    match send_request(&IpcRequest::GetStatus).map_err(|e| format!("IPC error: {e}"))? {
        IpcResponse::Status(status) => Ok(status),
        IpcResponse::Error(msg) => Err(msg),
        other => Err(format!("unexpected IPC response: {other:?}")),
    }
}

#[tauri::command]
pub fn set_thermal_mode(mode: ThermalMode) -> Result<(), String> {
    send_expect_ok(IpcRequest::SetThermalMode(mode))
}

#[tauri::command]
pub fn toggle_gmode() -> Result<(), String> {
    send_expect_ok(IpcRequest::ToggleGMode)
}

#[tauri::command]
pub fn set_fan_config(entry: FanConfigEntry) -> Result<(), String> {
    send_expect_ok(IpcRequest::SetFanConfig(entry))
}

#[tauri::command]
pub fn set_tcc_offset(offset: u8) -> Result<(), String> {
    send_expect_ok(IpcRequest::SetTccOffset(offset))
}

#[tauri::command]
pub fn set_intel_boost(enabled: bool) -> Result<(), String> {
    send_expect_ok(IpcRequest::SetIntelBoost(enabled))
}

#[tauri::command]
pub fn set_mux_switch(enabled: bool) -> Result<(), String> {
    send_expect_ok(IpcRequest::SetMuxSwitch(enabled))
}

#[tauri::command]
pub fn upsert_game_rule(rule: GameProfileRule) -> Result<(), String> {
    send_expect_ok(IpcRequest::UpsertGameRule(rule))
}

#[tauri::command]
pub fn remove_game_rule(exe_name: String) -> Result<(), String> {
    send_expect_ok(IpcRequest::RemoveGameRule(exe_name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use auroracore_hw::model::{CoolingType, HardwareSnapshot, ThermalMode};
    use auroracore_ipc::config::AuroraConfig;
    use auroracore_ipc::messages::ServiceStatus;

    #[test]
    fn test_commands_serialize_ipc_roundtrip() {
        let req = IpcRequest::SetTccOffset(10);
        let parsed = roundtrip_ipc_json(&req).expect("roundtrip should succeed");
        assert_eq!(parsed, req);

        let status = IpcResponse::Status(ServiceStatus {
            service_version: "0.1.0".to_string(),
            on_ac_power: true,
            active_mode: ThermalMode::Balanced,
            g_mode_active: false,
            active_game: None,
            snapshot: HardwareSnapshot {
                cooling_type: CoolingType::Air,
                active_mode: Some(ThermalMode::Balanced),
                default_mode: Some(ThermalMode::Balanced),
                fans: vec![],
                sensors: vec![],
                tcc: None,
                power: None,
                battery: None,
                gpu: None,
                mux_enabled: Some(true),
                intel_boost_enabled: Some(true),
            },
            config: AuroraConfig::default(),
        });
        let raw = serde_json::to_string(&status).unwrap();
        let decoded: IpcResponse = serde_json::from_str(&raw).unwrap();
        assert_eq!(decoded, status);
    }
}
