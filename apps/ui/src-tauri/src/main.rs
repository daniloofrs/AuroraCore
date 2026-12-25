#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use tauri::Manager;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

const SINGLE_INSTANCE_MUTEX: &str = r"Local\AuroraCoreUI_SingleInstance";

struct SingleInstanceGuard(HANDLE);

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Handle was created by `CreateMutexW` and is owned exclusively by this guard.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    let wide: Vec<u16> = OsStr::new(SINGLE_INSTANCE_MUTEX)
        .encode_wide()
        .chain(Some(0))
        .collect();
    // SAFETY: Null-terminated UTF-16 mutex name, no security attributes needed for local process lock.
    let handle = unsafe { CreateMutexW(None, false, PCWSTR::from_raw(wide.as_ptr())) }.ok()?;
    // SAFETY: `GetLastError` immediately follows `CreateMutexW`.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            let _ = CloseHandle(handle);
        }
        return None;
    }
    Some(SingleInstanceGuard(handle))
}

fn main() {
    let _instance_guard = match acquire_single_instance() {
        Some(guard) => guard,
        None => return,
    };

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::get_status,
            commands::set_thermal_mode,
            commands::set_default_mode,
            commands::toggle_gmode,
            commands::set_fan_config,
            commands::set_tcc_offset,
            commands::set_intel_boost,
            commands::set_mux_switch,
            commands::upsert_game_rule,
            commands::remove_game_rule,
            commands::get_gpu_oc,
            commands::set_gpu_oc,
            commands::set_touchpad_backlight,
            commands::set_boot_sound,
            commands::scan_installed_games,
            commands::toggle_overlay,
            commands::list_alienfx_devices,
            commands::set_alienfx_color,
            commands::set_alienfx_dim,
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                window.app_handle().exit(0);
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running AuroraCore UI");
}
