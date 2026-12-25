use crate::model::HwError;
use serde::{Deserialize, Serialize};
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

pub const ALIENWARE_VID: u16 = 0x187C;
pub const AFX_PACKET_LEN: usize = 34;

pub const AFX_CMD_GET_REPORT: u8 = 0x20;
pub const AFX_CMD_USER_ANIMATION: u8 = 0x21;
pub const AFX_CMD_POWER_ANIMATION: u8 = 0x22;
pub const AFX_CMD_START_SERIES: u8 = 0x23;
pub const AFX_CMD_ADD_ACTION: u8 = 0x24;
pub const AFX_CMD_SET_EVENT: u8 = 0x25;
pub const AFX_CMD_SET_DIM: u8 = 0x26;
pub const AFX_CMD_SET_COLOR: u8 = 0x27;
pub const AFX_CMD_RESET: u8 = 0x28;
pub const AFX_CMD_ERASE_SPI_FLASH: u8 = 0xFF;

const DIGCF_PRESENT: u32 = 0x0000_0002;
const DIGCF_DEVICEINTERFACE: u32 = 0x0000_0010;
const GENERIC_READ_WRITE: u32 = 0xC000_0000;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct SpDeviceInterfaceData {
    cb_size: u32,
    interface_class_guid: Guid,
    flags: u32,
    reserved: usize,
}

#[repr(C)]
struct HiddAttributes {
    size: u32,
    vendor_id: u16,
    product_id: u16,
    version_number: u16,
}

/// Discovered AlienFX ELC HID device (`VID_187C`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlienFxDevice {
    pub vid: u16,
    pub pid: u16,
    pub path: String,
    pub product_name: String,
}

/// Builds a 34-byte `AFX_CMD::SET_COLOR` (`0x27`) HID packet for all zones in `zone_mask`.
pub fn build_set_color_packet(r: u8, g: u8, b: u8, zone_mask: u16) -> [u8; AFX_PACKET_LEN] {
    let mut pkt = [0u8; AFX_PACKET_LEN];
    pkt[0] = 0x03;
    pkt[1] = AFX_CMD_SET_COLOR;
    pkt[2] = (zone_mask & 0xFF) as u8;
    pkt[3] = (zone_mask >> 8) as u8;
    pkt[4] = r;
    pkt[5] = g;
    pkt[6] = b;
    pkt
}

/// Builds a 34-byte `AFX_CMD::SET_DIM` (`0x26`) HID packet (`percent` clamped to `0..=100`).
pub fn build_set_dim_packet(dim_percent: u8, zone_mask: u16) -> [u8; AFX_PACKET_LEN] {
    let mut pkt = [0u8; AFX_PACKET_LEN];
    pkt[0] = 0x03;
    pkt[1] = AFX_CMD_SET_DIM;
    pkt[2] = dim_percent.min(100);
    pkt[3] = (zone_mask & 0xFF) as u8;
    pkt[4] = (zone_mask >> 8) as u8;
    pkt
}

/// Builds a 34-byte `AFX_CMD::RESET` (`0x28`) HID packet.
pub fn build_reset_packet() -> [u8; AFX_PACKET_LEN] {
    let mut pkt = [0u8; AFX_PACKET_LEN];
    pkt[0] = 0x03;
    pkt[1] = AFX_CMD_RESET;
    pkt
}

struct HidLibs {
    hid: libloading::Library,
    setupapi: libloading::Library,
}

impl HidLibs {
    fn load() -> Option<Self> {
        unsafe {
            let hid = libloading::Library::new("hid.dll").ok()?;
            let setupapi = libloading::Library::new("setupapi.dll").ok()?;
            Some(Self { hid, setupapi })
        }
    }
}

/// Enumerates connected `VID_187C` AlienFX HID devices on demand.
/// Note: `AC16250` (`0x0E0C`) has no internal RGB ELC MCU; returns empty unless an external Dell/Alienware RGB peripheral is attached.
pub fn enumerate_devices() -> Vec<AlienFxDevice> {
    let Some(libs) = HidLibs::load() else {
        return Vec::new();
    };
    unsafe { enumerate_devices_with_libs(&libs) }
}

