use crate::model::HwError;
use std::sync::mpsc::{self, SyncSender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::{BSTR, HRESULT, VARIANT};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator,
    WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_FLAG_RETURN_WBEM_COMPLETE,
    WBEM_GENERIC_FLAG_TYPE, WBEM_INFINITE,
};

const WMI_NAMESPACE: &str = r"root\WMI";
const AWCC_CLASS: &str = "AWCCWmiMethodFunction";
const AWCC_INSTANCE: &str = r#"AWCCWmiMethodFunction.InstanceName="ACPI\\PNP0C14\\AWCC_0""#;
const DDV_CLASS: &str = "DDVWmiMethodFunction";
const MIN_THERMAL_PACING: Duration = Duration::from_millis(5);

/// Transport abstraction for invoking `AWCCWmiMethodFunction` and `DDVWmiMethodFunction`.
pub trait WmiTransport: Send + Sync {
    fn invoke_awcc(&self, method: &str, arg2: u32) -> Result<u32, HwError>;
    fn invoke_ddv(&self, method: &str, arg2: u32) -> Result<u32, HwError>;
}

enum WmiTarget {
    Awcc,
    Ddv,
}

struct WmiRequest {
    target: WmiTarget,
    method: String,
    arg2: u32,
    reply: SyncSender<Result<u32, HwError>>,
}

/// Live Windows COM WMI transport targeting `root\WMI` with a persistent worker session,
/// cached DDV `__RELPATH`, reconnect-on-error, and serialized >=5ms pacing.
pub struct ComWmiTransport {
    tx: Option<mpsc::Sender<WmiRequest>>,
    worker: Option<JoinHandle<()>>,
}

