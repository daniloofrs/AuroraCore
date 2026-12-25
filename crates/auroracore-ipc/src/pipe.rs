use crate::messages::{
    read_bounded_frame, write_frame, IpcRequest, IpcResponse, MAX_IPC_FRAME_BYTES,
};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FlushFileBuffers, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_FIRST_PIPE_INSTANCE,
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PeekNamedPipe, WaitNamedPipeW,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT,
};

const CLIENT_READ_TIMEOUT: Duration = Duration::from_secs(5);
const PIPE_POLL_INTERVAL: Duration = Duration::from_millis(5);

/// Production Named Pipe path served by the AuroraCore Windows Service.
pub const PIPE_NAME: &str = r"\\.\pipe\auroracore-ipc";

/// SDDL granting full access to SYSTEM & Builtin Admins, and read/write to Authenticated Users (zero-UAC UI).
pub const PIPE_SDDL: &str = "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)";

/// Single owning RAII wrapper around a Win32 pipe `HANDLE` via `std::fs::File`.
///
/// Ownership is transferred once at construction via `File::from_raw_handle`;
/// `CloseHandle` is never invoked separately.
struct OwnedPipeHandle(File);

impl OwnedPipeHandle {
    fn from_win32(handle: HANDLE) -> io::Result<Self> {
        if handle.is_invalid() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `handle` is a newly created, valid, non-null Win32 handle not owned elsewhere.
        Ok(Self(unsafe { File::from_raw_handle(handle.0) }))
    }

    fn raw(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }
}

struct OwnedSecurityDescriptor(PSECURITY_DESCRIPTOR);

impl Drop for OwnedSecurityDescriptor {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            // SAFETY: Allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`.
            unsafe {
                let _ = LocalFree(HLOCAL(self.0 .0));
            }
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn create_pipe_instance(pipe_name: &str, first_instance: bool) -> io::Result<OwnedPipeHandle> {
    let wide_name = to_wide_null(pipe_name);
    let wide_sddl = to_wide_null(PIPE_SDDL);

    let mut raw_sd = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR::from_raw(wide_sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut raw_sd,
            None,
        )
    }
    .map_err(|e| io::Error::other(format!("SDDL conversion failed: {e}")))?;

    let sd_guard = OwnedSecurityDescriptor(raw_sd);
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd_guard.0 .0,
        bInheritHandle: false.into(),
    };

    let open_mode = if first_instance {
        PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE
    } else {
        PIPE_ACCESS_DUPLEX
    };

    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR::from_raw(wide_name.as_ptr()),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            MAX_IPC_FRAME_BYTES as u32,
            MAX_IPC_FRAME_BYTES as u32,
            5_000,
            Some(&sa),
        )
    };

    OwnedPipeHandle::from_win32(handle)
}

fn read_bounded_frame_with_timeout(
    pipe: &mut OwnedPipeHandle,
    max_bytes: usize,
    timeout: Duration,
) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut buf = Vec::new();
    let mut scratch = [0u8; 4096];

    loop {
        let mut available = 0u32;
        let peek = unsafe { PeekNamedPipe(pipe.raw(), None, 0, None, Some(&mut available), None) };
        if let Err(err) = peek {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("pipe disconnected: {err}"),
            ));
        }

        if available == 0 {
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "IPC client frame read timed out",
                ));
            }
            std::thread::sleep(PIPE_POLL_INTERVAL);
            continue;
        }

        let remaining = max_bytes.saturating_add(1).saturating_sub(buf.len());
        let to_read = (available as usize).min(remaining).min(scratch.len());
        if to_read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("IPC frame exceeds maximum size of {max_bytes} bytes"),
            ));
        }

        let n = pipe.0.read(&mut scratch[..to_read])?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "empty IPC frame",
            ));
        }
        buf.extend_from_slice(&scratch[..n]);

        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            if pos >= max_bytes {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("IPC frame exceeds maximum size of {max_bytes} bytes"),
                ));
            }
            buf.truncate(pos);
            if buf.ends_with(b"\r") {
                buf.pop();
            }
            return Ok(buf);
        }

        if buf.len() > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("IPC frame exceeds maximum size of {max_bytes} bytes"),
            ));
        }
    }
}

/// Bounded, SDDL-secured Named Pipe server for `auroracore-ipc`.
pub struct PipeServer {
    pipe_name: String,
    pending: Option<OwnedPipeHandle>,
}

