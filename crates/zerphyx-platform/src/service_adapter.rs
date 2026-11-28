//! Windows service mutations, through the Service Control Manager.
//!
//! v1 ran `sc.exe` and matched English words in its output, which fails on
//! any non-English Windows. The SCM API returns numbers.
//!
//! Two adapters because they are two mutation kinds:
//!
//! * [`ServiceStartTypeAdapter`] -- what the service does at next boot
//! * [`ServiceRunStateAdapter`] -- whether it is running right now
//!
//! Changing only the start type leaves a running service running, so the
//! optimization would do nothing until reboot; changing only the run state
//! lets Windows start it again. Journaling them separately is what lets each
//! be reverted on its own.
//!
//! Built on the `windows` crate's SCM bindings rather than `windows-service`:
//! the latter's `change_config` writes a whole service configuration, while
//! this adapter must change the start type and nothing else -- a field the
//! journal never captured is a field rollback cannot restore.
//!
//! Applying or reverting needs administrator rights (the service host runs
//! as LocalSystem); capture and verify only query, and work unelevated.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_NOT_ACTIVE,
};
use windows::Win32::System::Services::{
    ChangeServiceConfigW, CloseServiceHandle, ControlService, ENUM_SERVICE_TYPE, OpenSCManagerW,
    OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW, QueryServiceStatusEx, SC_HANDLE,
    SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_CHANGE_CONFIG, SERVICE_CONTROL_STOP,
    SERVICE_ERROR, SERVICE_NO_CHANGE, SERVICE_PAUSED, SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS,
    SERVICE_RUNNING, SERVICE_START, SERVICE_START_PENDING, SERVICE_START_TYPE, SERVICE_STATUS,
    SERVICE_STATUS_PROCESS, SERVICE_STOP, SERVICE_STOP_PENDING, SERVICE_STOPPED, StartServiceW,
};
use windows::core::{HSTRING, PCWSTR};
use zerphyx_core::{ActionResult, Mutation, MutationAdapter, MutationKind, MutationValue};

use crate::win32_util::windows_error_text;

/// `SERVICE_AUTO_START`.
pub const SERVICE_AUTO_START: u32 = 2;
/// `SERVICE_DEMAND_START`.
pub const SERVICE_DEMAND_START: u32 = 3;
/// `SERVICE_DISABLED`.
pub const SERVICE_DISABLED: u32 = 4;

/// Start types a mutation may write, or a journal may restore. Boot and
/// system start (0 and 1) belong to drivers; the policy never targets one,
/// and writing them to a user-mode service would leave it unable to start.
const WRITABLE_START_TYPES: [u32; 3] = [SERVICE_AUTO_START, SERVICE_DEMAND_START, SERVICE_DISABLED];

/// Run states the adapter models. Pausing is a different operation with
/// different restore semantics; pretending to support it would produce a
/// mutation that cannot be reverted.
const RUNNING: &str = "running";
const STOPPED: &str = "stopped";

/// A service can take a while to stop. Bounded, so a wedged service surfaces
/// as a failure the user sees instead of a transaction that never ends.
const STATE_CHANGE_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_millis(200);

/// An SCM or service handle, closed on drop.
#[derive(Debug)]
struct ScHandle(SC_HANDLE);

impl Drop for ScHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenSCManagerW / OpenServiceW, is owned
        // by this value and is closed exactly once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

/// Opens `name` with `access`. The SCM handle is only needed to open the
/// service and is closed on return; the service handle stays valid.
fn open_service(name: &str, access: u32) -> Result<ScHandle, String> {
    if name.is_empty() || name.contains('\0') {
        return Err(format!("{name:?} is not a service name"));
    }

    // SAFETY: null machine and database names select the local active SCM
    // database. The returned handle is owned by `ScHandle`.
    let manager = ScHandle(
        unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
            .map_err(|error| format!("OpenSCManager failed: {}", windows_error_text(&error)))?,
    );

    let wide = HSTRING::from(name);
    // SAFETY: `manager.0` is a live SCM handle and `wide` is a NUL-terminated
    // UTF-16 string that outlives the call. The returned handle is owned by
    // `ScHandle`.
    let service = unsafe { OpenServiceW(manager.0, &wide, access) }.map_err(|error| {
        format!(
            "OpenService failed for '{name}': {}",
            windows_error_text(&error)
        )
    })?;
    Ok(ScHandle(service))
}

