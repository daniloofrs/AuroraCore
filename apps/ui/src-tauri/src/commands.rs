use auroracore_hw::model::ThermalMode;
use auroracore_ipc::config::{FanConfigEntry, GameProfileRule};
use auroracore_ipc::messages::{IpcRequest, IpcResponse, ServiceStatus};
use auroracore_ipc::pipe::send_request;

#[cfg(test)]
pub fn roundtrip_ipc_json(req: &IpcRequest) -> Result<IpcRequest, String> {
    let json = serde_json::to_string(req).map_err(|e| format!("serialize error: {e}"))?;
    serde_json::from_str::<IpcRequest>(&json).map_err(|e| format!("deserialize error: {e}"))
}

async fn send_blocking(req: IpcRequest) -> Result<IpcResponse, String> {
    tauri::async_runtime::spawn_blocking(move || send_request(&req))
        .await
        .map_err(|e| format!("IPC task join error: {e}"))?
        .map_err(|e| format!("IPC error: {e}"))
}

async fn send_expect_ok(req: IpcRequest) -> Result<(), String> {
    match send_blocking(req).await? {
        IpcResponse::Ok => Ok(()),
        IpcResponse::Error(msg) => Err(msg),
        other => Err(format!("unexpected IPC response: {other:?}")),
    }
}

#[tauri::command]
pub async fn get_status() -> Result<ServiceStatus, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let resp = send_request(&IpcRequest::GetStatus).map_err(|e| format!("IPC error: {e}"))?;
        match resp {
            IpcResponse::Status(mut status) => {
                if status.snapshot.gpu.is_none() {
                    status.snapshot.gpu = auroracore_hw::nvml::read_gpu_report();
                }
                Ok(status)
            }
            IpcResponse::Error(msg) => Err(msg),
            other => Err(format!("unexpected IPC response: {other:?}")),
        }
    })
    .await
    .map_err(|e| format!("IPC task join error: {e}"))?
}

#[tauri::command]
pub async fn set_thermal_mode(mode: ThermalMode) -> Result<(), String> {
    send_expect_ok(IpcRequest::SetThermalMode(mode)).await
}

#[tauri::command]
pub async fn set_default_mode(ac: bool, mode: ThermalMode) -> Result<(), String> {
    send_expect_ok(IpcRequest::SetDefaultMode { ac, mode }).await
}

#[tauri::command]
pub async fn toggle_gmode() -> Result<(), String> {
    send_expect_ok(IpcRequest::ToggleGMode).await
}

#[tauri::command]
pub async fn set_fan_config(entry: FanConfigEntry) -> Result<(), String> {
    send_expect_ok(IpcRequest::SetFanConfig(entry)).await
}

#[tauri::command]
pub async fn set_tcc_offset(offset: u8) -> Result<(), String> {
    send_expect_ok(IpcRequest::SetTccOffset(offset)).await
}

#[tauri::command]
pub async fn set_intel_boost(enabled: bool) -> Result<(), String> {
    send_expect_ok(IpcRequest::SetIntelBoost(enabled)).await
}

#[tauri::command]
pub async fn set_mux_switch(enabled: bool) -> Result<(), String> {
    send_expect_ok(IpcRequest::SetMuxSwitch(enabled)).await
}

#[tauri::command]
pub async fn upsert_game_rule(rule: GameProfileRule) -> Result<(), String> {
    send_expect_ok(IpcRequest::UpsertGameRule(rule)).await
}

#[tauri::command]
pub async fn remove_game_rule(exe_name: String) -> Result<(), String> {
    send_expect_ok(IpcRequest::RemoveGameRule(exe_name)).await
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
            active_mode: ThermalMode::UsttBalanced,
            g_mode_active: false,
            active_game: None,
            snapshot: HardwareSnapshot {
                cooling_type: CoolingType::Air,
                active_mode: Some(ThermalMode::UsttBalanced),
                default_mode: Some(ThermalMode::UsttBalanced),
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
