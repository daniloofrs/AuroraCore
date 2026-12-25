# AuroraCore Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a 100% native Rust replacement for Alienware Command Center / DellTechHub on the `Alienware 16 Aurora AC16250` (Intel Core 5 210H, RTX 4050 6GB, Windows 11) that keeps combined idle RAM under 10 MB while supporting thermal modes, G-Mode (`F9`), custom fan curves with failsafe, TCC offset, MUX/IntelBoost switches, battery/AC/GPU telemetry, and per-game AC/DC profiles.

**Architecture:** A privileged `LocalSystem` Windows Service (`auroracore-service.exe`) owns serialized `root\WMI` (`AWCCWmiMethodFunction` + `DDVWmiMethodFunction`) access, custom fan-curve evaluation, power/resume handling, and process watching, exposing a zero-UAC Named Pipe (`\\.\pipe\auroracore-ipc`) with SDDL permissions to a minimal pure-Win32 tray daemon (`auroracore-tray.exe`, handling `RawInput` `VK_F17` G-Mode hotkey), a CLI (`auroracore-cli.exe`), and an on-demand **Muelle-style** Tauri v2 + React control panel (`auroracore-ui.exe` — frameless transparent Acrylic backdrop, macOS System Settings `200px` translucent sidebar + grouped cards, traffic-light controls, light/dark auto theme) that exits completely on close (`0 MB` idle).

**Tech Stack:** Rust (`edition = "2021"`), `windows = "0.58"`, `windows-service = "0.7"`, `serde = "1.0"`, `serde_json = "1.0"`, `toml = "0.8"`, `libloading = "0.8"` (optional `nvml.dll`), `tauri = "2"` + `react = "^19"` + `typescript = "^5"` + `vite = "^7"` + `pnpm` (on-demand `apps/ui` only).

**Spec:** [docs/re-hardware-spec.md](../../re-hardware-spec.md)

## Global Constraints

- Target hardware & OS: Windows 11 x86_64 on `Alienware 16 Aurora AC16250` (`Intel(R) Core(TM) 5 210H`, `NVIDIA GeForce RTX 4050 Laptop GPU`, `SystemSKUNumber = 0D35`).
- 100% native Rust (`edition = "2021"`); zero FFI to `T-Troll/alien-tools` or Dell binaries; optional dynamic `libloading` of `nvml.dll` (never fail startup if absent).
- Release profile in root `Cargo.toml`: `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`.
- Idle RAM ceiling: combined Private Bytes of `auroracore-service.exe` + `auroracore-tray.exe` MUST be `< 10 MB`; `auroracore-ui.exe` (Tauri v2, `decorations: false`, `transparent: true`, `shadow: true`, `windowEffects: ["acrylic"]`, `897x644`, `minWidth: 680`, `minHeight: 480`) exits completely on window close (`0 MB` idle).
- WMI contract: namespace `root\WMI`, instance `AWCCWmiMethodFunction.InstanceName="ACPI\\PNP0C14\\AWCC_0"`, serialized via `Mutex`, minimum `5 ms` spacing between thermal calls, and `0xFFFF_FFFF` (`-1i32`) mapped to `Err(HwError::UnsupportedOrFailed)`.
- AC16250 BIOS map: Fan `50` (`0x32`, CPU, sensor `1`, `0..=6000 RPM`), Fan `51` (`0x33`, GPU, sensor `6`, `0..=6000 RPM`), BIOS modes `[160, 161, 162, 163, 164]` + `Custom (0)` + `GMode (171 / 0xAB)`; `EnergySaver` maps to `UsttCool (162)`.
- Named Pipe contract: `\\.\pipe\auroracore-ipc`, SDDL `D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)`, newline-delimited JSON, `MAX_IPC_FRAME_BYTES = 65_536`.

## Review Focus

- **WMI `-1` sentinel misinterpretation:** `0xFFFF_FFFF` (`-1i32`) returned in `argr` must never be treated as a valid sensor ID, temperature, or RPM -> pinned by `test_decode_wmi_argr_rejects_sentinel_u32_max` in Task 1.
- **Thermal runaway or stuck manual fan offset:** A >= `95 °C` spike in `Custom (0)` mode or service stop/drop must immediately restore BIOS control (`UsttFullSpeed` on emergency, `UsttBalanced` on stop) -> pinned by `test_curve_engine_emergency_full_speed_at_95c` in Task 3 and `test_coordinator_shutdown_restores_balanced` in Task 5.
- **Oversized IPC payload or pipe `HANDLE` double-close:** Unbounded newline-less reads can OOM a `LocalSystem` service and raw `HANDLE` wrapping can double-close -> pinned by `test_ipc_bounded_reader_rejects_oversized_frame` and `test_named_pipe_roundtrip_and_clean_disconnect` in Task 4.
- **Spurious F9 / G-Mode hotkey triggers:** Key-up (`RI_KEY_BREAK`), auto-repeat bursts, or `< 200 ms` `VK_LWIN (91)` chords must not toggle G-Mode -> pinned by `test_hotkey_filter_ignores_keyup_repeat_and_lwin_chord` in Task 7.
- **Multi-instance game rules & S3/S4/AC-DC transitions:** Closing one instance of a game while another is still running must keep the game profile active, and AC/DC or `ResumeAutomatic` must reapply the right profile -> pinned by `test_coordinator_ac_dc_multi_instance_game_and_resume` in Task 5.

## File Structure