fn current_state(service: &ScHandle) -> Result<u32, String> {
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0_u32;
    // SAFETY: the buffer is exactly one SERVICE_STATUS_PROCESS, which is what
    // SC_STATUS_PROCESS_INFO writes; `needed` is a valid out-pointer.
    let buffer = unsafe {
        std::slice::from_raw_parts_mut(
            (&raw mut status).cast::<u8>(),
            size_of::<SERVICE_STATUS_PROCESS>(),
        )
    };
    // SAFETY: `service.0` is a live handle opened with SERVICE_QUERY_STATUS
    // and `buffer` is writable for its whole length.
    unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            Some(buffer),
            &raw mut needed,
        )
    }
    .map_err(|error| {
        format!(
            "QueryServiceStatusEx failed: {}",
            windows_error_text(&error)
        )
    })?;
    Ok(status.dwCurrentState.0)
}

fn state_name(state: u32) -> &'static str {
    match state {
        s if s == SERVICE_STOPPED.0 => "stopped",
        s if s == SERVICE_RUNNING.0 => "running",
        s if s == SERVICE_PAUSED.0 => "paused",
        s if s == SERVICE_START_PENDING.0 => "start_pending",
        s if s == SERVICE_STOP_PENDING.0 => "stop_pending",
        _ => "unknown",
    }
}

