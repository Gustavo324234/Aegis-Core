use anyhow::Result;
use std::time::Duration;
use windows_service::{
    define_windows_service,
    service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
};

define_windows_service!(ffi_service_main, service_main);

pub fn run() -> Result<()> {
    service_dispatcher::start("AegisOS", ffi_service_main)
        .map_err(|e| anyhow::anyhow!("SCM dispatcher error: {}", e))
}

/// CORE-326: opportunistic dispatch for legacy service registrations
/// whose ImagePath lacks `--service`. Returns true when the process ran
/// as a Windows service (the dispatcher blocks until service stop);
/// false when not launched by the SCM, in which case the caller should
/// proceed with console mode. Any dispatcher error is treated as "not
/// under the SCM" — the failure mode is identical to the old behavior.
pub fn try_dispatch_legacy() -> bool {
    service_dispatcher::start("AegisOS", ffi_service_main).is_ok()
}

fn service_main(_args: Vec<std::ffi::OsString>) {
    if let Err(e) = run_service() {
        eprintln!("[ERROR] Windows service failed: {}", e);
        std::process::exit(1);
    }
}

fn run_service() -> Result<()> {
    let (shutdown_tx, _) = tokio::sync::watch::channel(false);
    let scm_shutdown_tx = shutdown_tx.clone();
    let event_handler = move |control_event| match control_event {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = scm_shutdown_tx.send(true);
            ServiceControlHandlerResult::NoError
        }
        _ => ServiceControlHandlerResult::NotImplemented,
    };

    let status_handle = service_control_handler::register("AegisOS", event_handler)?;

    status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::StartPending,
        controls_accepted: ServiceControlAccept::empty(),
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::from_secs(30),
        process_id: None,
    })?;

    let rt = tokio::runtime::Runtime::new()?;
    let res = rt.block_on(async {
        status_handle.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: ServiceState::Running,
            controls_accepted: ServiceControlAccept::STOP,
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint: Duration::from_secs(0),
            process_id: None,
        })?;

        crate::run_server_with_shutdown(shutdown_tx).await
    });

    let _ = status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Stopped,
        controls_accepted: ServiceControlAccept::empty(),
        exit_code: ServiceExitCode::Win32(if res.is_ok() { 0 } else { 1 }),
        checkpoint: 0,
        wait_hint: Duration::from_secs(0),
        process_id: None,
    });

    res
}
