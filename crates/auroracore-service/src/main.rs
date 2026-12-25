use auroracore_hw::backend::AuroraHardware;
use auroracore_hw::nvml::NvmlProbe;
use auroracore_hw::wmi::ComWmiTransport;
use auroracore_ipc::config::AuroraConfig;
use auroracore_ipc::pipe::{PipeServer, PIPE_NAME};
use auroracore_service::coordinator::{resolve_config_path, ServiceCoordinator};
use auroracore_service::power::{is_currently_on_ac, PowerMonitor};
use auroracore_service::process_watch::scan_running_exes;
use std::ffi::OsString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use windows::Win32::Foundation::{BOOL, FALSE, TRUE};
use windows::Win32::System::Console::{
    SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_C_EVENT,
};
use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

const SERVICE_NAME: &str = "AuroraCoreService";
const SERVICE_TYPE: ServiceType = ServiceType::OWN_PROCESS;
const TICK_INTERVAL: Duration = Duration::from_millis(1500);

static CONSOLE_SHUTDOWN: OnceLock<Arc<AtomicBool>> = OnceLock::new();

define_windows_service!(ffi_service_main, service_main);

unsafe extern "system" fn console_ctrl_handler(ctrl_type: u32) -> BOOL {
    match ctrl_type {
        CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT => {
            if let Some(flag) = CONSOLE_SHUTDOWN.get() {
                flag.store(true, Ordering::SeqCst);
            }
            TRUE
        }
        _ => FALSE,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|arg| arg == "--console") {
        let shutdown = Arc::new(AtomicBool::new(false));
        let _ = CONSOLE_SHUTDOWN.set(Arc::clone(&shutdown));
        unsafe {
            let _ = SetConsoleCtrlHandler(Some(console_ctrl_handler), TRUE);
        }
        run_service(shutdown, |state| {
            eprintln!("[auroracore-service] state -> {state:?}");
        })?;
        return Ok(());
    }

    service_dispatcher::start(SERVICE_NAME, ffi_service_main)?;
    Ok(())
}

fn service_main(_arguments: Vec<OsString>) {
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_for_handler = Arc::clone(&shutdown);

    let status_handle = match service_control_handler::register(
        SERVICE_NAME,
        move |control_event| match control_event {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                shutdown_for_handler.store(true, Ordering::SeqCst);
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        },
    ) {
        Ok(h) => h,
        Err(_) => return,
    };

    let set_status = |current_state: ServiceState, exit_code: ServiceExitCode, wait_hint: Duration| {
        let controls_accepted = if current_state == ServiceState::Running {
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
        } else {
            ServiceControlAccept::empty()
        };
        let _ = status_handle.set_service_status(ServiceStatus {
            service_type: SERVICE_TYPE,
            current_state,
            controls_accepted,
            exit_code,
            checkpoint: 0,
            wait_hint,
            process_id: None,
        });
    };

    set_status(
        ServiceState::StartPending,
        ServiceExitCode::Win32(0),
        Duration::from_secs(10),
    );

    let exit_code = match run_service(shutdown, |state| {
        set_status(state, ServiceExitCode::Win32(0), Duration::ZERO);
    }) {
        Ok(()) => ServiceExitCode::Win32(0),
        Err(_) => ServiceExitCode::Win32(1),
    };

    set_status(ServiceState::Stopped, exit_code, Duration::ZERO);
}

fn run_service<F>(shutdown: Arc<AtomicBool>, report_state: F) -> Result<(), String>
where
    F: Fn(ServiceState),
{
    let config_path = resolve_config_path();
    let config = AuroraConfig::load_or_default(&config_path).map_err(|e| e.to_string())?;
    let transport = ComWmiTransport::new().map_err(|e| e.to_string())?;
    let hardware =
        AuroraHardware::new_with_transport(transport, NvmlProbe::load()).map_err(|e| e.to_string())?;
    let coordinator = Arc::new(ServiceCoordinator::new(
        hardware,
        config,
        config_path,
        is_currently_on_ac(),
    ));
    coordinator.apply_initial_config();

    let _power_monitor = PowerMonitor::register(Arc::clone(&coordinator))?;
    let mut pipe_server = PipeServer::bind(PIPE_NAME).map_err(|e| e.to_string())?;

    let ipc_coord = Arc::clone(&coordinator);
    let ipc_shutdown = Arc::clone(&shutdown);
    let ipc_thread = std::thread::spawn(move || {
        while !ipc_shutdown.load(Ordering::SeqCst) {
            if pipe_server
                .accept_and_serve(|req| ipc_coord.handle_request(req))
                .is_err()
            {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    });

    report_state(ServiceState::Running);

    while !shutdown.load(Ordering::SeqCst) {
        let exes = scan_running_exes();
        coordinator.tick(&exes);
        std::thread::sleep(TICK_INTERVAL);
    }

    coordinator.shutdown();
    drop(ipc_thread);
    Ok(())
}