impl PipeServer {
    /// Binds an initial Named Pipe instance at `pipe_name` with [`PIPE_SDDL`].
    pub fn bind(pipe_name: &str) -> io::Result<Self> {
        let initial = create_pipe_instance(pipe_name, true)?;
        Ok(Self {
            pipe_name: pipe_name.to_string(),
            pending: Some(initial),
        })
    }

    /// Waits for a single client connection, processes one request, writes the response, and disconnects cleanly.
    pub fn serve_one<F>(mut self, handler: F) -> io::Result<()>
    where
        F: FnMut(IpcRequest) -> IpcResponse,
    {
        self.serve_instance(handler, false, CLIENT_READ_TIMEOUT)
    }

    /// Accepts one client connection, processes one request, writes the response, and disconnects cleanly.
    ///
    /// Pre-creates the next listening pipe instance before disconnecting the current client so sequential
    /// clients never observe a gap where the pipe name does not exist.
    pub fn accept_and_serve<F>(&mut self, handler: F) -> io::Result<()>
    where
        F: FnMut(IpcRequest) -> IpcResponse,
    {
        self.serve_instance(handler, true, CLIENT_READ_TIMEOUT)
    }

    fn serve_instance<F>(
        &mut self,
        mut handler: F,
        keep_listening: bool,
        read_timeout: Duration,
    ) -> io::Result<()>
    where
        F: FnMut(IpcRequest) -> IpcResponse,
    {
        let mut pipe = match self.pending.take() {
            Some(handle) => handle,
            None => create_pipe_instance(&self.pipe_name, false)?,
        };

        let connect_res = unsafe { ConnectNamedPipe(pipe.raw(), None) };
        if let Err(err) = connect_res {
            if err.code() != ERROR_PIPE_CONNECTED.to_hresult() {
                return Err(io::Error::other(format!("ConnectNamedPipe failed: {err}")));
            }
        }

        if keep_listening && self.pending.is_none() {
            self.pending = Some(create_pipe_instance(&self.pipe_name, false)?);
        }

        let response = match read_bounded_frame_with_timeout(&mut pipe, MAX_IPC_FRAME_BYTES, read_timeout) {
            Ok(frame) => match serde_json::from_slice::<IpcRequest>(&frame) {
                Ok(req) => handler(req),
                Err(err) => IpcResponse::Error(format!("invalid IPC request JSON: {err}")),
            },
            Err(err) if matches!(err.kind(), io::ErrorKind::TimedOut | io::ErrorKind::UnexpectedEof) => {
                // Never flush on a stalled or disconnected client: `FlushFileBuffers` blocks
                // until the client drains or closes its handle, which would wedge the accept loop.
                let _ = unsafe { DisconnectNamedPipe(pipe.raw()) };
                drop(pipe);
                return Ok(());
            }
            Err(err) => IpcResponse::Error(format!("IPC frame read error: {err}")),
        };

        let payload = serde_json::to_vec(&response)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let write_result = write_frame(&mut pipe.0, &payload);

        // Flush and disconnect before dropping `OwnedPipeHandle` (which closes the Win32 handle).
        let _ = unsafe { FlushFileBuffers(pipe.raw()) };
        let _ = unsafe { DisconnectNamedPipe(pipe.raw()) };
        drop(pipe);

        write_result
    }
}

