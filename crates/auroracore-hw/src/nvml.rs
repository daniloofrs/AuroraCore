use crate::model::GpuReport;
use libloading::os::windows::{Library as WinLibrary, LOAD_LIBRARY_SEARCH_SYSTEM32};
use libloading::Library;
use std::ffi::{c_void, CStr};
use std::path::PathBuf;

const NVML_SUCCESS: i32 = 0;
const NVML_TEMPERATURE_GPU: u32 = 0;
const NVML_CLOCK_GRAPHICS: u32 = 0;

#[repr(C)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

type NvmlInitFn = unsafe extern "C" fn() -> i32;
type NvmlShutdownFn = unsafe extern "C" fn() -> i32;
type NvmlGetHandleFn = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type NvmlGetNameFn = unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> i32;
type NvmlGetTempFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type NvmlGetUtilFn = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;
type NvmlGetClockFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type NvmlGetPowerFn = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;

/// Optional runtime probe for NVIDIA NVML (`nvml.dll`).
pub struct NvmlProbe {
    lib: Library,
}

impl NvmlProbe {
    /// Attempts to load `%SystemRoot%\System32\nvml.dll` and initialize NVML. Returns `None` if unavailable.
    pub fn load() -> Option<Self> {
        let system_root = std::env::var_os("SystemRoot")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)?;
        let nvml_path = system_root.join("System32").join("nvml.dll");
        if !nvml_path.is_file() {
            return None;
        }
        unsafe {
            let win_lib =
                WinLibrary::load_with_flags(&nvml_path, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let lib: Library = win_lib.into();
            let init: libloading::Symbol<NvmlInitFn> = lib.get(b"nvmlInit_v2\0").ok()?;
            if init() != NVML_SUCCESS {
                return None;
            }
            Some(Self { lib })
        }
    }

    /// Reads discrete GPU telemetry for device index 0.
    pub fn read_gpu_report(&self) -> Option<GpuReport> {
        unsafe {
            let get_handle: libloading::Symbol<NvmlGetHandleFn> =
                self.lib.get(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?;
            let mut device: *mut c_void = std::ptr::null_mut();
            if get_handle(0, &mut device) != NVML_SUCCESS || device.is_null() {
                return None;
            }

            let name = self
                .lib
                .get::<NvmlGetNameFn>(b"nvmlDeviceGetName\0")
                .ok()
                .and_then(|f| {
                    let mut buf = [0u8; 96];
                    if f(device, buf.as_mut_ptr(), buf.len() as u32) == NVML_SUCCESS {
                        CStr::from_bytes_until_nul(&buf)
                            .ok()
                            .map(|s| s.to_string_lossy().into_owned())
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| "NVIDIA GPU".to_owned());

            let mut temp_c = 0u32;
            let get_temp: libloading::Symbol<NvmlGetTempFn> =
                self.lib.get(b"nvmlDeviceGetTemperature\0").ok()?;
            if get_temp(device, NVML_TEMPERATURE_GPU, &mut temp_c) != NVML_SUCCESS {
                return None;
            }

            let mut util = NvmlUtilization { gpu: 0, memory: 0 };
            let utilization_percent = self
                .lib
                .get::<NvmlGetUtilFn>(b"nvmlDeviceGetUtilizationRates\0")
                .ok()
                .filter(|f| f(device, &mut util) == NVML_SUCCESS)
                .map(|_| util.gpu)
                .unwrap_or(0);

            let mut graphics_clock_mhz = 0u32;
            if let Ok(get_clock) = self.lib.get::<NvmlGetClockFn>(b"nvmlDeviceGetClockInfo\0") {
                if get_clock(device, NVML_CLOCK_GRAPHICS, &mut graphics_clock_mhz) != NVML_SUCCESS {
                    graphics_clock_mhz = 0;
                }
            }

            let mut power_mw = 0u32;
            if let Ok(get_power) = self.lib.get::<NvmlGetPowerFn>(b"nvmlDeviceGetPowerUsage\0") {
                if get_power(device, &mut power_mw) != NVML_SUCCESS || power_mw > 300_000 {
                    power_mw = 0;
                }
            }

            Some(GpuReport {
                name,
                temp_c,
                utilization_percent,
                graphics_clock_mhz,
                power_mw,
            })
        }
    }
}

impl Drop for NvmlProbe {
    fn drop(&mut self) {
        unsafe {
            if let Ok(shutdown) = self.lib.get::<NvmlShutdownFn>(b"nvmlShutdown\0") {
                let _ = shutdown();
            }
        }
    }
}

/// Convenience helper that loads `nvml.dll` on demand and reads device 0 telemetry.
pub fn read_gpu_report() -> Option<GpuReport> {
    NvmlProbe::load().and_then(|probe| probe.read_gpu_report())
}
