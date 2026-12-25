#![windows_subsystem = "windows"]

mod hud;

use auroracore_ipc::messages::{IpcRequest, IpcResponse};
use auroracore_ipc::pipe::send_request;
use hud::{
    compute_window_pos, format_overlay_lines, parse_corner_arg, OverlayLines, OVERLAY_HEIGHT,
    OVERLAY_WIDTH,
};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, COLORREF, ERROR_ALREADY_EXISTS, HANDLE, HINSTANCE, HWND, LPARAM,
    LRESULT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
    InvalidateRect, SelectObject, SetBkMode, SetTextColor, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE,
    PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetMessageW,
    GetSystemMetrics, PostMessageW, PostQuitMessage, RegisterClassW, SetLayeredWindowAttributes,
    ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, LWA_ALPHA, MSG, SM_CXSCREEN,
    SM_CYSCREEN, SW_SHOWNOACTIVATE, WM_CLOSE, WM_DESTROY, WM_PAINT, WM_USER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};

const OVERLAY_MUTEX: &str = r"Local\AuroraCoreOverlay_SingleInstance";
const OVERLAY_CLASS: &str = "AuroraCoreOverlayWindow";
const WM_HUD_UPDATED: u32 = WM_USER + 1;

static LINES: OnceLock<Arc<Mutex<OverlayLines>>> = OnceLock::new();
static RUNNING: AtomicBool = AtomicBool::new(true);

fn shared_lines() -> &'static Arc<Mutex<OverlayLines>> {
    LINES.get_or_init(|| Arc::new(Mutex::new(format_overlay_lines(None, None))))
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

struct MutexGuardHandle(HANDLE);

impl Drop for MutexGuardHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn close_existing_overlay() {
    let class_w = to_wide_null(OVERLAY_CLASS);
    unsafe {
        if let Ok(hwnd) = FindWindowW(PCWSTR::from_raw(class_w.as_ptr()), PCWSTR::null()) {
            if !hwnd.0.is_null() {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

unsafe fn draw_hud(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    if hdc.0.is_null() {
        return;
    }

    let rect = RECT {
        left: 0,
        top: 0,
        right: OVERLAY_WIDTH,
        bottom: OVERLAY_HEIGHT,
    };
    let bg_brush = CreateSolidBrush(COLORREF(0x001A_1412));
    let _ = FillRect(hdc, &rect, bg_brush);
    let _ = DeleteObject(bg_brush);

    let _ = SetBkMode(hdc, TRANSPARENT);
    let font_face = to_wide_null("Segoe UI");
    let hfont = CreateFontW(
        15,
        0,
        0,
        0,
        600,
        0,
        0,
        0,
        0,
        0,
        0,
        5,
        0,
        PCWSTR::from_raw(font_face.as_ptr()),
    );
    let old_font = SelectObject(hdc, hfont);

    let lines = shared_lines()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| format_overlay_lines(None, None));

    let mut r_hdr = RECT {
        left: 12,
        top: 10,
        right: OVERLAY_WIDTH - 12,
        bottom: 30,
    };
    let _ = SetTextColor(hdc, COLORREF(0x00F8_BD38));
    let mut hdr_w: Vec<u16> = lines.header.encode_utf16().collect();
    let _ = DrawTextW(
        hdc,
        &mut hdr_w,
        &mut r_hdr,
        DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
    );

    let _ = SetTextColor(hdc, COLORREF(0x00F8_F0EB));
    let mut r_cpu = RECT {
        left: 12,
        top: 33,
        right: OVERLAY_WIDTH - 12,
        bottom: 53,
    };
    let mut cpu_w: Vec<u16> = lines.cpu_line.encode_utf16().collect();
    let _ = DrawTextW(
        hdc,
        &mut cpu_w,
        &mut r_cpu,
        DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
    );

    let mut r_gpu = RECT {
        left: 12,
        top: 54,
        right: OVERLAY_WIDTH - 12,
        bottom: 74,
    };
    let mut gpu_w: Vec<u16> = lines.gpu_line.encode_utf16().collect();
    let _ = DrawTextW(
        hdc,
        &mut gpu_w,
        &mut r_gpu,
        DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
    );

    let _ = SelectObject(hdc, old_font);
    let _ = DeleteObject(hfont);
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HUD_UPDATED => {
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_PAINT => {
            draw_hud(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            RUNNING.store(false, Ordering::Release);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            RUNNING.store(false, Ordering::Release);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (corner, close_only) = parse_corner_arg(&args);

    let mutex_w = to_wide_null(OVERLAY_MUTEX);
    let handle = match unsafe { CreateMutexW(None, false, PCWSTR::from_raw(mutex_w.as_ptr())) } {
        Ok(h) => h,
        Err(_) => return,
    };
    let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let _guard = MutexGuardHandle(handle);

    if already_running {
        close_existing_overlay();
        return;
    }
    if close_only {
        return;
    }

    let class_w = to_wide_null(OVERLAY_CLASS);
    let title_w = to_wide_null("AuroraCore HUD");

    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            lpszClassName: PCWSTR::from_raw(class_w.as_ptr()),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return;
        }

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let (x, y) = compute_window_pos(screen_w, screen_h, corner);

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST
                | WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE,
            PCWSTR::from_raw(class_w.as_ptr()),
            PCWSTR::from_raw(title_w.as_ptr()),
            WS_POPUP,
            x,
            y,
            OVERLAY_WIDTH,
            OVERLAY_HEIGHT,
            None,
            None,
            hinstance,
            None,
        ) else {
            return;
        };

        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 215, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        let hwnd_raw = hwnd.0 as isize;
        std::thread::spawn(move || {
            let nvml = auroracore_hw::nvml::NvmlProbe::load();
            while RUNNING.load(Ordering::Acquire) {
                let status = match send_request(&IpcRequest::GetStatus) {
                    Ok(IpcResponse::Status(s)) => Some(s),
                    _ => None,
                };
                let gpu = nvml.as_ref().and_then(|n| n.read_gpu_report());
                let next_lines = format_overlay_lines(status.as_ref(), gpu.as_ref());
                if let Ok(mut guard) = shared_lines().lock() {
                    *guard = next_lines;
                }
                let _ = PostMessageW(
                    HWND(hwnd_raw as *mut core::ffi::c_void),
                    WM_HUD_UPDATED,
                    WPARAM(0),
                    LPARAM(0),
                );
                std::thread::sleep(Duration::from_millis(1000));
            }
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
