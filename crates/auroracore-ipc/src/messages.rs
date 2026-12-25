use crate::config::{AuroraConfig, FanConfigEntry, GameProfileRule};
use auroracore_hw::model::{HardwareSnapshot, ThermalMode};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, BufReader, Read, Write};

/// Maximum allowed newline-delimited JSON IPC frame size in bytes (64 KiB).
pub const MAX_IPC_FRAME_BYTES: usize = 65_536;

/// Live status payload returned by the AuroraCore service.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServiceStatus {
    pub service_version: String,
    pub on_ac_power: bool,
    pub active_mode: ThermalMode,
    pub g_mode_active: bool,
    pub active_game: Option<String>,
    pub snapshot: HardwareSnapshot,
    pub config: AuroraConfig,
}

/// Client-to-service IPC commands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", content = "payload", rename_all = "snake_case")]
pub enum IpcRequest {
    Ping,
    GetStatus,
    SetThermalMode(ThermalMode),
    SetDefaultMode { ac: bool, mode: ThermalMode },
    ToggleGMode,
    SetGMode(bool),
    SetFanConfig(FanConfigEntry),
    SetTccOffset(u8),
    SetIntelBoost(bool),
    SetMuxSwitch(bool),
    SetTouchpadBacklight(bool),
    SetBootSound(bool),
    SetGpuOcConfig {
        core_offset_mhz: i32,
        mem_offset_mhz: i32,
    },
    UpsertGameRule(GameProfileRule),
    RemoveGameRule(String),
}

/// Service-to-client IPC responses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", content = "data", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum IpcResponse {
    Pong,
    Ok,
    Status(ServiceStatus),
    Error(String),
}

/// Reads a single newline-delimited frame, rejecting inputs exceeding `max_bytes`.
pub fn read_bounded_frame<R: Read>(reader: &mut R, max_bytes: usize) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut limited = BufReader::new(reader).take((max_bytes + 1) as u64);
    let n = limited.read_until(b'\n', &mut buf)?;

    if n == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "empty IPC frame",
        ));
    }

    if buf.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("IPC frame exceeds maximum size of {max_bytes} bytes"),
        ));
    }

    if buf.ends_with(b"\n") {
        buf.pop();
        if buf.ends_with(b"\r") {
            buf.pop();
        }
    }

    Ok(buf)
}

/// Writes a single newline-delimited frame, rejecting payloads that exceed `MAX_IPC_FRAME_BYTES` or contain `\n`.
pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> io::Result<()> {
    if payload.len() + 1 > MAX_IPC_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "IPC frame size {} exceeds maximum of {MAX_IPC_FRAME_BYTES} bytes",
                payload.len() + 1
            ),
        ));
    }
    if payload.contains(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "IPC frame payload must not contain raw newline bytes",
        ));
    }

    writer.write_all(payload)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use auroracore_hw::curve::FanControlMode;
    use auroracore_hw::model::CoolingType;
    use std::io::Cursor;

    #[test]
    fn test_ipc_bounded_reader_rejects_oversized_frame() {
        let oversized = vec![b'a'; MAX_IPC_FRAME_BYTES + 128];
        let mut cursor = Cursor::new(oversized);
        let err = read_bounded_frame(&mut cursor, MAX_IPC_FRAME_BYTES).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn test_ipc_frame_write_and_read_roundtrip() {
        let mut wire = Vec::new();
        let req = IpcRequest::SetFanConfig(FanConfigEntry {
            fan_id: 1,
            sensor_id: Some(2),
            mode: FanControlMode::Fixed { percent: 75 },
            hysteresis_percent: 3,
        });
        let encoded = serde_json::to_vec(&req).unwrap();
        write_frame(&mut wire, &encoded).unwrap();

        let mut cursor = Cursor::new(wire);
        let frame = read_bounded_frame(&mut cursor, MAX_IPC_FRAME_BYTES).unwrap();
        let decoded: IpcRequest = serde_json::from_slice(&frame).unwrap();
        assert_eq!(decoded, req);
    }

    #[test]
    fn test_ipc_write_frame_rejects_oversized_payload() {
        let mut wire = Vec::new();
        let oversized = vec![b'x'; MAX_IPC_FRAME_BYTES];
        let err = write_frame(&mut wire, &oversized).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn test_ipc_empty_reader_returns_unexpected_eof() {
        let mut cursor = Cursor::new(Vec::<u8>::new());
        let err = read_bounded_frame(&mut cursor, MAX_IPC_FRAME_BYTES).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn test_ipc_status_response_json_roundtrip() {
        let status = ServiceStatus {
            service_version: "0.1.0".to_string(),
            on_ac_power: true,
            active_mode: ThermalMode::UsttBalanced,
            g_mode_active: false,
            active_game: Some("game.exe".to_string()),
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
                bios_extras: None,
            },
            config: AuroraConfig::default(),
        };
        let resp = IpcResponse::Status(status);
        let json = serde_json::to_vec(&resp).unwrap();
        let parsed: IpcResponse = serde_json::from_slice(&json).unwrap();
        assert_eq!(parsed, resp);

        for req in [
            IpcRequest::SetTouchpadBacklight(true),
            IpcRequest::SetBootSound(false),
            IpcRequest::SetGpuOcConfig {
                core_offset_mhz: 150,
                mem_offset_mhz: 300,
            },
        ] {
            let encoded = serde_json::to_vec(&req).unwrap();
            let decoded: IpcRequest = serde_json::from_slice(&encoded).unwrap();
            assert_eq!(decoded, req);
        }
    }
}