/// Polls until the service reaches `wanted`, fails to report, or the timeout
/// expires.
fn wait_for_state(service: &ScHandle, wanted: u32) -> Result<(), String> {
    let deadline = Instant::now() + STATE_CHANGE_TIMEOUT;
    loop {
        let state = current_state(service)?;
        if state == wanted {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "still {} after {}s, expected {}",
                state_name(state),
                STATE_CHANGE_TIMEOUT.as_secs(),
                state_name(wanted)
            ));
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

fn query_start_type(service: &ScHandle) -> Result<u32, String> {
    let mut needed = 0_u32;
    // SAFETY: a null buffer with size 0 asks only for the required size,
    // written to `needed`.
    let probe = unsafe { QueryServiceConfigW(service.0, None, 0, &raw mut needed) };
    match probe {
        Err(error) if error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {}
        Err(error) => {
            return Err(format!(
                "QueryServiceConfig failed: {}",
                windows_error_text(&error)
            ));
        }
        Ok(()) => return Err("QueryServiceConfig reported an empty configuration".to_owned()),
    }

    // u64 storage keeps the buffer aligned for QUERY_SERVICE_CONFIGW, whose
    // fields include pointers.
    let words = (needed as usize).div_ceil(size_of::<u64>()).max(1);
    let mut buffer = vec![0_u64; words];
    let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    let size = u32::try_from(words * size_of::<u64>()).unwrap_or(u32::MAX);
    // SAFETY: `config` points at `size` writable, 8-byte-aligned bytes, at
    // least the `needed` the probe asked for.
    unsafe { QueryServiceConfigW(service.0, Some(config), size, &raw mut needed) }
        .map_err(|error| format!("QueryServiceConfig failed: {}", windows_error_text(&error)))?;
    // SAFETY: the call succeeded, so the buffer starts with an initialized
    // QUERY_SERVICE_CONFIGW; only a plain integer field is read.
    Ok(unsafe { (*config).dwStartType.0 })
}

fn set_start_type(service: &ScHandle, start_type: u32) -> Result<(), String> {
    // SAFETY: `service.0` is a live handle opened with SERVICE_CHANGE_CONFIG.
    // SERVICE_NO_CHANGE and null pointers leave every other field untouched.
    unsafe {
        ChangeServiceConfigW(
            service.0,
            ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
            SERVICE_START_TYPE(start_type),
            SERVICE_ERROR(SERVICE_NO_CHANGE),
            PCWSTR::null(),
            PCWSTR::null(),
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
    }
    .map_err(|error| format!("ChangeServiceConfig failed: {}", windows_error_text(&error)))
}

fn wanted_start_type(mutation: &Mutation) -> Result<u32, String> {
    match mutation.after {
        // The C++ adapter fell back to SERVICE_DISABLED for any other value:
        // a malformed mutation would have disabled the service.
        MutationValue::Dword(start) if WRITABLE_START_TYPES.contains(&start) => Ok(start),
        MutationValue::Dword(start) => Err(format!("start type {start} is not writable")),
        _ => Err("mutation carries no start type".to_owned()),
    }
}

/// Executes [`MutationKind::ServiceStartType`]. Values are the SCM start
/// type numbers (`SERVICE_DISABLED` == 4).
#[derive(Debug, Default)]
pub struct ServiceStartTypeAdapter;

impl MutationAdapter for ServiceStartTypeAdapter {
    fn kind(&self) -> MutationKind {
        MutationKind::ServiceStartType
    }

    fn capture(&mut self, mutation: &mut Mutation) -> ActionResult {
        let captured = open_service(&mutation.target, SERVICE_QUERY_CONFIG)
            .and_then(|service| query_start_type(&service));
        match captured {
            Ok(start_type) => {
                mutation.before = MutationValue::Dword(start_type);
                mutation.existed_before = true; // a registered service always has one
                ActionResult::ok(
                    "service_capture",
                    format!("{} start type is {start_type}", mutation.target),
                )
                .with_original(start_type.to_string())
            }
            Err(reason) => ActionResult::fail("service_capture", reason),
        }
    }

    fn apply(&mut self, mutation: &Mutation) -> ActionResult {
        let applied = wanted_start_type(mutation).and_then(|wanted| {
            let service = open_service(&mutation.target, SERVICE_CHANGE_CONFIG)?;
            set_start_type(&service, wanted)?;
            Ok(wanted)
        });
        match applied {
            Ok(wanted) => ActionResult::ok(
                "service_apply",
                format!("{} start type set to {wanted}", mutation.target),
            )
            .with_new(wanted.to_string()),
            Err(reason) => {
                ActionResult::fail("service_apply", format!("'{}': {reason}", mutation.target))
            }
        }
    }

    fn verify(&mut self, mutation: &Mutation) -> ActionResult {
        let checked = wanted_start_type(mutation).and_then(|wanted| {
            let service = open_service(&mutation.target, SERVICE_QUERY_CONFIG)?;
            Ok((wanted, query_start_type(&service)?))
        });
        match checked {
            Ok((wanted, actual)) if wanted == actual => ActionResult::ok(
                "service_verify",
                format!("{} start type confirmed", mutation.target),
            ),
            Ok((wanted, actual)) => ActionResult::fail(
                "service_verify",
                format!(
                    "{} start type is {actual}, expected {wanted}",
                    mutation.target
                ),
            ),
            Err(reason) => ActionResult::fail("service_verify", reason),
        }
    }

    fn revert(&mut self, mutation: &Mutation) -> ActionResult {
        // No captured value means no known original. Guessing a "sensible"
        // default would reconfigure the service to something it never was.
        let MutationValue::Dword(previous) = mutation.before else {
            return ActionResult::fail(
                "service_revert",
                format!("no captured start type for '{}'", mutation.target),
            );
        };

        let restore = Mutation {
            after: MutationValue::Dword(previous),
            ..mutation.clone()
        };
        let result = self.apply(&restore);
        if !result.success() {
            return ActionResult::fail(
                "service_revert",
                format!(
                    "could not restore start type for '{}': {}",
                    mutation.target,
                    result.message()
                ),
            );
        }
        ActionResult::ok(
            "service_revert",
            format!("{} start type restored to {previous}", mutation.target),
        )
    }
}

fn wanted_run_state(value: &MutationValue) -> Result<&'static str, String> {
    match value {
        MutationValue::Str(state) if state == RUNNING => Ok(RUNNING),
        MutationValue::Str(state) if state == STOPPED => Ok(STOPPED),
        MutationValue::Str(state) => Err(format!("unknown run state '{state}'")),
        _ => Err("no target run state".to_owned()),
    }
}

/// Executes [`MutationKind::ServiceRunState`]. Values are `"running"` or
/// `"stopped"`.
#[derive(Debug, Default)]
pub struct ServiceRunStateAdapter;

impl ServiceRunStateAdapter {
    fn stop(name: &str, service: &ScHandle) -> ActionResult {
        if current_state(service).is_ok_and(|state| state == SERVICE_STOPPED.0) {
            return ActionResult::ok("service_state_apply", format!("{name} was already stopped"))
                .with_new("noop");
        }

        let mut status = SERVICE_STATUS::default();
        // SAFETY: `service.0` is a live handle opened with SERVICE_STOP and
        // `status` is a valid, writable SERVICE_STATUS.
        let stopped = unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &raw mut status) };
        match stopped {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_SERVICE_NOT_ACTIVE.to_hresult() => {
                return ActionResult::ok(
                    "service_state_apply",
                    format!("{name} was already stopped"),
                )
                .with_new("noop");
            }
            Err(error) => {
                return ActionResult::fail(
                    "service_state_apply",
                    format!("could not stop '{name}': {}", windows_error_text(&error)),
                );
            }
        }

        match wait_for_state(service, SERVICE_STOPPED.0) {
            Ok(()) => {
                ActionResult::ok("service_state_apply", format!("{name} stopped")).with_new(STOPPED)
            }
            Err(reason) => ActionResult::fail(
                "service_state_apply",
                format!("{name} did not stop: {reason}"),
            ),
        }
    }

    fn start(name: &str, service: &ScHandle) -> ActionResult {
        if current_state(service).is_ok_and(|state| state == SERVICE_RUNNING.0) {
            return ActionResult::ok("service_state_apply", format!("{name} was already running"))
                .with_new("noop");
        }

        // SAFETY: `service.0` is a live handle opened with SERVICE_START; no
        // arguments are passed.
        let started = unsafe { StartServiceW(service.0, None) };
        if let Err(error) = started
            && error.code() != ERROR_SERVICE_ALREADY_RUNNING.to_hresult()
        {
            return ActionResult::fail(
                "service_state_apply",
                format!("could not start '{name}': {}", windows_error_text(&error)),
            );
        }

        match wait_for_state(service, SERVICE_RUNNING.0) {
            Ok(()) => {
                ActionResult::ok("service_state_apply", format!("{name} started")).with_new(RUNNING)
            }
            Err(reason) => ActionResult::fail(
                "service_state_apply",
                format!("{name} did not start: {reason}"),
            ),
        }
    }
}