impl ComWmiTransport {
    /// Creates a new `ComWmiTransport` backed by a dedicated persistent MTA COM worker thread.
    pub fn new() -> Result<Self, HwError> {
        let (tx, rx) = mpsc::channel::<WmiRequest>();
        let (init_tx, init_rx) = mpsc::sync_channel::<Result<(), HwError>>(1);

        let worker = std::thread::Builder::new()
            .name("auroracore-wmi".to_string())
            .spawn(move || {
                // Keep `_com` declared before `session` so COM interfaces drop before `CoUninitialize`.
                let _com = match ComScope::enter() {
                    Ok(guard) => {
                        let _ = init_tx.send(Ok(()));
                        guard
                    }
                    Err(err) => {
                        let _ = init_tx.send(Err(err));
                        return;
                    }
                };

                let mut session: Option<IWbemServices> = None;
                let mut ddv_relpath: Option<String> = None;
                let mut last_call = Instant::now() - MIN_THERMAL_PACING;

                while let Ok(req) = rx.recv() {
                    let elapsed = last_call.elapsed();
                    if elapsed < MIN_THERMAL_PACING {
                        std::thread::sleep(MIN_THERMAL_PACING - elapsed);
                    }
                    let result = Self::execute_with_reconnect(
                        &mut session,
                        &mut ddv_relpath,
                        req.target,
                        &req.method,
                        req.arg2,
                    );
                    last_call = Instant::now();
                    let _ = req.reply.send(result);
                }

                drop(ddv_relpath);
                drop(session);
            })
            .map_err(|e| HwError::Wmi(format!("failed to spawn WMI worker thread: {e}")))?;

        match init_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                tx: Some(tx),
                worker: Some(worker),
            }),
            Ok(Err(err)) => {
                let _ = worker.join();
                Err(err)
            }
            Err(err) => {
                let _ = worker.join();
                Err(HwError::Wmi(format!("WMI worker initialization failed: {err}")))
            }
        }
    }

    fn send(&self, target: WmiTarget, method: &str, arg2: u32) -> Result<u32, HwError> {
        let tx = self
            .tx
            .as_ref()
            .ok_or_else(|| HwError::Wmi("WMI transport is shut down".to_string()))?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        tx.send(WmiRequest {
            target,
            method: method.to_owned(),
            arg2,
            reply: reply_tx,
        })
        .map_err(|_| HwError::Wmi("WMI worker thread exited".to_string()))?;
        reply_rx
            .recv()
            .map_err(|_| HwError::Wmi("WMI worker dropped reply channel".to_string()))?
    }

    fn execute_with_reconnect(
        session: &mut Option<IWbemServices>,
        ddv_relpath: &mut Option<String>,
        target: WmiTarget,
        method: &str,
        arg2: u32,
    ) -> Result<u32, HwError> {
        for attempt in 0..2 {
            if session.is_none() {
                *session = Some(Self::connect_services()?);
            }
            let services = session.as_ref().expect("session initialized above");
            let res = match target {
                WmiTarget::Awcc => {
                    Self::exec_u32_method(services, AWCC_CLASS, AWCC_INSTANCE, method, arg2)
                }
                WmiTarget::Ddv => {
                    if ddv_relpath.is_none() {
                        *ddv_relpath = Some(Self::first_instance_path(services, DDV_CLASS)?);
                    }
                    let path = ddv_relpath.as_deref().expect("ddv_relpath initialized above");
                    Self::exec_u32_method(services, DDV_CLASS, path, method, arg2)
                }
            };
            match res {
                Ok(val) => return Ok(val),
                Err(_) if attempt == 0 => {
                    *session = None;
                    *ddv_relpath = None;
                }
                Err(err) => return Err(err),
            }
        }
        unreachable!("loop returns on attempt 1")
    }

    fn connect_services() -> Result<IWbemServices, HwError> {
        unsafe {
            let locator: IWbemLocator =
                CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| HwError::Wmi(format!("CoCreateInstance(WbemLocator): {e}")))?;

            let services = locator
                .ConnectServer(
                    &BSTR::from(WMI_NAMESPACE),
                    &BSTR::new(),
                    &BSTR::new(),
                    &BSTR::new(),
                    0,
                    &BSTR::new(),
                    None,
                )
                .map_err(|e| HwError::Wmi(format!("ConnectServer(root\\WMI): {e}")))?;

            CoSetProxyBlanket(
                &services,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )
            .map_err(|e| HwError::Wmi(format!("CoSetProxyBlanket: {e}")))?;

            Ok(services)
        }
    }

    fn first_instance_path(services: &IWbemServices, class_name: &str) -> Result<String, HwError> {
        unsafe {
            let enumerator: IEnumWbemClassObject = services
                .CreateInstanceEnum(
                    &BSTR::from(class_name),
                    WBEM_GENERIC_FLAG_TYPE(
                        WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0,
                    ),
                    None,
                )
                .map_err(|e| HwError::Wmi(format!("CreateInstanceEnum({class_name}): {e}")))?;

            let mut objs: [Option<IWbemClassObject>; 1] = [None];
            let mut returned = 0u32;
            enumerator
                .Next(WBEM_INFINITE, &mut objs, &mut returned)
                .ok()
                .map_err(|e| HwError::Wmi(format!("IEnumWbemClassObject::Next({class_name}): {e}")))?;

            let obj = objs[0]
                .take()
                .ok_or_else(|| HwError::Wmi(format!("no WMI instance found for {class_name}")))?;

            let mut relpath_var = VARIANT::default();
            obj.Get(&BSTR::from("__RELPATH"), 0, &mut relpath_var, None, None)
                .map_err(|e| HwError::Wmi(format!("Get(__RELPATH): {e}")))?;

            let path = relpath_var.to_string();
            if path.is_empty() {
                Err(HwError::Wmi(format!("empty __RELPATH for {class_name}")))
            } else {
                Ok(path)
            }
        }
    }

    fn exec_u32_method(
        services: &IWbemServices,
        class_name: &str,
        instance_path: &str,
        method: &str,
        arg2: u32,
    ) -> Result<u32, HwError> {
        unsafe {
            let mut class_obj: Option<IWbemClassObject> = None;
            services
                .GetObject(
                    &BSTR::from(class_name),
                    WBEM_FLAG_RETURN_WBEM_COMPLETE,
                    None,
                    Some(&mut class_obj),
                    None,
                )
                .map_err(|e| HwError::Wmi(format!("GetObject({class_name}): {e}")))?;

            let class_obj = class_obj
                .ok_or_else(|| HwError::Wmi(format!("missing class object {class_name}")))?;

            let mut in_params_def: Option<IWbemClassObject> = None;
            class_obj
                .GetMethod(
                    &BSTR::from(method),
                    0,
                    &mut in_params_def,
                    std::ptr::null_mut(),
                )
                .map_err(|e| HwError::Wmi(format!("GetMethod({class_name}.{method}): {e}")))?;

            let in_params = match in_params_def {
                Some(def) => {
                    let instance = def
                        .SpawnInstance(0)
                        .map_err(|e| HwError::Wmi(format!("SpawnInstance({method}): {e}")))?;
                    let arg2_var = VARIANT::from(arg2 as i32);
                    instance
                        .Put(&BSTR::from("arg2"), 0, &arg2_var, 0)
                        .map_err(|e| HwError::Wmi(format!("Put(arg2) on {method}: {e}")))?;
                    Some(instance)
                }
                None => None,
            };

            let mut out_params: Option<IWbemClassObject> = None;
            services
                .ExecMethod(
                    &BSTR::from(instance_path),
                    &BSTR::from(method),
                    WBEM_GENERIC_FLAG_TYPE(0),
                    None,
                    in_params.as_ref(),
                    Some(&mut out_params),
                    None,
                )
                .map_err(|e| HwError::Wmi(format!("ExecMethod({method}): {e}")))?;

            let out_params = out_params
                .ok_or_else(|| HwError::Wmi(format!("missing output params for {method}")))?;

            let mut out_var = VARIANT::default();
            out_params
                .Get(&BSTR::from("argr"), 0, &mut out_var, None, None)
                .map_err(|e| HwError::Wmi(format!("Get(argr) on {method}: {e}")))?;

            extract_u32(&out_var, method)
        }
    }
}

