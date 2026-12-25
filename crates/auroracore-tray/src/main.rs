#![windows_subsystem = "windows"]

mod hotkey;
mod menu;

use auroracore_hw::model::ThermalMode;
use auroracore_ipc::messages::{IpcRequest, IpcResponse, ServiceStatus};
use auroracore_ipc::pipe::send_request;
use hotkey::{HotkeyAction, HotkeyFilter, RawKeyEvent};
use menu::{format_tooltip, show_tray_menu, spawn_sibling_exe, to_wide_null, MenuAction};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RAWKEYBOARD, RIDEV_INPUTSINK, RID_INPUT, RIM_TYPEKEYBOARD,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, LoadIconW,
    PostMessageW, PostQuitMessage, RegisterClassW, TranslateMessage, CS_HREDRAW, CS_VREDRAW,
    HWND_MESSAGE, IDI_APPLICATION, MSG, WINDOW_EX_STYLE, WINDOW_STYLE, WM_DESTROY, WM_INPUT,
    WM_LBUTTONDBLCLK, WM_RBUTTONUP, WM_USER, WNDCLASSW,
};

const WM_TRAYICON: u32 = WM_USER + 1;
const WM_STATUS_UPDATED: u32 = WM_USER + 2;
const TRAY_ICON_ID: u32 = 1;

struct TrayState {
    filter: HotkeyFilter,
    last_status: Option<ServiceStatus>,
    last_status_seq: u64,
    hwnd_raw: isize,
}

static STATE: OnceLock<Arc<Mutex<TrayState>>> = OnceLock::new();
static RUNNING: AtomicBool = AtomicBool::new(true);
static STATUS_SEQ: AtomicU64 = AtomicU64::new(0);

fn state() -> &'static Arc<Mutex<TrayState>> {
    STATE.get_or_init(|| {
        Arc::new(Mutex::new(TrayState {
            filter: HotkeyFilter::new(),
            last_status: None,
            last_status_seq: 0,
            hwnd_raw: 0,
        }))
    })
}

fn copy_tooltip_to_nid(nid: &mut NOTIFYICONDATAW, text: &str) {
    nid.szTip.fill(0);
    for (dst, src) in nid.szTip.iter_mut().take(127).zip(text.encode_utf16()) {
        *dst = src;
    }
}

unsafe fn create_notify_icon_data(hwnd: HWND, tip: &str) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAYICON,
        hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
        ..Default::default()
    };
    copy_tooltip_to_nid(&mut nid, tip);
    nid
}

fn refresh_status_async() {
    let seq = STATUS_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    std::thread::spawn(move || {
        let fetched = match send_request(&IpcRequest::GetStatus) {
            Ok(IpcResponse::Status(s)) => Some(s),
            _ => None,
        };
        let hwnd_raw = {
            let mut guard = state().lock().expect("tray state lock poisoned");
            if seq < guard.last_status_seq {
                return;
            }
            guard.last_status_seq = seq;
            guard.last_status = fetched;
            guard.hwnd_raw
        };
        if hwnd_raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_raw as *mut core::ffi::c_void),
                    WM_STATUS_UPDATED,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    });
}

fn dispatch_ipc_request_async(req: IpcRequest) {
    std::thread::spawn(move || {
        let _ = send_request(&req);
        refresh_status_async();
    });
}

fn dispatch_hotkey_async(action: HotkeyAction) {
    std::thread::spawn(move || {
        match action {
            HotkeyAction::ToggleGMode => {
                let _ = send_request(&IpcRequest::ToggleGMode);
            }
            HotkeyAction::ToggleStealthQuiet => {
                let target_mode = match send_request(&IpcRequest::GetStatus) {
                    Ok(IpcResponse::Status(s))
                        if matches!(s.active_mode, ThermalMode::Quiet | ThermalMode::UsttQuiet) =>
                    {
                        ThermalMode::UsttBalanced
                    }
                    _ => ThermalMode::UsttQuiet,
                };
                let _ = send_request(&IpcRequest::SetThermalMode(target_mode));
            }
        }
        refresh_status_async();
    });
}

