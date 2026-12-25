use auroracore_hw::model::ThermalMode;
use auroracore_ipc::messages::ServiceStatus;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::Threading::{
    CreateProcessW, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW, SetForegroundWindow,
    TrackPopupMenu, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
};

pub const IDM_MODE_QUIET: u32 = 1001;
pub const IDM_MODE_BALANCED: u32 = 1002;
pub const IDM_MODE_PERFORMANCE: u32 = 1003;
pub const IDM_MODE_FULL_SPEED: u32 = 1004;
pub const IDM_TOGGLE_GMODE: u32 = 1005;
pub const IDM_OPEN_UI: u32 = 1006;
pub const IDM_EXIT: u32 = 1007;
pub const IDM_TOGGLE_OVERLAY: u32 = 1008;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    SetThermalMode(ThermalMode),
    ToggleGMode,
    ToggleOverlay,
    OpenUi,
    Exit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItemSpec {
    pub id: u32,
    pub label: &'static str,
    pub checked: bool,
    pub separator_before: bool,
}

pub fn menu_action_from_id(id: u32) -> Option<MenuAction> {
    match id {
        IDM_MODE_QUIET => Some(MenuAction::SetThermalMode(ThermalMode::UsttQuiet)),
        IDM_MODE_BALANCED => Some(MenuAction::SetThermalMode(ThermalMode::UsttBalanced)),
        IDM_MODE_PERFORMANCE => Some(MenuAction::SetThermalMode(ThermalMode::UsttPerformance)),
        IDM_MODE_FULL_SPEED => Some(MenuAction::SetThermalMode(ThermalMode::UsttFullSpeed)),
        IDM_TOGGLE_GMODE => Some(MenuAction::ToggleGMode),
        IDM_TOGGLE_OVERLAY => Some(MenuAction::ToggleOverlay),
        IDM_OPEN_UI => Some(MenuAction::OpenUi),
        IDM_EXIT => Some(MenuAction::Exit),
        _ => None,
    }
}

pub fn build_menu_specs(
    active_mode: Option<ThermalMode>,
    g_mode_active: bool,
) -> Vec<MenuItemSpec> {
    vec![
        MenuItemSpec {
            id: IDM_MODE_QUIET,
            label: "Quiet",
            checked: !g_mode_active
                && matches!(
                    active_mode,
                    Some(ThermalMode::Quiet | ThermalMode::UsttQuiet)
                ),
            separator_before: false,
        },
        MenuItemSpec {
            id: IDM_MODE_BALANCED,
            label: "Balanced",
            checked: !g_mode_active
                && matches!(
                    active_mode,
                    Some(ThermalMode::Balanced | ThermalMode::UsttBalanced | ThermalMode::UsttCool)
                ),
            separator_before: false,
        },
        MenuItemSpec {
            id: IDM_MODE_PERFORMANCE,
            label: "Performance",
            checked: !g_mode_active
                && matches!(
                    active_mode,
                    Some(ThermalMode::Performance | ThermalMode::UsttPerformance)
                ),
            separator_before: false,
        },
        MenuItemSpec {
            id: IDM_MODE_FULL_SPEED,
            label: "Full Speed",
            checked: !g_mode_active
                && matches!(
                    active_mode,
                    Some(ThermalMode::FullSpeed | ThermalMode::UsttFullSpeed)
                ),
            separator_before: false,
        },
        MenuItemSpec {
            id: IDM_TOGGLE_GMODE,
            label: "G-Mode",
            checked: g_mode_active || active_mode == Some(ThermalMode::GMode),
            separator_before: true,
        },
        MenuItemSpec {
            id: IDM_TOGGLE_OVERLAY,
            label: "Alternar Overlay HUD",
            checked: false,
            separator_before: true,
        },
        MenuItemSpec {
            id: IDM_OPEN_UI,
            label: "Abrir AuroraCore",
            checked: false,
            separator_before: false,
        },
        MenuItemSpec {
            id: IDM_EXIT,
            label: "Sair",
            checked: false,
            separator_before: false,
        },
    ]
}

pub fn format_tooltip(status: Option<&ServiceStatus>) -> String {
    let Some(s) = status else {
        return "AuroraCore — Serviço offline".to_string();
    };

    let mode_label = if s.g_mode_active || s.active_mode == ThermalMode::GMode {
        "G-Mode"
    } else {
        match s.active_mode {
            ThermalMode::Quiet | ThermalMode::UsttQuiet => "Quiet",
            ThermalMode::Balanced | ThermalMode::UsttBalanced => "Balanced",
            ThermalMode::Performance | ThermalMode::UsttPerformance => "Performance",
            ThermalMode::FullSpeed | ThermalMode::UsttFullSpeed => "Full Speed",
            ThermalMode::Custom => "Custom",
            ThermalMode::UsttCool => "Cool",
            ThermalMode::UsttBatterySaver => "Battery Saver",
            ThermalMode::GMode => "G-Mode",
        }
    };

    let max_temp = s.snapshot.sensors.iter().map(|r| r.temp_c).max();
    let raw = match max_temp {
        Some(t) => format!("AuroraCore — {mode_label} ({t}°C)"),
        None => format!("AuroraCore — {mode_label}"),
    };

    raw.chars().take(127).collect()
}

pub fn sibling_exe_path(current_exe: &Path, exe_name: &str) -> Option<PathBuf> {
    current_exe.parent().map(|dir| dir.join(exe_name))
}