- `Cargo.toml` — Workspace manifest (`crates/auroracore-hw`, `crates/auroracore-ipc`, `crates/auroracore-service`, `crates/auroracore-cli`, `crates/auroracore-tray`) + size/LTO release profile.
- `crates/auroracore-hw/Cargo.toml` — Hardware crate manifest (`windows`, `serde`, `libloading`).
- `crates/auroracore-hw/src/lib.rs` — Public exports for `model`, `protocol`, `wmi`, `ddv`, `nvml`, `backend`, `curve`.
- `crates/auroracore-hw/src/model.rs` — Domain types (`ThermalMode`, `CoolingType`, `FanSpec`, `FanReading`, `SensorReading`, `TccState`, `BatteryReport`, `GpuReport`, `HardwareSnapshot`, `HwError`).
- `crates/auroracore-hw/src/protocol.rs` — Pure WMI `arg2` bit-packing encoders and `argr` decoders for `AWCCWmiMethodFunction`.
- `crates/auroracore-hw/src/wmi.rs` — `WmiTransport` trait and `ComWmiTransport` (`IWbemLocator`/`IWbemServices::ExecMethod` in `root\WMI` with `5 ms` pacing mutex).
- `crates/auroracore-hw/src/ddv.rs` — `DDVWmiMethodFunction` battery telemetry reader.
- `crates/auroracore-hw/src/nvml.rs` — Optional runtime `nvml.dll` loader for RTX 4050 temperature, utilization, clock, and power.
- `crates/auroracore-hw/src/backend.rs` — `HardwareBackend` trait + `AuroraHardware<T: WmiTransport>` discovery, telemetry polling, and control methods.
- `crates/auroracore-hw/src/curve.rs` — `CurvePoint`, `FanControlMode`, `FanCurveEvaluator` (piecewise-linear interpolation, hysteresis, `>= 95 °C` emergency failsafe).
- `crates/auroracore-ipc/Cargo.toml` — IPC & config crate manifest (`serde`, `serde_json`, `toml`, `windows`).
- `crates/auroracore-ipc/src/lib.rs` — Public exports for `config`, `messages`, `pipe`.
- `crates/auroracore-ipc/src/config.rs` — `AuroraConfig`, `GameProfileRule`, load/save at `%ProgramData%\AuroraCore\config.toml`.
- `crates/auroracore-ipc/src/messages.rs` — `IpcRequest`, `IpcResponse`, `MAX_IPC_FRAME_BYTES`, `read_bounded_frame`, `write_frame`.
- `crates/auroracore-ipc/src/pipe.rs` — Win32 Named Pipe server (`SDDL` zero-UAC) and client (`send_request_to_pipe`).
- `crates/auroracore-service/Cargo.toml` — Service crate manifest (`auroracore-hw`, `auroracore-ipc`, `windows-service`, `windows`).
- `crates/auroracore-service/src/coordinator.rs` — `ServiceCoordinator<H: HardwareBackend>` (mode state, G-Mode snapshot, 1.5 s custom curve loop, failsafe, AC/DC + game rules).
- `crates/auroracore-service/src/process_watch.rs` — `ProcessScanner` trait + ToolHelp32 (`CreateToolhelp32Snapshot`) matched-`.exe` scanner.
- `crates/auroracore-service/src/power.rs` — `PowerRegisterSuspendResumeNotification` (`ResumeAutomatic` 5 s delay) + `GUID_ACDC_POWER_SOURCE` listener.
- `crates/auroracore-service/src/main.rs` — SCM `windows_service` entrypoint + `--console` development mode.
- `scripts/install-service.ps1` — Idempotent `sc.exe` / service installer & uninstaller (`LocalSystem`).
- `crates/auroracore-cli/Cargo.toml` — CLI crate manifest.
- `crates/auroracore-cli/src/args.rs` — Pure CLI argument parser -> `IpcRequest`.
- `crates/auroracore-cli/src/main.rs` — CLI entrypoint printing compact human or `--json` output.
- `crates/auroracore-tray/Cargo.toml` — Pure-Win32 tray crate manifest (`auroracore-ipc`, `windows`).
- `crates/auroracore-tray/src/hotkey.rs` — `HotkeyFilter` (`VK_F17 = 128`, `VK_F20 = 131`, key-up / repeat / `< 200 ms` `VK_LWIN` suppression).
- `crates/auroracore-tray/src/menu.rs` — `TrayAction` enum + Win32 `CreatePopupMenu` builder and tooltip formatter.
- `crates/auroracore-tray/src/main.rs` — `HWND_MESSAGE` + `RegisterRawInputDevices` (`RIDEV_INPUTSINK`) + `Shell_NotifyIconW` + on-demand UI launcher.
- `apps/ui/package.json` — On-demand Muelle-style UI manifest (`react`, `react-dom`, `@tauri-apps/api`, `vite`, `typescript`, `@tauri-apps/cli`, `pnpm`).
- `apps/ui/src-tauri/Cargo.toml` — Tauri v2 Rust backend referencing `../../../crates/auroracore-ipc` and `../../../crates/auroracore-hw`.
- `apps/ui/src-tauri/tauri.conf.json` — Frameless transparent Acrylic window (`897x644`, `minWidth: 680`, `minHeight: 480`, `decorations: false`, `transparent: true`, `windowEffects: ["acrylic"]`).
- `apps/ui/src-tauri/src/commands.rs` — Tauri IPC commands bridging `auroracore-ipc::send_request` (`get_status`, `set_thermal_mode`, `toggle_gmode`, `set_fan_config`, `set_tcc_offset`, `set_intel_boost`, `set_mux_switch`, `upsert_game_rule`, `remove_game_rule`).
- `apps/ui/src-tauri/src/main.rs` — Single-instance mutex (`Global\AuroraCoreUI_SingleInstance`), Acrylic window setup, and full process exit on close (`0 MB` idle).
- `apps/ui/src/styles.css` — Muelle design tokens (`--accent: #0a84ff`, light/dark `prefers-color-scheme`, `200px` translucent `--sidebar`, `--content`, `--card`, `--line`, 11-tick slider, traffic lights, SF Pro / Segoe UI Variable stack).
- `apps/ui/src/controls.tsx` — Muelle-style UI primitives (`Card`, `Row`, `SubRow`, `Toggle`, `Segmented`, `Slider`, `Select`).
- `apps/ui/src/curveMath.ts` & `apps/ui/tests/curveMath.test.mjs` — Pure SVG fan curve point clamping/monotonicity + `node --test` unit test.
- `apps/ui/src/FanCurveEditor.tsx` — Interactive SVG draggable `(°C, %)` curve editor for Fan 50 (CPU) & Fan 51 (GPU).
- `apps/ui/src/App.tsx` — 5 Muelle sidebar sections (`Visão Geral`, `Curvas de Fan`, `Energia & TCC`, `Perfis por Jogo`, `Atalhos & Sistema`), 1 s status polling, 60 s SVG telemetry sparkline, and G-Mode quick toggle.
- `scripts/measure-ram.ps1` — Automated Private Bytes verification asserting `< 10 MB` idle budget.