/// Sends a static RGB color to all connected `VID_187C` AlienFX devices.
pub fn set_all_color(r: u8, g: u8, b: u8) -> Result<usize, HwError> {
    let packet = build_set_color_packet(r, g, b, 0xFFFF);
    send_packet_to_all(&packet)
}

/// Sends a dimming level (`0..=100%`) to all connected `VID_187C` AlienFX devices.
pub fn set_all_dim(percent: u8) -> Result<usize, HwError> {
    let packet = build_set_dim_packet(percent, 0xFFFF);
    send_packet_to_all(&packet)
}

fn send_packet_to_all(packet: &[u8; AFX_PACKET_LEN]) -> Result<usize, HwError> {
    let libs = HidLibs::load().ok_or(HwError::UnsupportedOrFailed)?;
    let devices = unsafe { enumerate_devices_with_libs(&libs) };
    if devices.is_empty() {
        return Err(HwError::UnsupportedOrFailed);
    }

    type HidDSetOutputReportFn = unsafe extern "system" fn(HANDLE, *const u8, u32) -> i32;
    let Ok(set_output) = (unsafe {
        libs.hid
            .get::<HidDSetOutputReportFn>(b"HidD_SetOutputReport\0")
    }) else {
        return Err(HwError::UnsupportedOrFailed);
    };

    let mut updated = 0usize;
    for dev in devices {
        let wide: Vec<u16> = OsStr::new(&dev.path)
            .encode_wide()
            .chain(Some(0))
            .collect();
        let handle = unsafe {
            CreateFileW(
                PCWSTR::from_raw(wide.as_ptr()),
                GENERIC_READ_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        };
        if let Ok(h) = handle {
            if !h.is_invalid() && h != INVALID_HANDLE_VALUE {
                let ok = unsafe { set_output(h, packet.as_ptr(), packet.len() as u32) };
                unsafe {
                    let _ = CloseHandle(h);
                }
                if ok != 0 {
                    updated += 1;
                }
            }
        }
    }
    if updated == 0 {
        Err(HwError::UnsupportedOrFailed)
    } else {
        Ok(updated)
    }
}

unsafe fn enumerate_devices_with_libs(libs: &HidLibs) -> Vec<AlienFxDevice> {
    type HidDGetHidGuidFn = unsafe extern "system" fn(*mut Guid);
    type HidDGetAttributesFn = unsafe extern "system" fn(HANDLE, *mut HiddAttributes) -> i32;
    type HidDGetProductStringFn = unsafe extern "system" fn(HANDLE, *mut u16, u32) -> i32;
    type SetupDiGetClassDevsWFn =
        unsafe extern "system" fn(*const Guid, *const u16, HWNDCompat, u32) -> *mut c_void;
    type SetupDiEnumDeviceInterfacesFn = unsafe extern "system" fn(
        *mut c_void,
        *const c_void,
        *const Guid,
        u32,
        *mut SpDeviceInterfaceData,
    ) -> i32;
    type SetupDiGetDeviceInterfaceDetailWFn = unsafe extern "system" fn(
        *mut c_void,
        *const SpDeviceInterfaceData,
        *mut u8,
        u32,
        *mut u32,
        *mut c_void,
    ) -> i32;
    type SetupDiDestroyDeviceInfoListFn = unsafe extern "system" fn(*mut c_void) -> i32;
    type HWNDCompat = *mut c_void;

    let Ok(get_guid) = libs.hid.get::<HidDGetHidGuidFn>(b"HidD_GetHidGuid\0") else {
        return Vec::new();
    };
    let Ok(get_attrs) = libs.hid.get::<HidDGetAttributesFn>(b"HidD_GetAttributes\0") else {
        return Vec::new();
    };
    let get_product = libs
        .hid
        .get::<HidDGetProductStringFn>(b"HidD_GetProductString\0")
        .ok();
    let Ok(get_class_devs) = libs
        .setupapi
        .get::<SetupDiGetClassDevsWFn>(b"SetupDiGetClassDevsW\0")
    else {
        return Vec::new();
    };
    let Ok(enum_ifaces) = libs
        .setupapi
        .get::<SetupDiEnumDeviceInterfacesFn>(b"SetupDiEnumDeviceInterfaces\0")
    else {
        return Vec::new();
    };
    let Ok(get_detail) = libs
        .setupapi
        .get::<SetupDiGetDeviceInterfaceDetailWFn>(b"SetupDiGetDeviceInterfaceDetailW\0")
    else {
        return Vec::new();
    };
    let Ok(destroy_list) = libs
        .setupapi
        .get::<SetupDiDestroyDeviceInfoListFn>(b"SetupDiDestroyDeviceInfoList\0")
    else {
        return Vec::new();
    };

    let mut hid_guid = Guid::default();
    get_guid(&mut hid_guid);

    let dev_info = get_class_devs(
        &hid_guid,
        std::ptr::null(),
        std::ptr::null_mut(),
        DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
    );
    if dev_info.is_null() || dev_info == (-1isize as *mut c_void) {
        return Vec::new();
    }

    let mut devices = Vec::new();
    let mut index = 0u32;
    loop {
        let mut iface_data = SpDeviceInterfaceData {
            cb_size: std::mem::size_of::<SpDeviceInterfaceData>() as u32,
            interface_class_guid: Guid::default(),
            flags: 0,
            reserved: 0,
        };
        if enum_ifaces(dev_info, std::ptr::null(), &hid_guid, index, &mut iface_data) == 0 {
            break;
        }
        index += 1;

        let mut required_size = 0u32;
        let _ = get_detail(
            dev_info,
            &iface_data,
            std::ptr::null_mut(),
            0,
            &mut required_size,
            std::ptr::null_mut(),
        );
        if required_size <= 4 || required_size > 4096 {
            continue;
        }

        let mut buf = vec![0u8; required_size as usize];
        let cb_size = if std::mem::size_of::<usize>() == 8 {
            8u32
        } else {
            6u32
        };
        buf[..4].copy_from_slice(&cb_size.to_le_bytes());

        if get_detail(
            dev_info,
            &iface_data,
            buf.as_mut_ptr(),
            required_size,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ) == 0
        {
            continue;
        }

        let path_u16: Vec<u16> = buf[4..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|&u| u != 0)
            .collect();
        if path_u16.is_empty() {
            continue;
        }
        let path_str = String::from_utf16_lossy(&path_u16);
        let mut wide_null = path_u16;
        wide_null.push(0);

        let Ok(handle) = CreateFileW(
            PCWSTR::from_raw(wide_null.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        ) else {
            continue;
        };
        if handle.is_invalid() || handle == INVALID_HANDLE_VALUE {
            continue;
        }

        let mut attrs = HiddAttributes {
            size: std::mem::size_of::<HiddAttributes>() as u32,
            vendor_id: 0,
            product_id: 0,
            version_number: 0,
        };
        if get_attrs(handle, &mut attrs) != 0 && attrs.vendor_id == ALIENWARE_VID {
            let mut prod_buf = [0u16; 128];
            let product_name = if let Some(ref prod_fn) = get_product {
                if prod_fn(handle, prod_buf.as_mut_ptr(), (prod_buf.len() * 2) as u32) != 0 {
                    let len = prod_buf
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(prod_buf.len());
                    String::from_utf16_lossy(&prod_buf[..len])
                } else {
                    format!("AlienFX PID 0x{:04X}", attrs.product_id)
                }
            } else {
                format!("AlienFX PID 0x{:04X}", attrs.product_id)
            };
            devices.push(AlienFxDevice {
                vid: attrs.vendor_id,
                pid: attrs.product_id,
                path: path_str,
                product_name,
            });
        }
        let _ = CloseHandle(handle);
    }

    let _ = destroy_list(dev_info);
    devices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_afx_packet_builders() {
        let color = build_set_color_packet(0x11, 0x22, 0x33, 0x0102);
        assert_eq!(color.len(), AFX_PACKET_LEN);
        assert_eq!(color[0], 0x03);
        assert_eq!(color[1], AFX_CMD_SET_COLOR);
        assert_eq!(color[2], 0x02);
        assert_eq!(color[3], 0x01);
        assert_eq!(&color[4..7], &[0x11, 0x22, 0x33]);

        let dim = build_set_dim_packet(150, 0xFFFF);
        assert_eq!(dim[1], AFX_CMD_SET_DIM);
        assert_eq!(dim[2], 100);
        assert_eq!(dim[3], 0xFF);
        assert_eq!(dim[4], 0xFF);

        let reset = build_reset_packet();
        assert_eq!(reset[1], AFX_CMD_RESET);
    }
}