impl MutationAdapter for ServiceRunStateAdapter {
    fn kind(&self) -> MutationKind {
        MutationKind::ServiceRunState
    }

    fn capture(&mut self, mutation: &mut Mutation) -> ActionResult {
        let captured = open_service(&mutation.target, SERVICE_QUERY_STATUS)
            .and_then(|service| current_state(&service));
        match captured {
            Ok(state) => {
                // Anything that is not running is recorded as stopped: a
                // service caught mid-start is restored to "running" by
                // nothing, and one caught mid-stop is meant to end stopped.
                let recorded = if state == SERVICE_RUNNING.0 {
                    RUNNING
                } else {
                    STOPPED
                };
                mutation.before = MutationValue::from(recorded);
                mutation.existed_before = true;
                ActionResult::ok(
                    "service_state_capture",
                    format!("{} is {}", mutation.target, state_name(state)),
                )
                .with_original(recorded)
            }
            Err(reason) => ActionResult::fail("service_state_capture", reason),
        }
    }

    fn apply(&mut self, mutation: &Mutation) -> ActionResult {
        let wanted = match wanted_run_state(&mutation.after) {
            Ok(wanted) => wanted,
            Err(reason) => return ActionResult::fail("service_state_apply", reason),
        };
        let access = SERVICE_QUERY_STATUS | SERVICE_STOP | SERVICE_START;
        let service = match open_service(&mutation.target, access) {
            Ok(service) => service,
            Err(reason) => return ActionResult::fail("service_state_apply", reason),
        };
        if wanted == STOPPED {
            Self::stop(&mutation.target, &service)
        } else {
            Self::start(&mutation.target, &service)
        }
    }

