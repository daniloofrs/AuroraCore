<div align="center">

# AuroraCore

### A lightweight (&lt; 4 MB RAM), native Rust replacement for Alienware Command Center on Windows 11

AuroraCore replaces AWCC / DellTechHub (~1.8 GB RAM) with a pure-Rust `LocalSystem` service, a RawInput tray daemon, a zero-idle Tauri v2 control panel, and an optional click-through Win32 HUD.

[![Rust](https://img.shields.io/badge/rust-100%25%20native-ea580c?logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/platform-Windows%2011%20x64-0969da?logo=windows)](https://github.com/daniloofrs/AuroraCore)
[![RAM](https://img.shields.io/badge/idle%20RAM-3.92%20MB-2ea44f)](scripts/measure-ram.ps1)
[![Release](https://img.shields.io/badge/release-v0.2.0-d0142c?logo=github)](https://github.com/daniloofrs/AuroraCore/releases)
[![License](https://img.shields.io/badge/license-MIT-52525b)](Cargo.toml)

</div>

> [!NOTE]
> **Built & reverse-engineered for `Alienware 16 Aurora AC16250`** (Intel Core 5 210H, NVIDIA RTX 4050 6GB, Windows 11).
>
> Zero FFI to Dell binaries: all WMI (`AWCCWmiMethodFunction` / `DDVWmiMethodFunction`), RawInput (`F9` G-Mode), NvAPI (`PState P0` clock offsets), NVML, and `VID_187C` AlienFX HID calls were mapped directly via clean-room reverse engineering. See [docs/re-hardware-spec.md](docs/re-hardware-spec.md) and [docs/awcc-complete-inventory.md](docs/awcc-complete-inventory.md).

---

### What's included

| Area | Capabilities |
| :--- | :--- |
| **Thermal & Fan Control** | All `AC16250` USTT modes (`Quiet`, `Balanced`, `Cool`, `Performance`, `Full Speed`, `Custom`, `G-Mode 171`) · piecewise-linear custom fan curves with hysteresis · mandatory `95 °C` emergency failsafe & service-stop restoration · S3/S4 suspend/resume re-apply (`5 s` delay) |
| **Silicon & GPU Tuning** | CPU TCC Offset (`0..=25 °C` below `100 °C` TjMax) · Intel Turbo Boost & MUX Switch WMI toggles · RTX 4050 Core (`-500..=+500 MHz`) and Memory (`-1000..=+1500 MHz`) clock offsets via `nvapi64.dll` · on-demand NVML GPU telemetry (temp, util, clock, watts) |
| **Interface & HUD** | AWCC 6 dark industrial Tauri v2 + React 19 UI with 270° radial temp/turbine gauges & draggable SVG fan curve editor (`0 MB` idle when closed) · pure-Win32 `WS_EX_TRANSPARENT` click-through HUD overlay (`auroracore-overlay.exe`) · zero-UAC tray (`auroracore-tray.exe`) with `F9` (`VK_F17`) & Stealth (`VK_F20`) RawInput hotkeys |
| **Automation & Peripherals** | Automatic per-game AC/DC/G-Mode switching via ToolHelp32 process monitor · Steam/Epic/GOG/Xbox/EA/Ubisoft game scanner · BIOS WMI extras (`TouchpadBacklightStatus`, `SystemSoundBootupAnimationStatus`, `ReadChassisColor`) · external `VID_187C` AlienFX HID color & dim (`AFX_CMD`) |

---

### Measured Footprint (`AC16250` Live)

| Process | Private Bytes | Working Set | Role |
| :--- | :---: | :---: | :--- |
| `auroracore-service.exe` | **2.23 MB** | 12.05 MB | `LocalSystem` WMI/EC service, fan curves, power & game watcher |
| `auroracore-tray.exe` | **1.69 MB** | 9.29 MB | User-session tray menu & `RawInput` `F9` hotkey listener |
| `auroracore-ui.exe` | **0.00 MB** | 0.00 MB | On-demand AWCC 6 control panel (exits completely on close) |
| `auroracore-overlay.exe` | **0.00 MB** | 0.00 MB | On-demand Win32 click-through in-game HUD |
| **Total Resident** | **3.92 MB** | **21.34 MB** | **~99.7% RAM reduction** vs ~1.8 GB AWCC / DellTechHub |

---

## Features

- **Native BIOS Thermal Modes:** Direct `root\WMI` `AWCCWmiMethodFunction` control (`Thermal_Control`) with serialized 5 ms EC pacing on a dedicated COM MTA worker thread.
- **Custom Fan Curves + 95 °C Failsafe:** Independent piecewise-linear curves for CPU (`Fan 50`) and GPU (`Fan 51`) with configurable hysteresis, automatic `UsttFullSpeed` escalation at `95 °C`, and automatic `UsttBalanced` restore if the service stops or polling fails 3 consecutive times.
- **Physical `F9` (G-Mode) & Stealth Hotkeys:** `auroracore-tray.exe` registers `RIDEV_INPUTSINK` RawInput (`VK_F17` / `VK_F20`) with `< 200 ms` `VK_LWIN` chord suppression, held-key auto-repeat suppression, and `250 ms` debounce.
- **Zero-Resident-Bloat GPU OC & Telemetry:** `nvml.dll` and `nvapi64.dll` are never permanently mapped inside `auroracore-service.exe` or `auroracore-tray.exe` — saving ~20 MB of permanent driver heap.
- **Per-Game Profiles & Auto-Scanner:** Detects installed games across Steam (`libraryfolders.vdf` + `appmanifest_*.acf`), Epic (`.item`), GOG, Xbox, EA, and Ubisoft, and switches thermal/G-Mode profiles automatically for AC vs Battery.
- **AWCC 6 Dark HUD Control Panel:** Matte obsidian/crimson interface with 270° radial temperature & turbine speed gauges, inline `ADVANCED VIEW` curve editor, `PERFORMANCE | THERMAL` view switch, and complete WebView2 process exit on close.
- **Click-Through In-Game Overlay:** Pure-Win32 layered topmost window (`auroracore-overlay.exe`) toggled from the tray, UI, or CLI.

---

## Install

**[Download AuroraCore-v0.2.0-windows-x64.zip](https://github.com/daniloofrs/AuroraCore/releases/latest/download/AuroraCore-v0.2.0-windows-x64.zip)** (Windows 11 x64) or pick a release from [Releases](https://github.com/daniloofrs/AuroraCore/releases).

From an **elevated PowerShell** prompt in the extracted folder:

```powershell
# 1. Pause Dell / AWCC background services (reversible; keeps them installed)
.\scripts\toggle-dell-services.ps1 -Mode pause

# 2. Install and start AuroraCoreService (LocalSystem)
.\scripts\install-service.ps1 -Action install

# 3. Launch the tray icon + F9 hotkey listener
Start-Process .\auroracore-tray.exe

# 4. Verify live hardware status
.\auroracore-cli.exe status
```

> [!TIP]
> To restore Dell's original services at any time:
> `.\scripts\install-service.ps1 -Action uninstall` followed by `.\scripts\toggle-dell-services.ps1 -Mode resume`.

---

## CLI Quick Reference

```powershell
auroracore-cli status [--json]
auroracore-cli mode <quiet|balanced|cool|performance|full_speed|custom>
auroracore-cli gmode <on|off|toggle>
auroracore-cli fan <50|51> <auto|offset <0..100>>
auroracore-cli tcc <0..25>
auroracore-cli boost <on|off>
auroracore-cli mux <on|off>
auroracore-cli touchpad <on|off>
auroracore-cli bootsound <on|off>
auroracore-cli gpu-oc <status|set <core_mhz> <mem_mhz>|reset|apply-saved>
auroracore-cli scan-games [--json]
auroracore-cli overlay <toggle|off>
auroracore-cli fx <list|color <RRGGBB>|dim <0..100>>
auroracore-cli profile <list|add <exe> <ac_mode> <dc_mode> [tcc]|remove <exe>>
```

---

## Build and test

### Prerequisites

- Windows 11 x64
- Rust (MSVC toolchain) & Visual Studio C++ Build Tools
- Node.js & `pnpm` (for `apps/ui`)

### Commands

```powershell
# Run all Rust unit tests & clippy
cargo test --workspace
cargo clippy --workspace -- -D warnings

# Build & test the Tauri v2 frontend
pnpm --dir apps/ui install
pnpm --dir apps/ui test
pnpm --dir apps/ui build

# Build optimized release binaries
cargo build --workspace --release
cargo build --release --manifest-path apps/ui/src-tauri/Cargo.toml
Copy-Item .\apps\ui\src-tauri\target\release\auroracore-ui.exe .\target\release\auroracore-ui.exe -Force

# Measure resident RAM gate (< 10 MB)
.\scripts\measure-ram.ps1 -SkipBuild
```

---

## Project layout

| Path | Purpose |
| :--- | :--- |
| `crates/auroracore-hw` | WMI/EC transport, bit-packing protocol, fan curve math, DDV battery, NVML, NvAPI GPU OC, game scanner, AlienFX HID |
| `crates/auroracore-ipc` | Bounded TOML config (`%ProgramData%\AuroraCore\config.toml`), 64 KiB JSON-line framing, SDDL-hardened Named Pipe |
| `crates/auroracore-service` | `LocalSystem` Windows Service (`AuroraCoreService`), power/resume handler, ToolHelp32 game watcher |
| `crates/auroracore-cli` | Zero-bloat CLI client |
| `crates/auroracore-tray` | Win32 tray icon, context menu, and `RawInput` `F9`/Stealth hotkey listener |
| `crates/auroracore-overlay` | Pure-Win32 layered click-through telemetry HUD |
| `apps/ui` | Tauri v2 + React 19 AWCC 6 dark HUD control panel |
| `scripts/` | Service installer, Dell service pause/resume toggle, WMI probe, and RAM gate verifier |
| `docs/` | Clean-room `AC16250` hardware spec, AWCC parity inventory, and implementation plans |

---

## Privacy & Security

AuroraCore collects **zero telemetry**, makes **zero network requests**, and runs 100% locally:

- **Hardened IPC Pipe:** `\\.\pipe\auroracore-ipc` uses `PIPE_REJECT_REMOTE_CLIENTS`, `FILE_FLAG_FIRST_PIPE_INSTANCE`, a `5 s` stalled-client timeout, and a custom SDDL granting read/write access to authenticated local users (`AU`) without requiring UAC elevation for the UI, tray, or CLI.
- **Trusted DLL Loading:** `nvml.dll` and `nvapi64.dll` are loaded strictly from `%SystemRoot%\System32` with `LOAD_LIBRARY_SEARCH_SYSTEM32`.
- **Bounded Configuration:** `config.toml` enforces strict limits on game rules (`128`), executable lengths (`260 B`), fan curves (`16` points), and GPU OC offsets (`-500..=500` MHz core, `-1000..=1500` MHz memory).