---

### Task 1: Workspace Scaffold & WMI Bit-Packing Protocol (`auroracore-hw`)

**Files:**
- Create: `Cargo.toml`
- Create: `crates/auroracore-hw/Cargo.toml`
- Create: `crates/auroracore-hw/src/lib.rs`
- Create: `crates/auroracore-hw/src/model.rs`
- Create: `crates/auroracore-hw/src/protocol.rs`

**Interfaces:**
- Consumes: None (foundation crate).
- Produces:
  - `auroracore_hw::model::{ThermalMode, CoolingType, ControlEntry, FanSpec, FanReading, SensorReading, TccState, PowerAdapterState, BatteryReport, GpuReport, HardwareSnapshot, HwError}`
  - `auroracore_hw::protocol::{decode_wmi_argr, encode_thermal_mode, encode_fan_offset, encode_sensor_temp, encode_fan_rpm, encode_fan_percent, encode_fan_min_rpm, encode_fan_max_rpm, encode_control_by_index, encode_fan_sensor_count, encode_fan_sensor_at, encode_tcc_set, encode_mux_set, encode_intel_boost_set, decode_control_counts, decode_control_entry}`

- [ ] **Step 1: Write the failing protocol & sentinel tests**

Create `Cargo.toml`, `crates/auroracore-hw/Cargo.toml`, `crates/auroracore-hw/src/lib.rs`, `crates/auroracore-hw/src/model.rs`, and `crates/auroracore-hw/src/protocol.rs` with stubbed `todo!()` bodies and the unit test module in `crates/auroracore-hw/src/protocol.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ControlEntry, HwError, ThermalMode};

    #[test]
    fn test_decode_wmi_argr_rejects_sentinel_u32_max() {
        assert_eq!(decode_wmi_argr(0xFFFF_FFFF), Err(HwError::UnsupportedOrFailed));
        assert_eq!(decode_wmi_argr(0), Ok(0));
        assert_eq!(decode_wmi_argr(42), Ok(42));
    }

    #[test]
    fn test_encode_thermal_and_fan_commands() {
        // Thermal_Control: (mode << 8) | 1
        assert_eq!(encode_thermal_mode(ThermalMode::UsttBalanced), (160 << 8) | 1);
        assert_eq!(encode_thermal_mode(ThermalMode::GMode), (171 << 8) | 1);
        assert_eq!(encode_thermal_mode(ThermalMode::Custom), 1);

        // Thermal_Control: (offset << 16) | (fan_id << 8) | 2
        assert_eq!(encode_fan_offset(50, 75), Ok((75 << 16) | (50 << 8) | 2));
        assert!(encode_fan_offset(49, 50).is_err());
        assert!(encode_fan_offset(51, 101).is_err());
    }

    #[test]
    fn test_decode_control_counts_and_entries() {
        assert_eq!(decode_control_counts(0x0005_0202), 9);
        assert_eq!(decode_control_entry((1 << 8) | 50), Ok(ControlEntry::Fan { id: 50, read_only: true }));
        assert_eq!(decode_control_entry(51), Ok(ControlEntry::Fan { id: 51, read_only: false }));
        assert_eq!(decode_control_entry(6), Ok(ControlEntry::Sensor { id: 6 }));
        assert_eq!(decode_control_entry(160), Ok(ControlEntry::Mode(ThermalMode::UsttBalanced)));
    }

    #[test]
    fn test_encode_tcc_mux_and_boost() {
        assert_eq!(encode_tcc_set(15), Ok((15 << 8) | 4));
        assert_eq!(encode_mux_set(true), (2 << 8) | 2);
        assert_eq!(encode_mux_set(false), (1 << 8) | 2);
        assert_eq!(encode_intel_boost_set(true), (2 << 8) | 2);
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p auroracore-hw protocol::tests`
Expected: FAIL (panics on `not yet implemented`).

- [ ] **Step 3: Implement `model.rs` and `protocol.rs`**

