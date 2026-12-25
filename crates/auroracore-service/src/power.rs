use crate::coordinator::ServiceCoordinator;
use auroracore_hw::backend::HardwareBackend;
use std::ffi::c_void;
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, PowerRegisterSuspendResumeNotification, PowerSettingRegisterNotification,
    PowerSettingUnregisterNotification, PowerUnregisterSuspendResumeNotification,
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, HPOWERNOTIFY, POWERBROADCAST_SETTING, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::SystemServices::GUID_ACDC_POWER_SOURCE;
use windows::Win32::UI::WindowsAndMessaging::{
    DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_POWERSETTINGCHANGE,
};

const RESUME_SETTLE_DELAY: Duration = Duration::from_secs(5);

/// Queries the current AC/DC power line status via `GetSystemPowerStatus`.
pub fn is_currently_on_ac() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) }.is_ok() {
        // 0 = Offline (DC), 1 = Online (AC), 255 = Unknown (default to AC)
        status.ACLineStatus != 0
    } else {
        true
    }
}

/// RAII guard for Win32 suspend/resume and AC/DC power source notifications.
pub struct PowerMonitor<H: HardwareBackend + 'static> {
    suspend_handle: HPOWERNOTIFY,
    acdc_handle: HPOWERNOTIFY,
    context_ptr: *mut Arc<ServiceCoordinator<H>>,
}

// SAFETY: `PowerMonitor` only unregisters OS handles and frees its `Arc` box on `Drop`.
unsafe impl<H: HardwareBackend + 'static> Send for PowerMonitor<H> {}
unsafe impl<H: HardwareBackend + 'static> Sync for PowerMonitor<H> {}

impl<H: HardwareBackend + 'static> PowerMonitor<H> {
    /// Registers OS power callbacks for `PBT_APMRESUMEAUTOMATIC` and `GUID_ACDC_POWER_SOURCE`.
    pub fn register(coordinator: Arc<ServiceCoordinator<H>>) -> Result<Self, String> {
        let context_ptr = Box::into_raw(Box::new(coordinator));
        let params = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(power_callback::<H>),
            Context: context_ptr.cast::<c_void>(),
        };
        let recipient = HANDLE(&params as *const _ as *mut c_void);

        let mut suspend_raw: *mut c_void = std::ptr::null_mut();
        let suspend_err = unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                recipient,
                &mut suspend_raw,
            )
        };
        if suspend_err != ERROR_SUCCESS {
            // SAFETY: Registration failed; reclaim `context_ptr`.
            unsafe {
                drop(Box::from_raw(context_ptr));
            }
            return Err(format!(
                "PowerRegisterSuspendResumeNotification failed: {suspend_err:?}"
            ));
        }
        let suspend_handle = HPOWERNOTIFY(suspend_raw as isize);

        let mut acdc_raw: *mut c_void = std::ptr::null_mut();
        let acdc_err = unsafe {
            PowerSettingRegisterNotification(
                &GUID_ACDC_POWER_SOURCE,
                DEVICE_NOTIFY_CALLBACK,
                recipient,
                &mut acdc_raw,
            )
        };
        if acdc_err != ERROR_SUCCESS {
            unsafe {
                let _ = PowerUnregisterSuspendResumeNotification(suspend_handle);
                drop(Box::from_raw(context_ptr));
            }
            return Err(format!(
                "PowerSettingRegisterNotification failed: {acdc_err:?}"
            ));
        }
        let acdc_handle = HPOWERNOTIFY(acdc_raw as isize);

        Ok(Self {
            suspend_handle,
            acdc_handle,
            context_ptr,
        })
    }
}

impl<H: HardwareBackend + 'static> Drop for PowerMonitor<H> {
    fn drop(&mut self) {
        unsafe {
            if !self.acdc_handle.is_invalid() {
                let _ = PowerSettingUnregisterNotification(self.acdc_handle);
            }
            if !self.suspend_handle.is_invalid() {
                let _ = PowerUnregisterSuspendResumeNotification(self.suspend_handle);
            }
            if !self.context_ptr.is_null() {
                drop(Box::from_raw(self.context_ptr));
                self.context_ptr = std::ptr::null_mut();
            }
        }
    }
}

unsafe extern "system" fn power_callback<H: HardwareBackend + 'static>(
    context: *const c_void,
    event_type: u32,
    setting: *const c_void,
) -> u32 {
    if context.is_null() {
        return ERROR_SUCCESS.0;
    }

    // SAFETY: `context` points to a live `Arc<ServiceCoordinator<H>>` owned by `PowerMonitor`.
    let coord = Arc::clone(&*context.cast::<Arc<ServiceCoordinator<H>>>());

    match event_type {
        PBT_APMRESUMEAUTOMATIC => {
            std::thread::spawn(move || {
                std::thread::sleep(RESUME_SETTLE_DELAY);
                coord.on_system_resume();
            });
        }
        PBT_POWERSETTINGCHANGE if !setting.is_null() => {
            let pbs = &*setting.cast::<POWERBROADCAST_SETTING>();
            if pbs.PowerSetting == GUID_ACDC_POWER_SOURCE && pbs.DataLength >= 1 {
                // 0 = PoAc (AC), 1 = PoDc (Battery), 2 = PoHot (UPS)
                let on_ac = pbs.Data[0] == 0;
                std::thread::spawn(move || {
                    coord.on_power_ac_dc(on_ac);
                });
            }
        }
        _ => {}
    }

    ERROR_SUCCESS.0
}
