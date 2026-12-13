//! Running under the Service Control Manager, on `windows-service`.
//!
//! The dispatcher thread calls [`service_main`]; it reports `StartPending`
//! while start-up recovery runs, `Running` once the pipe is open, and
//! `Stopped` only after the host loop has ended the active session. Stop
//! and pre-shutdown are both a [`Command::Stop`] to the host: a change that
//! is running finishes, then its session is rolled back. If the machine
//! goes down before that completes, the next start rolls it back before the
//! pipe opens -- either way no optimization outlives the service.
//!
//! Pre-shutdown rather than shutdown: the SCM waits for a pre-shutdown
//! service to stop (up to its pre-shutdown timeout), while shutdown handlers
//! get a few seconds at most.

use std::ffi::OsString;
use std::sync::OnceLock;
use std::sync::mpsc;
use std::time::Duration;

use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

use crate::daemon::{self, Options};
use zerphyxd::server::Command;

/// The name the installer registers. For a service in its own process the
/// SCM does not check it, so tests can install the binary under another.
pub const SERVICE_NAME: &str = "Zerphyx";

/// Generous: recovery or a rollback may stop and restart services.
const WAIT_HINT: Duration = Duration::from_secs(60);

/// The exit code `sc query` shows when `run` failed.
const FAILED: u32 = 1;

static OPTIONS: OnceLock<Options> = OnceLock::new();

define_windows_service!(ffi_service_main, service_main);

/// Hands the process to the SCM; returns when the service has stopped.
pub fn dispatch(options: Options) -> Result<(), String> {
    OPTIONS
        .set(options)
        .map_err(|_| "the service was dispatched twice".to_owned())?;
    service_dispatcher::start(SERVICE_NAME, ffi_service_main).map_err(|error| {
        format!(
            "not started by the Service Control Manager ({error}); \
             to run in the foreground use --console\n{}",
            daemon::USAGE
        )
    })
}

fn status(state: ServiceState, exit_code: u32) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: if state == ServiceState::Running {
            ServiceControlAccept::STOP | ServiceControlAccept::PRESHUTDOWN
        } else {
            ServiceControlAccept::empty()
        },
        exit_code: if exit_code == 0 {
            ServiceExitCode::NO_ERROR
        } else {
            ServiceExitCode::ServiceSpecific(exit_code)
        },
        checkpoint: 0,
        wait_hint: if matches!(
            state,
            ServiceState::StartPending | ServiceState::StopPending
        ) {
            WAIT_HINT
        } else {
            Duration::ZERO
        },
        process_id: None,
    }
}

fn service_main(_arguments: Vec<OsString>) {
    let Some(options) = OPTIONS.get() else {
        return;
    };
    let (commands, inbox) = mpsc::channel();
    let stopper = commands.clone();
    let handle_cell: std::sync::Arc<OnceLock<service_control_handler::ServiceStatusHandle>> =
        std::sync::Arc::default();

    let handler = {
        let handle_cell = std::sync::Arc::clone(&handle_cell);
        move |control| match control {
            ServiceControl::Stop | ServiceControl::Preshutdown | ServiceControl::Shutdown => {
                if let Some(handle) = handle_cell.get() {
                    let _ = handle.set_service_status(status(ServiceState::StopPending, 0));
                }
                let _ = stopper.send(Command::Stop);
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        }
    };
    // Without a handle nothing can be reported; the SCM times the start out.
    let Ok(handle) = service_control_handler::register(SERVICE_NAME, handler) else {
        return;
    };
    let _ = handle_cell.set(handle);
    let _ = handle.set_service_status(status(ServiceState::StartPending, 0));

    let result = daemon::run(options, commands, &inbox, || {
        let _ = handle.set_service_status(status(ServiceState::Running, 0));
    });
    let exit_code = match result {
        Ok(()) => 0,
        Err(reason) => {
            eprintln!("zerphyxd: {reason}");
            FAILED
        }
    };
    let _ = handle.set_service_status(status(ServiceState::Stopped, exit_code));
}