pub fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub fn spawn_sibling_exe(exe_name: &str) -> std::io::Result<()> {
    let current_exe = std::env::current_exe()?;
    let target_path = sibling_exe_path(&current_exe, exe_name).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "could not determine parent directory of current executable",
        )
    })?;

    let wide_app = to_wide_null(&target_path.to_string_lossy());
    let si = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();

    // SAFETY: `wide_app` is null-terminated; `si` and `pi` are valid stack structs.
    unsafe {
        CreateProcessW(
            PCWSTR::from_raw(wide_app.as_ptr()),
            PWSTR::null(),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            None,
            &si,
            &mut pi,
        )
        .map_err(|e| std::io::Error::other(format!("CreateProcessW failed: {e}")))?;

        if !pi.hThread.is_invalid() {
            let _ = CloseHandle(pi.hThread);
        }
        if !pi.hProcess.is_invalid() {
            let _ = CloseHandle(pi.hProcess);
        }
    }

    Ok(())
}

/// Displays the Win32 tray context menu at the cursor position and returns the selected action.
///
/// # Safety
/// `hwnd` must be a valid window handle owned by the current thread.
pub unsafe fn show_tray_menu(
    hwnd: HWND,
    active_mode: Option<ThermalMode>,
    g_mode_active: bool,
) -> Option<MenuAction> {
    let Ok(hmenu) = CreatePopupMenu() else {
        return None;
    };

    for spec in build_menu_specs(active_mode, g_mode_active) {
        if spec.separator_before {
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
        }
        let wide_label = to_wide_null(spec.label);
        let flags = MF_STRING | if spec.checked { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(
            hmenu,
            flags,
            spec.id as usize,
            PCWSTR::from_raw(wide_label.as_ptr()),
        );
    }

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);

    let cmd = TrackPopupMenu(
        hmenu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(hmenu);

    if cmd.0 > 0 {
        menu_action_from_id(cmd.0 as u32)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auroracore_hw::model::{CoolingType, HardwareSnapshot, SensorReading};
    use auroracore_ipc::config::AuroraConfig;

    #[test]
    fn test_menu_specs_and_action_mapping() {
        let specs = build_menu_specs(Some(ThermalMode::Performance), false);
        assert!(specs.iter().any(|s| s.label == "Performance" && s.checked));
        assert!(specs.iter().any(|s| s.label == "G-Mode" && !s.checked));
        assert!(specs.iter().any(|s| s.label == "Abrir AuroraCore"));
        assert!(specs.iter().any(|s| s.label == "Sair"));

        for spec in specs {
            assert!(menu_action_from_id(spec.id).is_some());
        }
        assert_eq!(
            menu_action_from_id(IDM_MODE_QUIET),
            Some(MenuAction::SetThermalMode(ThermalMode::UsttQuiet))
        );
        assert_eq!(
            menu_action_from_id(IDM_MODE_BALANCED),
            Some(MenuAction::SetThermalMode(ThermalMode::UsttBalanced))
        );
        assert_eq!(
            menu_action_from_id(IDM_MODE_PERFORMANCE),
            Some(MenuAction::SetThermalMode(ThermalMode::UsttPerformance))
        );
        assert_eq!(
            menu_action_from_id(IDM_MODE_FULL_SPEED),
            Some(MenuAction::SetThermalMode(ThermalMode::UsttFullSpeed))
        );
        assert_eq!(menu_action_from_id(99999), None);
    }

    #[test]
    fn test_menu_specs_checks_ustt_modes() {
        let specs = build_menu_specs(Some(ThermalMode::UsttBalanced), false);
        assert!(specs.iter().any(|s| s.label == "Balanced" && s.checked));
        assert!(!specs.iter().any(|s| s.label == "Performance" && s.checked));

        let cool_specs = build_menu_specs(Some(ThermalMode::UsttCool), false);
        assert!(cool_specs.iter().any(|s| s.label == "Balanced" && s.checked));

        let perf_specs = build_menu_specs(Some(ThermalMode::UsttPerformance), false);
        assert!(perf_specs
            .iter()
            .any(|s| s.label == "Performance" && s.checked));
    }

    #[test]
    fn test_format_tooltip_fits_notifyicon_limit() {
        assert_eq!(format_tooltip(None), "AuroraCore — Serviço offline");

        let status = ServiceStatus {
            service_version: "0.1.0".to_string(),
            on_ac_power: true,
            active_mode: ThermalMode::GMode,
            g_mode_active: true,
            active_game: Some("cyberpunk2077.exe".to_string()),
            snapshot: HardwareSnapshot {
                cooling_type: CoolingType::Air,
                active_mode: Some(ThermalMode::GMode),
                default_mode: Some(ThermalMode::UsttBalanced),
                fans: vec![],
                sensors: vec![SensorReading { id: 1, temp_c: 78 }],
                tcc: None,
                power: None,
                battery: None,
                gpu: None,
                mux_enabled: None,
                intel_boost_enabled: None,
                bios_extras: None,
            },
            config: AuroraConfig::default(),
        };
        let tip = format_tooltip(Some(&status));
        assert!(tip.chars().count() <= 127);
        assert!(tip.contains("G-Mode"));
    }

    #[test]
    fn test_sibling_exe_path_resolves_ui_and_overlay() {
        let tray = Path::new(r"C:\Program Files\AuroraCore\auroracore-tray.exe");
        assert_eq!(
            sibling_exe_path(tray, "auroracore-ui.exe").unwrap(),
            PathBuf::from(r"C:\Program Files\AuroraCore\auroracore-ui.exe")
        );
        assert_eq!(
            sibling_exe_path(tray, "auroracore-overlay.exe").unwrap(),
            PathBuf::from(r"C:\Program Files\AuroraCore\auroracore-overlay.exe")
        );
    }
}