    fn verify(&mut self, mutation: &Mutation) -> ActionResult {
        let checked = wanted_run_state(&mutation.after).and_then(|wanted| {
            let service = open_service(&mutation.target, SERVICE_QUERY_STATUS)?;
            Ok((wanted, current_state(&service)?))
        });
        match checked {
            Ok((wanted, state))
                if (wanted == STOPPED && state == SERVICE_STOPPED.0)
                    || (wanted == RUNNING && state == SERVICE_RUNNING.0) =>
            {
                ActionResult::ok(
                    "service_state_verify",
                    format!("{} run state confirmed", mutation.target),
                )
            }
            Ok((wanted, state)) => ActionResult::fail(
                "service_state_verify",
                format!(
                    "{} is {}, expected {wanted}",
                    mutation.target,
                    state_name(state)
                ),
            ),
            Err(reason) => ActionResult::fail("service_state_verify", reason),
        }
    }

    fn revert(&mut self, mutation: &Mutation) -> ActionResult {
        let previous = match wanted_run_state(&mutation.before) {
            Ok(previous) => previous,
            Err(_) => {
                return ActionResult::fail(
                    "service_state_revert",
                    format!("no captured run state for '{}'", mutation.target),
                );
            }
        };

        let restore = Mutation {
            after: MutationValue::from(previous),
            ..mutation.clone()
        };
        let result = self.apply(&restore);
        if !result.success() {
            return ActionResult::fail(
                "service_state_revert",
                format!(
                    "could not restore run state for '{}': {}",
                    mutation.target,
                    result.message()
                ),
            );
        }
        ActionResult::ok(
            "service_state_revert",
            format!("{} run state restored to {previous}", mutation.target),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_documented_user_mode_start_types_are_writable() {
        let with = |after| Mutation::new(MutationKind::ServiceStartType, "Svc", after);
        assert_eq!(wanted_start_type(&with(MutationValue::Dword(4))), Ok(4));
        assert_eq!(wanted_start_type(&with(MutationValue::Dword(2))), Ok(2));
        for bad in [0, 1, 5, u32::MAX] {
            assert!(wanted_start_type(&with(MutationValue::Dword(bad))).is_err());
        }
        // C++ turned these into "disabled".
        assert!(wanted_start_type(&with(MutationValue::Absent)).is_err());
        assert!(wanted_start_type(&with(MutationValue::from("disabled"))).is_err());
    }

    #[test]
    fn only_running_and_stopped_are_modelled() {
        assert_eq!(
            wanted_run_state(&MutationValue::from("stopped")),
            Ok(STOPPED)
        );
        assert_eq!(
            wanted_run_state(&MutationValue::from("running")),
            Ok(RUNNING)
        );
        assert!(wanted_run_state(&MutationValue::from("paused")).is_err());
        assert!(wanted_run_state(&MutationValue::from("Stopped")).is_err());
        assert!(wanted_run_state(&MutationValue::Dword(1)).is_err());
    }

    #[test]
    fn names_that_cannot_be_services_are_refused_before_the_scm() {
        assert!(open_service("", SERVICE_QUERY_STATUS).is_err());
        assert!(open_service("Event\0Log", SERVICE_QUERY_STATUS).is_err());
    }
}