Define `ThermalMode` (`Custom = 0`, `Quiet = 150`, `Balanced = 151`, `Performance = 152`, `FullSpeed = 153`, `UsttBalanced = 160`, `UsttPerformance = 161`, `UsttCool = 162`, `UsttQuiet = 163`, `UsttFullSpeed = 164`, `UsttBatterySaver = 165`, `GMode = 171`, plus `#[serde(rename_all = "snake_case")]`), `HwError` (`UnsupportedOrFailed`, `InvalidArgument(String)`, `Wmi(String)`), and implement every `encode_*` / `decode_*` function in `crates/auroracore-hw/src/protocol.rs` matching `docs/re-hardware-spec.md` Sections 2 & 3 (`fan_id` in `50..=99`, `sensor_id` in `1..=48`, `addon_percent` in `0..=100`, `mode_id` in `150..=199` or `0`).

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p auroracore-hw protocol::tests`
Expected: PASS (4 passed, 0 failed).

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml crates/auroracore-hw/Cargo.toml crates/auroracore-hw/src/lib.rs crates/auroracore-hw/src/model.rs crates/auroracore-hw/src/protocol.rs
git commit -m "feat(hw): scaffold workspace and implement AWCC WMI bit-packing protocol"
```

---

### Task 2: Hardware Discovery, WMI Pacing Transport, DDV Battery & Optional NVML (`auroracore-hw`)

**Files:**
- Create: `crates/auroracore-hw/src/wmi.rs`
- Create: `crates/auroracore-hw/src/ddv.rs`
- Create: `crates/auroracore-hw/src/nvml.rs`
- Create: `crates/auroracore-hw/src/backend.rs`
- Modify: `crates/auroracore-hw/src/lib.rs`

**Interfaces:**
- Consumes: `auroracore_hw::model::*`, `auroracore_hw::protocol::*`
- Produces:
  - `auroracore_hw::wmi::{WmiTransport, ComWmiTransport}` (`fn invoke_awcc(&self, method: &str, arg2: u32) -> Result<u32, HwError>`, `fn invoke_ddv(&self, method: &str, arg2: u32) -> Result<u32, HwError>`)
  - `auroracore_hw::nvml::{NvmlProbe, read_gpu_report}`
  - `auroracore_hw::backend::{HardwareBackend, AuroraHardware<T: WmiTransport>}`

- [ ] **Step 1: Write the failing hardware discovery & telemetry tests with `MockWmiTransport`**

