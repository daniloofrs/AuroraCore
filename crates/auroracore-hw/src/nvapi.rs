use crate::model::{GpuOcRange, GpuOcState, HwError};
use libloading::os::windows::{Library as WinLibrary, LOAD_LIBRARY_SEARCH_SYSTEM32};
use libloading::Library;
use std::ffi::c_void;
use std::path::PathBuf;

const NVAPI_OK: i32 = 0;
const NVAPI_INCOMPATIBLE_STRUCT_VERSION: i32 = -9;

const NVAPI_INITIALIZE: u32 = 0x0150_E828;
const NVAPI_UNLOAD: u32 = 0xD22B_DD7E;
const NVAPI_ENUM_PHYSICAL_GPUS: u32 = 0xE5AC_921F;
const NVAPI_GPU_CLIENT_POWER_TOPOLOGY_GET_STATUS: u32 = 0x0EDC_F624;
const NVAPI_GPU_GET_PSTATES20: u32 = 0x6FF8_1213;
const NVAPI_GPU_SET_PSTATES20: u32 = 0x0F4D_AE6B;

const NVAPI_MAX_PHYSICAL_GPUS: usize = 64;
const NVAPI_MAX_GPU_PSTATES20_PSTATES: usize = 16;
const NVAPI_MAX_GPU_PSTATES20_CLOCKS: usize = 8;
const NVAPI_MAX_GPU_PSTATES20_BASE_VOLTAGES: usize = 4;

const NVAPI_GPU_PERF_PSTATE_P0: u32 = 0;
const NVAPI_GPU_PUBLIC_CLOCK_GRAPHICS: u32 = 0;
const NVAPI_GPU_PUBLIC_CLOCK_MEMORY: u32 = 4;

pub const CORE_OFFSET_HARD_MIN_MHZ: i32 = -500;
pub const CORE_OFFSET_HARD_MAX_MHZ: i32 = 500;
pub const MEM_OFFSET_HARD_MIN_MHZ: i32 = -1000;
pub const MEM_OFFSET_HARD_MAX_MHZ: i32 = 1500;

