use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

struct SnapshotGuard(HANDLE);

impl Drop for SnapshotGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Owned snapshot handle from `CreateToolhelp32Snapshot`.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Enumerates currently running process executable names (lowercase, e.g. `"cyberpunk2077.exe"`)
/// using the lightweight Win32 ToolHelp32 snapshot API.
pub fn scan_running_exes() -> Vec<String> {
    let Ok(handle) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let guard = SnapshotGuard(handle);

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    let mut exes = Vec::new();
    if unsafe { Process32FirstW(guard.0, &mut entry) }.is_err() {
        return exes;
    }

    loop {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        if len > 0 {
            exes.push(String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase());
        }

        if unsafe { Process32NextW(guard.0, &mut entry) }.is_err() {
            break;
        }
    }

    exes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_scan_running_exes_includes_current_process() {
        let current_exe = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()))
            .expect("current_exe filename");

        let running = scan_running_exes();
        assert!(!running.is_empty());
        assert!(
            running.iter().any(|exe| exe == &current_exe),
            "expected {current_exe} in running process list"
        );
    }
}