unsafe fn handle_raw_input(lparam: LPARAM) {
    let mut size: u32 = 0;
    let header_size = std::mem::size_of::<RAWINPUTHEADER>() as u32;
    let hraw = HRAWINPUT(lparam.0 as *mut core::ffi::c_void);

    if GetRawInputData(hraw, RID_INPUT, None, &mut size, header_size) != 0 || size == 0 {
        return;
    }

    let mut buffer = vec![
        0u64;
        (size as usize)
            .max(std::mem::size_of::<RAWINPUT>())
            .div_ceil(std::mem::size_of::<u64>())
    ];
    let written = GetRawInputData(
        hraw,
        RID_INPUT,
        Some(buffer.as_mut_ptr().cast()),
        &mut size,
        header_size,
    );
    if written == u32::MAX || (written as usize) < std::mem::size_of::<RAWINPUTHEADER>() {
        return;
    }

    // SAFETY: `buffer` is `u64`-aligned and at least `size_of::<RAWINPUT>()` bytes long.
    let raw = &*(buffer.as_ptr().cast::<RAWINPUT>());
    if raw.header.dwType != RIM_TYPEKEYBOARD.0 {
        return;
    }
    if (written as usize) < std::mem::size_of::<RAWINPUTHEADER>() + std::mem::size_of::<RAWKEYBOARD>() {
        return;
    }

    let kb = raw.data.keyboard;
    let ev = RawKeyEvent {
        vkey: kb.VKey,
        make_code: kb.MakeCode,
        flags: kb.Flags,
        now_ms: GetTickCount64(),
    };

    let action = {
        let mut guard = state().lock().expect("tray state lock poisoned");
        guard.filter.process(ev)
    };

    if let Some(action) = action {
        dispatch_hotkey_async(action);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_INPUT => {
            handle_raw_input(lparam);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_STATUS_UPDATED => {
            let tip = {
                let guard = state().lock().expect("tray state lock poisoned");
                format_tooltip(guard.last_status.as_ref())
            };
            let nid = create_notify_icon_data(hwnd, &tip);
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            LRESULT(0)
        }
        WM_TRAYICON => {
            match lparam.0 as u32 {
                WM_LBUTTONDBLCLK => {
                    let _ = spawn_sibling_exe("auroracore-ui.exe");
                }
                WM_RBUTTONUP => {
                    let (active_mode, g_mode_active) = {
                        let guard = state().lock().expect("tray state lock poisoned");
                        match &guard.last_status {
                            Some(s) => (Some(s.active_mode), s.g_mode_active),
                            None => (None, false),
                        }
                    };
                    if let Some(action) = show_tray_menu(hwnd, active_mode, g_mode_active) {
                        match action {
                            MenuAction::SetThermalMode(mode) => {
                                dispatch_ipc_request_async(IpcRequest::SetThermalMode(mode));
                            }
                            MenuAction::ToggleGMode => {
                                dispatch_ipc_request_async(IpcRequest::ToggleGMode);
                            }
                            MenuAction::ToggleOverlay => {
                                let _ = spawn_sibling_exe("auroracore-overlay.exe");
                            }
                            MenuAction::OpenUi => {
                                let _ = spawn_sibling_exe("auroracore-ui.exe");
                            }
                            MenuAction::Exit => {
                                let _ = DestroyWindow(hwnd);
                            }
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            RUNNING.store(false, Ordering::SeqCst);
            if let Ok(mut guard) = state().lock() {
                guard.hwnd_raw = 0;
            }
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: TRAY_ICON_ID,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class_name = to_wide_null("AuroraCoreTrayWindow");

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            lpszClassName: PCWSTR::from_raw(class_name.as_ptr()),
            ..Default::default()
        };

        if RegisterClassW(&wc) == 0 {
            return;
        }

        let title = to_wide_null("AuroraCore Tray");
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR::from_raw(class_name.as_ptr()),
            PCWSTR::from_raw(title.as_ptr()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            hinstance,
            None,
        ) else {
            return;
        };

        {
            let mut guard = state().lock().expect("tray state lock poisoned");
            guard.hwnd_raw = hwnd.0 as isize;
        }

        let rid = RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: 0x06,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        };
        let _ = RegisterRawInputDevices(&[rid], std::mem::size_of::<RAWINPUTDEVICE>() as u32);

        let nid = create_notify_icon_data(hwnd, &format_tooltip(None));
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        // Initial status fetch + lightweight 10s tooltip refresh thread.
        refresh_status_async();
        std::thread::spawn(|| {
            while RUNNING.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_secs(10));
                if RUNNING.load(Ordering::SeqCst) {
                    refresh_status_async();
                }
            }
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