type QueryInterfaceFn = unsafe extern "C" fn(u32) -> *const c_void;
type NvApiInitFn = unsafe extern "C" fn() -> i32;
type NvApiUnloadFn = unsafe extern "C" fn() -> i32;
type NvApiEnumPhysicalGpusFn = unsafe extern "C" fn(*mut *mut c_void, *mut u32) -> i32;
type NvApiGetPstates20Fn = unsafe extern "C" fn(*mut c_void, *mut NvGpuPerfPstates20InfoV2) -> i32;
type NvApiSetPstates20Fn = unsafe extern "C" fn(*mut c_void, *const NvGpuPerfPstates20InfoV2) -> i32;
type NvApiPowerTopologyGetStatusFn = unsafe extern "C" fn(*mut c_void, *mut [u8; 64]) -> i32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NvGpuPerfPstates20ParamDelta {
    pub value: i32,
    pub min: i32,
    pub max: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NvGpuPstate20ClockEntryV1 {
    pub domain_id: u32,
    pub type_id: u32,
    pub b_is_editable: u32,
    pub freq_delta_khz: NvGpuPerfPstates20ParamDelta,
    pub data: [u32; 5],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NvGpuPstate20BaseVoltageEntryV1 {
    pub domain_id: u32,
    pub b_is_editable: u32,
    pub volt_uv: u32,
    pub volt_delta_uv: NvGpuPerfPstates20ParamDelta,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvGpuPerfPstates20Pstate {
    pub pstate_id: u32,
    pub b_is_editable: u32,
    pub clocks: [NvGpuPstate20ClockEntryV1; NVAPI_MAX_GPU_PSTATES20_CLOCKS],
    pub base_voltages: [NvGpuPstate20BaseVoltageEntryV1; NVAPI_MAX_GPU_PSTATES20_BASE_VOLTAGES],
}

impl Default for NvGpuPerfPstates20Pstate {
    fn default() -> Self {
        Self {
            pstate_id: 0,
            b_is_editable: 0,
            clocks: [NvGpuPstate20ClockEntryV1::default(); NVAPI_MAX_GPU_PSTATES20_CLOCKS],
            base_voltages: [NvGpuPstate20BaseVoltageEntryV1::default();
                NVAPI_MAX_GPU_PSTATES20_BASE_VOLTAGES],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvGpuPerfPstates20InfoV2 {
    pub version: u32,
    pub b_is_editable: u32,
    pub num_pstates: u32,
    pub num_clocks: u32,
    pub num_base_voltages: u32,
    pub pstates: [NvGpuPerfPstates20Pstate; NVAPI_MAX_GPU_PSTATES20_PSTATES],
    pub ov: NvGpuPerfPstates20Ov,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvGpuPerfPstates20Ov {
    pub num_voltages: u32,
    pub voltages: [NvGpuPstate20BaseVoltageEntryV1; NVAPI_MAX_GPU_PSTATES20_BASE_VOLTAGES],
}

impl Default for NvGpuPerfPstates20Ov {
    fn default() -> Self {
        Self {
            num_voltages: 0,
            voltages: [NvGpuPstate20BaseVoltageEntryV1::default();
                NVAPI_MAX_GPU_PSTATES20_BASE_VOLTAGES],
        }
    }
}

impl Default for NvGpuPerfPstates20InfoV2 {
    fn default() -> Self {
        Self {
            version: make_nvapi_version(std::mem::size_of::<Self>(), 2),
            b_is_editable: 0,
            num_pstates: 0,
            num_clocks: 0,
            num_base_voltages: 0,
            pstates: [NvGpuPerfPstates20Pstate::default(); NVAPI_MAX_GPU_PSTATES20_PSTATES],
            ov: NvGpuPerfPstates20Ov::default(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvGpuPerfPstates20InfoV1 {
    pub version: u32,
    pub b_is_editable: u32,
    pub num_pstates: u32,
    pub num_clocks: u32,
    pub num_base_voltages: u32,
    pub pstates: [NvGpuPerfPstates20Pstate; NVAPI_MAX_GPU_PSTATES20_PSTATES],
}

pub const fn make_nvapi_version(struct_size: usize, version: u32) -> u32 {
    (struct_size as u32) | (version << 16)
}

pub fn clamp_offset(value_mhz: i32, driver_range: GpuOcRange, hard_min: i32, hard_max: i32) -> i32 {
    let min = driver_range.min_mhz.max(hard_min);
    let max = driver_range.max_mhz.min(hard_max);
    if min > max {
        0
    } else {
        value_mhz.clamp(min, max)
    }
}

struct NvApiSession {
    _lib: Library,
    query: QueryInterfaceFn,
    gpu_handle: *mut c_void,
}

impl NvApiSession {
    fn load() -> Result<Self, HwError> {
        let system_root = std::env::var_os("SystemRoot")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| HwError::Wmi("SystemRoot not set".to_string()))?;
        let nvapi_path = system_root.join("System32").join("nvapi64.dll");
        if !nvapi_path.is_file() {
            return Err(HwError::UnsupportedOrFailed);
        }

        unsafe {
            let win_lib = WinLibrary::load_with_flags(&nvapi_path, LOAD_LIBRARY_SEARCH_SYSTEM32)
                .map_err(|_| HwError::UnsupportedOrFailed)?;
            let lib: Library = win_lib.into();
            let query_sym: libloading::Symbol<QueryInterfaceFn> = lib
                .get(b"nvapi_QueryInterface\0")
                .map_err(|_| HwError::UnsupportedOrFailed)?;
            let query = *query_sym;

            let init_ptr = query(NVAPI_INITIALIZE);
            if init_ptr.is_null() {
                return Err(HwError::UnsupportedOrFailed);
            }
            let init: NvApiInitFn = std::mem::transmute(init_ptr);
            if init() != NVAPI_OK {
                return Err(HwError::UnsupportedOrFailed);
            }

            let enum_ptr = query(NVAPI_ENUM_PHYSICAL_GPUS);
            if enum_ptr.is_null() {
                return Err(HwError::UnsupportedOrFailed);
            }
            let enum_gpus: NvApiEnumPhysicalGpusFn = std::mem::transmute(enum_ptr);
            let mut handles = [std::ptr::null_mut(); NVAPI_MAX_PHYSICAL_GPUS];
            let mut count = 0u32;
            if enum_gpus(handles.as_mut_ptr(), &mut count) != NVAPI_OK
                || count == 0
                || handles[0].is_null()
            {
                return Err(HwError::UnsupportedOrFailed);
            }

            Ok(Self {
                _lib: lib,
                query,
                gpu_handle: handles[0],
            })
        }
    }

    fn wake_gpu(&self) {
        unsafe {
            let ptr = (self.query)(NVAPI_GPU_CLIENT_POWER_TOPOLOGY_GET_STATUS);
            if ptr.is_null() {
                return;
            }
            let func: NvApiPowerTopologyGetStatusFn = std::mem::transmute(ptr);
            let mut buf = [0u8; 64];
            let version = make_nvapi_version(buf.len(), 1);
            buf[..4].copy_from_slice(&version.to_le_bytes());
            let _ = func(self.gpu_handle, &mut buf);
        }
    }

    fn get_pstates20(&self) -> Result<(NvGpuPerfPstates20InfoV2, u32), HwError> {
        unsafe {
            let ptr = (self.query)(NVAPI_GPU_GET_PSTATES20);
            if ptr.is_null() {
                return Err(HwError::UnsupportedOrFailed);
            }
            let get_fn: NvApiGetPstates20Fn = std::mem::transmute(ptr);

            let mut info = NvGpuPerfPstates20InfoV2::default();
            let mut status = get_fn(self.gpu_handle, &mut info);
            let mut used_version = 2u32;
            if status == NVAPI_INCOMPATIBLE_STRUCT_VERSION {
                info.version = make_nvapi_version(std::mem::size_of::<NvGpuPerfPstates20InfoV1>(), 1);
                status = get_fn(self.gpu_handle, &mut info);
                used_version = 1;
            }
            if status != NVAPI_OK {
                return Err(HwError::Wmi(format!("NvAPI_GPU_GetPstates20 failed ({status})")));
            }
            Ok((info, used_version))
        }
    }

    fn set_clock_delta(
        &self,
        struct_version: u32,
        domain_id: u32,
        offset_mhz: i32,
    ) -> Result<(), HwError> {
        unsafe {
            let ptr = (self.query)(NVAPI_GPU_SET_PSTATES20);
            if ptr.is_null() {
                return Err(HwError::UnsupportedOrFailed);
            }
            let set_fn: NvApiSetPstates20Fn = std::mem::transmute(ptr);

            let mut info = NvGpuPerfPstates20InfoV2 {
                version: if struct_version == 1 {
                    make_nvapi_version(std::mem::size_of::<NvGpuPerfPstates20InfoV1>(), 1)
                } else {
                    make_nvapi_version(std::mem::size_of::<NvGpuPerfPstates20InfoV2>(), 2)
                },
                num_pstates: 1,
                num_clocks: 1,
                ..Default::default()
            };
            info.pstates[0].pstate_id = NVAPI_GPU_PERF_PSTATE_P0;
            info.pstates[0].clocks[0].domain_id = domain_id;
            info.pstates[0].clocks[0].freq_delta_khz.value = offset_mhz.saturating_mul(1000);

            let status = set_fn(self.gpu_handle, &info);
            if status != NVAPI_OK {
                return Err(HwError::Wmi(format!(
                    "NvAPI_GPU_SetPstates20(domain={domain_id}) failed ({status})"
                )));
            }
            Ok(())
        }
    }
}

impl Drop for NvApiSession {
    fn drop(&mut self) {
        unsafe {
            let ptr = (self.query)(NVAPI_UNLOAD);
            if !ptr.is_null() {
                let unload: NvApiUnloadFn = std::mem::transmute(ptr);
                let _ = unload();
            }
        }
    }
}

fn extract_state(info: &NvGpuPerfPstates20InfoV2) -> GpuOcState {
    let pstate_count = (info.num_pstates as usize).min(NVAPI_MAX_GPU_PSTATES20_PSTATES);
    let clock_count = (info.num_clocks as usize).min(NVAPI_MAX_GPU_PSTATES20_CLOCKS);

    let mut state = GpuOcState::default();
    for pstate in &info.pstates[..pstate_count] {
        if pstate.pstate_id != NVAPI_GPU_PERF_PSTATE_P0 {
            continue;
        }
        for clock in &pstate.clocks[..clock_count] {
            let delta = clock.freq_delta_khz;
            let range = GpuOcRange {
                min_mhz: (delta.min / 1000).max(if clock.domain_id == NVAPI_GPU_PUBLIC_CLOCK_GRAPHICS {
                    CORE_OFFSET_HARD_MIN_MHZ
                } else {
                    MEM_OFFSET_HARD_MIN_MHZ
                }),
                max_mhz: (delta.max / 1000).min(if clock.domain_id == NVAPI_GPU_PUBLIC_CLOCK_GRAPHICS {
                    CORE_OFFSET_HARD_MAX_MHZ
                } else {
                    MEM_OFFSET_HARD_MAX_MHZ
                }),
            };
            match clock.domain_id {
                NVAPI_GPU_PUBLIC_CLOCK_GRAPHICS => {
                    state.core_offset_mhz = delta.value / 1000;
                    state.core_range = range;
                    if range.min_mhz < range.max_mhz {
                        state.supported = true;
                    }
                }
                NVAPI_GPU_PUBLIC_CLOCK_MEMORY => {
                    state.mem_offset_mhz = delta.value / 1000;
                    state.mem_range = range;
                    if range.min_mhz < range.max_mhz {
                        state.supported = true;
                    }
                }
                _ => {}
            }
        }
    }
    state
}

/// Reads current RTX GPU core/memory clock offsets and allowed ranges via `nvapi64.dll` on demand.
pub fn read_gpu_oc_state() -> Option<GpuOcState> {
    let session = NvApiSession::load().ok()?;
    session.wake_gpu();
    let (info, _) = session.get_pstates20().ok()?;
    Some(extract_state(&info))
}

/// Applies GPU core and memory clock offsets (in MHz) on `PState P0` via `nvapi64.dll` on demand.
/// Never modifies power or thermal limits (`GpuPowerDisabled = true` on `AC16250`).
pub fn apply_gpu_oc_offsets(core_offset_mhz: i32, mem_offset_mhz: i32) -> Result<GpuOcState, HwError> {
    let session = NvApiSession::load()?;
    session.wake_gpu();
    let (info, version) = session.get_pstates20()?;
    let current = extract_state(&info);
    if !current.supported {
        return Err(HwError::UnsupportedOrFailed);
    }

    if current.core_range.min_mhz < current.core_range.max_mhz {
        let clamped_core = clamp_offset(
            core_offset_mhz,
            current.core_range,
            CORE_OFFSET_HARD_MIN_MHZ,
            CORE_OFFSET_HARD_MAX_MHZ,
        );
        session.set_clock_delta(version, NVAPI_GPU_PUBLIC_CLOCK_GRAPHICS, clamped_core)?;
    }

    if current.mem_range.min_mhz < current.mem_range.max_mhz {
        let clamped_mem = clamp_offset(
            mem_offset_mhz,
            current.mem_range,
            MEM_OFFSET_HARD_MIN_MHZ,
            MEM_OFFSET_HARD_MAX_MHZ,
        );
        session.set_clock_delta(version, NVAPI_GPU_PUBLIC_CLOCK_MEMORY, clamped_mem)?;
    }

    let (updated, _) = session.get_pstates20()?;
    Ok(extract_state(&updated))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_nvapi_struct_sizes_and_version_encoding() {
        assert_eq!(std::mem::size_of::<NvGpuPerfPstates20ParamDelta>(), 12);
        assert_eq!(std::mem::size_of::<NvGpuPstate20ClockEntryV1>(), 44);
        assert_eq!(std::mem::size_of::<NvGpuPstate20BaseVoltageEntryV1>(), 24);
        assert_eq!(
            std::mem::size_of::<NvGpuPerfPstates20Pstate>(),
            8 + 8 * 44 + 4 * 24
        );
        assert_eq!(
            make_nvapi_version(std::mem::size_of::<NvGpuPerfPstates20InfoV2>(), 2),
            (std::mem::size_of::<NvGpuPerfPstates20InfoV2>() as u32) | (2 << 16)
        );
        assert_eq!(
            make_nvapi_version(std::mem::size_of::<NvGpuPerfPstates20InfoV1>(), 1),
            (std::mem::size_of::<NvGpuPerfPstates20InfoV1>() as u32) | (1 << 16)
        );
    }

    #[test]
    fn test_clamp_offset_respects_driver_and_hard_bounds() {
        let range = GpuOcRange {
            min_mhz: -250,
            max_mhz: 300,
        };
        assert_eq!(
            clamp_offset(999, range, CORE_OFFSET_HARD_MIN_MHZ, CORE_OFFSET_HARD_MAX_MHZ),
            300
        );
        assert_eq!(
            clamp_offset(-999, range, CORE_OFFSET_HARD_MIN_MHZ, CORE_OFFSET_HARD_MAX_MHZ),
            -250
        );
        assert_eq!(
            clamp_offset(120, range, CORE_OFFSET_HARD_MIN_MHZ, CORE_OFFSET_HARD_MAX_MHZ),
            120
        );

        let wide_range = GpuOcRange {
            min_mhz: -2000,
            max_mhz: 2000,
        };
        assert_eq!(
            clamp_offset(750, wide_range, CORE_OFFSET_HARD_MIN_MHZ, CORE_OFFSET_HARD_MAX_MHZ),
            500
        );
    }
}