Add tests in `crates/auroracore-hw/src/backend.rs` simulating the exact `Alienware 16 Aurora AC16250` BIOS table (Fan `50` sensor `[1]`, Fan `51` sensor `[6]`, `max_rpm = 6000`, modes `[160, 161, 162, 163, 164]`, `TccControl` `100/15/5`):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    struct MockWmi {
        responses: HashMap<(&'static str, u32), u32>,
        writes: Mutex<Vec<(&'static str, u32)>>,
    }

    #[test]
    fn test_discover_ac16250_fans_sensors_and_modes() {
        let mock = ac16250_mock();
        let hw = AuroraHardware::new_with_transport(mock, None).unwrap();
        assert_eq!(hw.fans().len(), 2);
        assert_eq!(hw.fans()[0].id, 50);
        assert_eq!(hw.fans()[0].sensor_ids, vec![1]);
        assert_eq!(hw.fans()[1].id, 51);
        assert!(hw.fans()[1].is_gpu_cooler);
        assert_eq!(hw.fans()[1].sensor_ids, vec![6]);
        assert_eq!(hw.supported_modes(), &[
            ThermalMode::UsttBalanced,
            ThermalMode::UsttPerformance,
            ThermalMode::UsttCool,
            ThermalMode::UsttQuiet,
            ThermalMode::UsttFullSpeed,
        ]);
    }

    #[test]
    fn test_intel_boost_write_sequence_unlocks_bios_knobs_first() {
        let mock = ac16250_mock();
        let hw = AuroraHardware::new_with_transport(mock, None).unwrap();
        hw.set_intel_boost(true).unwrap();
        let writes = hw.transport().writes.lock().unwrap();
        assert_eq!(writes.as_slice(), &[
            ("Set_OCUIBIOSControl", 1),
            ("BiosOCKnobs", 1),
            ("IntelBoostSwitch", (2 << 8) | 2),
        ]);
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p auroracore-hw backend::tests`
Expected: FAIL (modules/symbols not defined).

- [ ] **Step 3: Implement `wmi.rs`, `ddv.rs`, `nvml.rs`, and `backend.rs`**

- In `wmi.rs`: define `pub trait WmiTransport: Send + Sync` and `ComWmiTransport` using `windows::Win32::System::Wmi::{IWbemLocator, IWbemServices, CoInitializeEx, CoCreateInstance, ...}` connected to `root\WMI`, invoking `AWCCWmiMethodFunction.InstanceName="ACPI\\PNP0C14\\AWCC_0"` and `DDVWmiMethodFunction` inside a `Mutex<Instant>` that enforces `>= 5 ms` spacing between consecutive thermal WMI calls.
- In `ddv.rs`: read `BatteryDesignCapacity`, `BatteryFullChargeCapacity`, `BatteryRelativeStateOfCharge`, `BatteryCycleCount`, `BatteryTemperature`, `BatteryVoltage` via `invoke_ddv`, returning `Option<BatteryReport>` (graceful `None` if unavailable).
- In `nvml.rs`: load `nvml.dll` optionally via `libloading::Library::new("nvml.dll")`, query `nvmlInit_v2`, `nvmlDeviceGetHandleByIndex_v2(0)`, temperature, utilization, graphics clock, and power milliwatts; return `None` if `nvml.dll` is missing.
- In `backend.rs`: define `pub trait HardwareBackend: Send + Sync` (`fans`, `supported_modes`, `poll_snapshot`, `apply_thermal_mode`, `set_fan_offset`, `set_tcc_offset`, `set_mux_switch`, `set_intel_boost`) and implement it for `AuroraHardware<T: WmiTransport>`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p auroracore-hw`
Expected: PASS (all unit tests pass without needing Admin or live WMI).

- [ ] **Step 5: Commit**

```bash
git add crates/auroracore-hw/src/
git commit -m "feat(hw): add WMI COM transport, AC16250 discovery, DDV battery, and optional NVML"
```

---

### Task 3: Piecewise-Linear Fan Curve Evaluator, Hysteresis & Emergency Failsafe (`auroracore-hw::curve`)

**Files:**
- Create: `crates/auroracore-hw/src/curve.rs`
- Modify: `crates/auroracore-hw/src/lib.rs`

**Interfaces:**
- Consumes: `auroracore_hw::model::HwError`
- Produces:
  - `auroracore_hw::curve::{CurvePoint, FanControlMode, FanCurveEvaluator, CurveDecision, DEFAULT_EMERGENCY_TEMP_C}` (`DEFAULT_EMERGENCY_TEMP_C = 95`)

- [ ] **Step 1: Write the failing curve interpolation, hysteresis, and 95 °C failsafe tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_piecewise_linear_interpolation_and_hysteresis() {
        let points = vec![
            CurvePoint { temp_c: 40, percent: 20 },
            CurvePoint { temp_c: 70, percent: 60 },
            CurvePoint { temp_c: 85, percent: 100 },
        ];
        let mut eval = FanCurveEvaluator::new(50, points, 3).unwrap();
        assert_eq!(eval.evaluate(55), CurveDecision::SetOffset(40));
        // Within 3% hysteresis band -> Hold
        assert_eq!(eval.evaluate(56), CurveDecision::Hold);
        // Outside hysteresis band -> SetOffset(60)
        assert_eq!(eval.evaluate(70), CurveDecision::SetOffset(60));
    }

    #[test]
    fn test_curve_engine_emergency_full_speed_at_95c() {
        let points = vec![
            CurvePoint { temp_c: 40, percent: 20 },
            CurvePoint { temp_c: 90, percent: 80 },
        ];
        let mut eval = FanCurveEvaluator::new(50, points, 3).unwrap();
        assert_eq!(eval.evaluate(95), CurveDecision::EmergencyFullSpeed);
        assert_eq!(eval.evaluate(99), CurveDecision::EmergencyFullSpeed);
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p auroracore-hw curve::tests`
Expected: FAIL (module not defined).

- [ ] **Step 3: Implement `curve.rs`**

Validate that `points` is non-empty, strictly increasing in `temp_c`, and all `percent <= 100`; clamp temperatures below first point to `points[0].percent` and above last point to `points.last().percent`, returning `CurveDecision::EmergencyFullSpeed` whenever `temp_c >= DEFAULT_EMERGENCY_TEMP_C` (`95`).

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p auroracore-hw curve::tests`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/auroracore-hw/src/curve.rs crates/auroracore-hw/src/lib.rs
git commit -m "feat(hw): add piecewise-linear fan curve evaluator with hysteresis and 95C failsafe"
```

---

### Task 4: Config Schema & Bounded Zero-UAC Named Pipe IPC (`auroracore-ipc`)

**Files:**
- Create: `crates/auroracore-ipc/Cargo.toml`
- Create: `crates/auroracore-ipc/src/lib.rs`
- Create: `crates/auroracore-ipc/src/config.rs`
- Create: `crates/auroracore-ipc/src/messages.rs`
- Create: `crates/auroracore-ipc/src/pipe.rs`

**Interfaces:**
- Consumes: `auroracore_hw::model::*`, `auroracore_hw::curve::{CurvePoint, FanControlMode}`
- Produces:
  - `auroracore_ipc::config::{AuroraConfig, FanConfigEntry, GameProfileRule, DEFAULT_CONFIG_PATH}`
  - `auroracore_ipc::messages::{IpcRequest, IpcResponse, ServiceStatus, MAX_IPC_FRAME_BYTES, read_bounded_frame, write_frame}`
  - `auroracore_ipc::pipe::{PIPE_NAME, PIPE_SDDL, PipeServer, send_request_to_pipe, send_request}`

- [ ] **Step 1: Write the failing bounded frame, config roundtrip, and Named Pipe tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_ipc_bounded_reader_rejects_oversized_frame() {
        let oversized = vec![b'a'; MAX_IPC_FRAME_BYTES + 128];
        let mut cursor = Cursor::new(oversized);
        let err = read_bounded_frame(&mut cursor, MAX_IPC_FRAME_BYTES).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }
}
```

And in `crates/auroracore-ipc/src/pipe.rs`:
```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::{IpcRequest, IpcResponse};

    #[test]
    fn test_named_pipe_roundtrip_and_clean_disconnect() {
        let pipe_name = format!(r"\\.\pipe\auroracore-ipc-test-{}", std::process::id());
        let server = PipeServer::bind(&pipe_name).unwrap();
        let handle = std::thread::spawn(move || {
            server.serve_one(|req| match req {
                IpcRequest::Ping => IpcResponse::Pong,
                _ => IpcResponse::Error("unexpected".into()),
            }).unwrap();
        });
        std::thread::sleep(std::time::Duration::from_millis(40));
        let resp = send_request_to_pipe(&pipe_name, &IpcRequest::Ping).unwrap();
        assert!(matches!(resp, IpcResponse::Pong));
        handle.join().unwrap();
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p auroracore-ipc`
Expected: FAIL (crate/modules not defined).

- [ ] **Step 3: Implement `config.rs`, `messages.rs`, and `pipe.rs`**

- `PIPE_NAME = r"\\.\pipe\auroracore-ipc"`, `PIPE_SDDL = "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)"`, `MAX_IPC_FRAME_BYTES = 65_536`.
- In `pipe.rs`, wrap the `HANDLE` in a single owning `OwnedPipeHandle` (`File::from_raw_handle` only — never clone or call `CloseHandle` separately on the raw handle after `File` owns it).
- `AuroraConfig` serializes/deserializes via `toml` with `ac_default_mode: ThermalMode`, `dc_default_mode: ThermalMode`, `tcc_offset: u8`, `fans: Vec<FanConfigEntry>`, `game_rules: Vec<GameProfileRule>`.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p auroracore-ipc`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/auroracore-ipc/
git commit -m "feat(ipc): add config persistence and bounded SDDL Named Pipe transport"
```

---

### Task 5: Service Coordinator, Process Watcher, Power Events & Windows Service (`auroracore-service`)

**Files:**
- Create: `crates/auroracore-service/Cargo.toml`
- Create: `crates/auroracore-service/src/coordinator.rs`
- Create: `crates/auroracore-service/src/process_watch.rs`
- Create: `crates/auroracore-service/src/power.rs`
- Create: `crates/auroracore-service/src/main.rs`
- Create: `scripts/install-service.ps1`

**Interfaces:**
- Consumes: `auroracore_hw::backend::HardwareBackend`, `auroracore_hw::curve::*`, `auroracore_ipc::*`
- Produces:
  - `auroracore_service::coordinator::ServiceCoordinator<H: HardwareBackend>` (`handle_request(&self, IpcRequest) -> IpcResponse`, `tick(&self, &[String])`, `on_power_ac_dc(&self, bool)`, `on_system_resume(&self)`, `shutdown(&self)`)
  - `auroracore_service::process_watch::scan_running_exes() -> Vec<String>`
  - `auroracore-service.exe` (SCM service `"AuroraCoreService"` + `--console` dev mode)

- [ ] **Step 1: Write the failing coordinator, failsafe, multi-instance game, and AC/DC tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_coordinator_shutdown_restores_balanced() {
        let coord = new_test_coordinator_in_custom_mode();
        coord.shutdown();
        assert_eq!(coord.backend().last_applied_mode(), Some(ThermalMode::UsttBalanced));
    }

    #[test]
    fn test_coordinator_ac_dc_multi_instance_game_and_resume() {
        let coord = new_test_coordinator_with_game_rule("cyberpunk2077.exe", ThermalMode::UsttPerformance, ThermalMode::UsttCool);
        // Two instances running on AC -> UsttPerformance
        coord.tick(&["cyberpunk2077.exe".into(), "cyberpunk2077.exe".into()]);
        assert_eq!(coord.active_mode(), ThermalMode::UsttPerformance);
        // One instance closes, one remains -> stays UsttPerformance
        coord.tick(&["cyberpunk2077.exe".into()]);
        assert_eq!(coord.active_mode(), ThermalMode::UsttPerformance);
        // Unplug AC while game still running -> switches to DC game mode (UsttCool)
        coord.on_power_ac_dc(false);
        assert_eq!(coord.active_mode(), ThermalMode::UsttCool);
        // Last instance closes -> returns to DC default
        coord.tick(&[]);
        assert_eq!(coord.active_mode(), ThermalMode::UsttQuiet);
        // S3/S4 resume reapplies active mode
        coord.on_system_resume();
        assert!(coord.backend().apply_count() >= 4);
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p auroracore-service`
Expected: FAIL (crate/modules not defined).

- [ ] **Step 3: Implement `coordinator.rs`, `process_watch.rs`, `power.rs`, `main.rs`, and `scripts/install-service.ps1`**

- `ServiceCoordinator`: tracks `g_mode_prev_mode`, `is_on_ac`, `active_game_rule`, and per-fan `FanCurveEvaluator`s; ticks every `1.5 s` in `Custom` mode and triggers `ThermalMode::UsttFullSpeed` if any sensor reaches `>= 95 °C`.
- `process_watch.rs`: uses `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)` + `Process32FirstW` / `Process32NextW` (no WMI event overhead) returning lowercase `.exe` names.
- `power.rs`: registers `PowerRegisterSuspendResumeNotification` (`PBT_APMRESUMEAUTOMATIC` -> sleep `5 s` -> `on_system_resume()`) and `PowerSettingRegisterNotification(GUID_ACDC_POWER_SOURCE)`.
- `main.rs`: supports `--console` for local testing and `windows_service::service_dispatcher::start("AuroraCoreService", ...)` for `LocalSystem`.
- `scripts/install-service.ps1`: installs/starts/stops/uninstalls `AuroraCoreService` (`sc.exe create` with `start= auto`, `LocalSystem`).

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p auroracore-service`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/auroracore-service/ scripts/install-service.ps1
git commit -m "feat(service): add thermal coordinator, ToolHelp32 watcher, power resume, and SCM service"
```

---

### Task 6: Ultralight CLI Client (`auroracore-cli`)

**Files:**
- Create: `crates/auroracore-cli/Cargo.toml`
- Create: `crates/auroracore-cli/src/args.rs`
- Create: `crates/auroracore-cli/src/main.rs`

**Interfaces:**
- Consumes: `auroracore_ipc::{messages::*, pipe::send_request}`
- Produces: `auroracore_cli::args::parse_args(&[String]) -> Result<CliCommand, String>` and `auroracore-cli.exe`

- [ ] **Step 1: Write the failing CLI argument parser tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_cli_commands() {
        assert_eq!(parse_args(&["status".into(), "--json".into()]), Ok(CliCommand::Status { json: true }));
        assert_eq!(parse_args(&["mode".into(), "performance".into()]), Ok(CliCommand::SetMode(ThermalMode::UsttPerformance)));
        assert_eq!(parse_args(&["gmode".into(), "toggle".into()]), Ok(CliCommand::GModeToggle));
        assert_eq!(parse_args(&["tcc".into(), "10".into()]), Ok(CliCommand::SetTcc(10)));
        assert!(parse_args(&["mode".into(), "invalid".into()]).is_err());
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p auroracore-cli`
Expected: FAIL.

- [ ] **Step 3: Implement `args.rs` and `main.rs`**

Support `status [--json]`, `mode <quiet|balanced|cool|performance|full_speed|custom>`, `gmode <on|off|toggle>`, `fan <50|51> <auto|offset <0..100>>`, `tcc <0..15>`, `boost <on|off>`, `mux <on|off>`, and `profile <list|add|remove>`. Keep dependencies minimal (`auroracore-ipc`, `serde_json`, `auroracore-hw`).

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p auroracore-cli`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/auroracore-cli/
git commit -m "feat(cli): add zero-bloat auroracore-cli client"
```

---

### Task 7: Pure-Win32 Tray Resident & Raw Input F9/G-Key Daemon (`auroracore-tray`)

**Files:**
- Create: `crates/auroracore-tray/Cargo.toml`
- Create: `crates/auroracore-tray/src/hotkey.rs`
- Create: `crates/auroracore-tray/src/menu.rs`
- Create: `crates/auroracore-tray/src/main.rs`

**Interfaces:**
- Consumes: `auroracore_ipc::{messages::*, pipe::send_request}`
- Produces:
  - `auroracore_tray::hotkey::{HotkeyFilter, HotkeyAction, RawKeyEvent}` (`VK_F17 = 128`, `VK_F20 = 131`, `VK_LWIN = 91`, `LWIN_SUPPRESS_MS = 200`, `DEBOUNCE_MS = 250`)
  - `auroracore-tray.exe` (`#![windows_subsystem = "windows"]`)

- [ ] **Step 1: Write the failing `HotkeyFilter` tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hotkey_filter_ignores_keyup_repeat_and_lwin_chord() {
        let mut filter = HotkeyFilter::new();
        // Key-up (RI_KEY_BREAK = 1) must be ignored
        assert_eq!(filter.process(RawKeyEvent { vkey: 128, make_code: 0, flags: 1, now_ms: 1000 }), None);
        // LWIN pressed at 2000ms -> F17 at 2150ms (<200ms) must be ignored
        assert_eq!(filter.process(RawKeyEvent { vkey: 91, make_code: 0, flags: 0, now_ms: 2000 }), None);
        assert_eq!(filter.process(RawKeyEvent { vkey: 128, make_code: 0, flags: 0, now_ms: 2150 }), None);
        // F17 at 2500ms -> ToggleGMode
        assert_eq!(filter.process(RawKeyEvent { vkey: 128, make_code: 0, flags: 0, now_ms: 2500 }), Some(HotkeyAction::ToggleGMode));
        // Repeat burst within 250ms -> ignored
        assert_eq!(filter.process(RawKeyEvent { vkey: 128, make_code: 0, flags: 2, now_ms: 2600 }), None);
        // Stealth F20 (vkey 131) after debounce
        assert_eq!(filter.process(RawKeyEvent { vkey: 131, make_code: 0, flags: 0, now_ms: 3000 }), Some(HotkeyAction::ToggleStealthQuiet));
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p auroracore-tray`
Expected: FAIL.

- [ ] **Step 3: Implement `hotkey.rs`, `menu.rs`, and `main.rs`**

- Create a `HWND_MESSAGE` window, register `RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_INPUTSINK, hwndTarget }` to receive `WM_INPUT` globally (including fullscreen games).
- On `HotkeyAction::ToggleGMode`, call `send_request(&IpcRequest::ToggleGMode)` on a worker thread so the Win32 message loop never blocks.
- Build `Shell_NotifyIconW` icon + `CreatePopupMenu` with thermal mode items, `G-Mode`, `Abrir AuroraCore` (spawns sibling `auroracore-ui.exe` via `CreateProcessW`), and `Sair`.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p auroracore-tray`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/auroracore-tray/
git commit -m "feat(tray): add pure-Win32 tray resident and RawInput F9 G-Mode hotkey listener"
```

---

### Task 8: On-Demand Muelle-Style Tauri v2 Control Panel & `< 10 MB` RAM Gate (`apps/ui`)

**Files:**
- Create: `apps/ui/package.json`
- Create: `apps/ui/index.html`
- Create: `apps/ui/tsconfig.json`
- Create: `apps/ui/vite.config.ts`
- Create: `apps/ui/src-tauri/Cargo.toml`
- Create: `apps/ui/src-tauri/tauri.conf.json`
- Create: `apps/ui/src-tauri/src/commands.rs`
- Create: `apps/ui/src-tauri/src/main.rs`
- Create: `apps/ui/src/styles.css`
- Create: `apps/ui/src/controls.tsx`
- Create: `apps/ui/src/curveMath.ts`
- Create: `apps/ui/src/FanCurveEditor.tsx`
- Create: `apps/ui/src/App.tsx`
- Create: `apps/ui/src/main.tsx`
- Test: `apps/ui/tests/curveMath.test.mjs`
- Create: `scripts/measure-ram.ps1`

**Interfaces:**
- Consumes: `auroracore_ipc::{messages::*, config::*, pipe::send_request}`, `auroracore_hw::curve::CurvePoint`
- Produces:
  - `apps/ui/src/curveMath.ts`: `clampDragPoint(prev: CurvePoint | null, next: CurvePoint | null, candidate: CurvePoint): CurvePoint`
  - `apps/ui/src-tauri/src/commands.rs`: Tauri `#[tauri::command]` handlers (`get_status`, `set_thermal_mode`, `toggle_gmode`, `set_fan_config`, `set_tcc_offset`, `set_intel_boost`, `set_mux_switch`, `upsert_game_rule`, `remove_game_rule`)
  - `auroracore-ui.exe` (Tauri v2 Acrylic frameless window, exits process completely on close -> `0 MB` idle)
  - `scripts/measure-ram.ps1` (asserts `service + tray < 10 MB` Private Bytes)

- [ ] **Step 1: Write the failing curve math and Tauri IPC bridge tests**

Create `apps/ui/package.json` (with `"test": "node --test tests/*.test.mjs"`) and `apps/ui/tests/curveMath.test.mjs`:

```javascript
import assert from "node:assert/strict";
import test from "node:test";
import { clampDragPoint } from "../src/curveMath.ts";

test("clampDragPoint preserves monotonic temp_c and 0..=100 percent bounds", () => {
  const prev = { temp_c: 40, percent: 20 };
  const next = { temp_c: 70, percent: 80 };
  const clamped = clampDragPoint(prev, next, { temp_c: 35, percent: 110 });
  assert.deepEqual(clamped, { temp_c: 41, percent: 100 });
});
```

Also add unit test `test_commands_serialize_ipc_roundtrip` in `apps/ui/src-tauri/src/commands.rs` verifying `IpcRequest::SetTccOffset` / `IpcResponse::Status` JSON roundtrip.

- [ ] **Step 2: Run tests to verify they fail**

Run: `pnpm --dir apps/ui test && cargo test --manifest-path apps/ui/src-tauri/Cargo.toml`
Expected: FAIL (`curveMath.ts` and `commands.rs` not implemented).

- [ ] **Step 3: Implement Muelle-style Tauri v2 UI (`apps/ui`) and `scripts/measure-ram.ps1`**

- `apps/ui/src-tauri/tauri.conf.json`: configure frameless Acrylic window (`897x644`, `minWidth: 680`, `minHeight: 480`, `decorations: false`, `transparent: true`, `shadow: true`, `center: true`, `windowEffects: { effects: ["acrylic"] }`).
- `apps/ui/src-tauri/src/main.rs`: acquire `Global\AuroraCoreUI_SingleInstance` named mutex, register Tauri `invoke_handler` with all `commands.rs` handlers, and exit process completely on `WindowEvent::Destroyed` (`0 MB` idle).
- `apps/ui/src/styles.css` & `apps/ui/src/controls.tsx`: mirror Muelle's macOS System Settings aesthetic (`200px` translucent `--sidebar`, `--accent: #0a84ff`, light/dark `prefers-color-scheme`, traffic-light window controls, grouped `Card`/`Row`/`SubRow`, `Toggle`, `Segmented`, 11-tick `Slider`, `Select`).
- `apps/ui/src/App.tsx` & `apps/ui/src/FanCurveEditor.tsx`: 5 sidebar sections (`Visão Geral` with 60 s SVG sparkline + mode segmented control + G-Mode toggle, `Curvas de Fan` with draggable SVG curves for Fan 50 & Fan 51, `Energia & TCC` with 11-tick TCC slider + MUX/IntelBoost toggles + AC/Battery cards, `Perfis por Jogo` CRUD, `Atalhos & Sistema`), polling `get_status` every `1 s`.
- `scripts/measure-ram.ps1`: builds `--release`, measures `PrivateMemorySize64` and `WorkingSet64` of `auroracore-service` and `auroracore-tray` in idle, verifies `auroracore-ui` is not resident, and exits non-zero if combined Private Bytes >= `10.0 MB`.

- [ ] **Step 4: Run full workspace & UI verification**

Run: `pnpm --dir apps/ui install && pnpm --dir apps/ui test && pnpm --dir apps/ui build && cargo test --workspace && cargo build --workspace --release && cargo build --manifest-path apps/ui/src-tauri/Cargo.toml --release`
Expected: All JS & Rust unit tests PASS; release binaries (`auroracore-service.exe`, `auroracore-tray.exe`, `auroracore-cli.exe`, `auroracore-ui.exe`) compile cleanly.

- [ ] **Step 5: Commit**

```bash
git add apps/ui/ scripts/measure-ram.ps1
git commit -m "feat(ui): add Muelle-style on-demand Tauri v2 control panel and <10MB RAM gate"
```