/// Sends a single [`IpcRequest`] to `pipe_name` and waits for the bounded [`IpcResponse`].
pub fn send_request_to_pipe(pipe_name: &str, req: &IpcRequest) -> io::Result<IpcResponse> {
    let payload = serde_json::to_vec(req)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    if payload.len() + 1 > MAX_IPC_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "IPC request exceeds maximum frame size",
        ));
    }

    let wide_name = to_wide_null(pipe_name);
    let mut pipe = open_client_pipe(&wide_name)?;

    write_frame(&mut pipe.0, &payload)?;
    let frame = read_bounded_frame(&mut pipe.0, MAX_IPC_FRAME_BYTES)?;
    serde_json::from_slice::<IpcResponse>(&frame)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn open_client_pipe(wide_name: &[u16]) -> io::Result<OwnedPipeHandle> {
    let desired_access = (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0;
    let open = || unsafe {
        CreateFileW(
            PCWSTR::from_raw(wide_name.as_ptr()),
            desired_access,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };

    match open() {
        Ok(handle) => OwnedPipeHandle::from_win32(handle),
        Err(err) if err.code() == ERROR_PIPE_BUSY.to_hresult() => {
            let waited = unsafe { WaitNamedPipeW(PCWSTR::from_raw(wide_name.as_ptr()), 2_000) };
            if !waited.as_bool() {
                return Err(io::Error::last_os_error());
            }
            let handle = open().map_err(|e| io::Error::other(format!("CreateFileW failed: {e}")))?;
            OwnedPipeHandle::from_win32(handle)
        }
        Err(err) => Err(io::Error::other(format!("CreateFileW failed: {err}"))),
    }
}

/// Sends a single [`IpcRequest`] to the default [`PIPE_NAME`] and returns the [`IpcResponse`].
pub fn send_request(req: &IpcRequest) -> io::Result<IpcResponse> {
    send_request_to_pipe(PIPE_NAME, req)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::{IpcRequest, IpcResponse};

    #[test]
    fn test_named_pipe_roundtrip_and_clean_disconnect() {
        let pipe_name = format!(r"\\.\pipe\auroracore-ipc-test-{}", std::process::id());
        let server = PipeServer::bind(&pipe_name).unwrap();
        let handle = std::thread::spawn(move || {
            server
                .serve_one(|req| match req {
                    IpcRequest::Ping => IpcResponse::Pong,
                    _ => IpcResponse::Error("unexpected".into()),
                })
                .unwrap();
        });
        std::thread::sleep(std::time::Duration::from_millis(40));
        let resp = send_request_to_pipe(&pipe_name, &IpcRequest::Ping).unwrap();
        assert!(matches!(resp, IpcResponse::Pong));
        handle.join().unwrap();
    }

    #[test]
    fn test_named_pipe_multiple_sequential_clients() {
        let pipe_name = format!(r"\\.\pipe\auroracore-ipc-multi-test-{}", std::process::id());
        let mut server = PipeServer::bind(&pipe_name).unwrap();
        let handle = std::thread::spawn(move || {
            for _ in 0..2 {
                server
                    .accept_and_serve(|req| match req {
                        IpcRequest::Ping => IpcResponse::Pong,
                        IpcRequest::ToggleGMode => IpcResponse::Ok,
                        _ => IpcResponse::Error("unexpected".into()),
                    })
                    .unwrap();
            }
        });
        std::thread::sleep(std::time::Duration::from_millis(40));
        assert!(matches!(
            send_request_to_pipe(&pipe_name, &IpcRequest::Ping).unwrap(),
            IpcResponse::Pong
        ));
        assert!(matches!(
            send_request_to_pipe(&pipe_name, &IpcRequest::ToggleGMode).unwrap(),
            IpcResponse::Ok
        ));
        handle.join().unwrap();
    }

    #[test]
    fn test_named_pipe_rejects_duplicate_first_bind() {
        let pipe_name = format!(r"\\.\pipe\auroracore-ipc-first-test-{}", std::process::id());
        let _server = PipeServer::bind(&pipe_name).unwrap();
        assert!(PipeServer::bind(&pipe_name).is_err());
    }

    #[test]
    fn test_named_pipe_stalled_client_times_out_and_next_client_succeeds() {
        use std::io::Write;
        let pipe_name = format!(r"\\.\pipe\auroracore-ipc-stall-test-{}", std::process::id());
        let mut server = PipeServer::bind(&pipe_name).unwrap();
        let handle = std::thread::spawn(move || {
            let _ = server.serve_instance(
                |_| IpcResponse::Error("should time out".into()),
                true,
                Duration::from_millis(120),
            );
            server
                .serve_instance(
                    |req| match req {
                        IpcRequest::Ping => IpcResponse::Pong,
                        _ => IpcResponse::Error("unexpected".into()),
                    },
                    false,
                    Duration::from_millis(500),
                )
                .unwrap();
        });

        std::thread::sleep(Duration::from_millis(40));
        let wide_name = to_wide_null(&pipe_name);
        let mut stalled = open_client_pipe(&wide_name).unwrap();
        stalled.0.write_all(b"{\"cmd\":\"ping\"").unwrap();
        stalled.0.flush().unwrap();
        std::thread::sleep(Duration::from_millis(220));

        // Keep `stalled` open while the second client connects to prove the accept loop recovered.
        let resp = send_request_to_pipe(&pipe_name, &IpcRequest::Ping).unwrap();
        assert!(matches!(resp, IpcResponse::Pong));
        drop(stalled);
        handle.join().unwrap();
    }
}