impl WmiTransport for ComWmiTransport {
    fn invoke_awcc(&self, method: &str, arg2: u32) -> Result<u32, HwError> {
        self.send(WmiTarget::Awcc, method, arg2)
    }

    fn invoke_ddv(&self, method: &str, arg2: u32) -> Result<u32, HwError> {
        self.send(WmiTarget::Ddv, method, arg2)
    }
}

impl Drop for ComWmiTransport {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
fn run_paced<F, R>(pacing: &std::sync::Mutex<Instant>, op: F) -> R
where
    F: FnOnce() -> R,
{
    let mut last = pacing.lock().unwrap_or_else(|e| e.into_inner());
    let elapsed = last.elapsed();
    if elapsed < MIN_THERMAL_PACING {
        std::thread::sleep(MIN_THERMAL_PACING - elapsed);
    }
    let result = op();
    *last = Instant::now();
    result
}

struct ComScope {
    should_uninit: bool,
}

impl ComScope {
    fn enter() -> Result<Self, HwError> {
        let hr: HRESULT = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(HwError::Wmi(format!("CoInitializeEx failed: {hr:?}")))
        }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

fn extract_u32(var: &VARIANT, method: &str) -> Result<u32, HwError> {
    if let Ok(v) = i32::try_from(var) {
        Ok(v as u32)
    } else if let Ok(v) = u32::try_from(var) {
        Ok(v)
    } else {
        Err(HwError::Wmi(format!(
            "unexpected VARIANT value {var:?} for argr in {method}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    #[test]
    fn test_run_paced_serializes_concurrent_calls_and_enforces_spacing() {
        let pacing = Arc::new(Mutex::new(Instant::now() - MIN_THERMAL_PACING));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let intervals = Arc::new(Mutex::new(Vec::<(Instant, Instant)>::new()));

        let handles: Vec<_> = (0..4)
            .map(|_| {
                let pacing = Arc::clone(&pacing);
                let in_flight = Arc::clone(&in_flight);
                let intervals = Arc::clone(&intervals);
                std::thread::spawn(move || {
                    run_paced(&pacing, || {
                        let active = in_flight.fetch_add(1, Ordering::SeqCst);
                        assert_eq!(active, 0, "concurrent WMI calls must be serialized");
                        let start = Instant::now();
                        std::thread::sleep(Duration::from_millis(2));
                        let end = Instant::now();
                        in_flight.fetch_sub(1, Ordering::SeqCst);
                        intervals.lock().unwrap().push((start, end));
                    });
                })
            })
            .collect();

        for h in handles {
            h.join().unwrap();
        }

        let recorded = intervals.lock().unwrap();
        assert_eq!(recorded.len(), 4);
        for pair in recorded.windows(2) {
            let prev_end = pair[0].1;
            let next_start = pair[1].0;
            assert!(
                next_start >= prev_end,
                "calls overlapped: next_start={next_start:?}, prev_end={prev_end:?}"
            );
            assert!(
                next_start.duration_since(prev_end) >= Duration::from_millis(4),
                "insufficient pacing between calls: {:?}",
                next_start.duration_since(prev_end)
            );
        }
    }
}
