//! Platform tier: the service adapters against the real SCM.
//!
//! Port of `tests/platform/test_service_adapter.cpp`.
//!
//! This suite must never stop, start or reconfigure a real service on the
//! developer's machine -- doing that to SysMain or WSearch to prove a test
//! passes is exactly the unasked-for system change the project exists to
//! avoid. So:
//!
//! * By default only read-only paths run (capture, verify, error handling),
//!   against `EventLog`, which every supported Windows has and nothing here
//!   ever writes. Querying a service needs no elevation.
//! * With `--features platform-tests` and an elevated shell, the start-type
//!   path also runs, against a throwaway service this test creates and
//!   deletes. Stopping and starting a real service process stays in the
//!   elevated crash tier on a VM snapshot.

#![cfg(windows)]

use zerphyx_core::{Mutation, MutationAdapter, MutationKind, MutationValue, Privilege};
use zerphyx_platform::service_adapter::SERVICE_DISABLED;
use zerphyx_platform::{PrivilegeAdapter, ServiceRunStateAdapter, ServiceStartTypeAdapter};

/// Present on every supported Windows build, and only ever read here.
const READ_ONLY_SERVICE: &str = "EventLog";
const MISSING_SERVICE: &str = "ZerphyxNoSuchService";

fn start_type(service: &str, after: MutationValue) -> Mutation {
    Mutation::new(MutationKind::ServiceStartType, service, after)
}

fn run_state(service: &str, after: &str) -> Mutation {
    Mutation::new(
        MutationKind::ServiceRunState,
        service,
        MutationValue::from(after),
    )
}

#[test]
fn a_real_services_start_type_can_be_captured() {
    let mut mutation = start_type(READ_ONLY_SERVICE, MutationValue::Dword(SERVICE_DISABLED));

    let result = ServiceStartTypeAdapter.capture(&mut mutation);
    assert!(result.success(), "{result}");
    assert!(mutation.existed_before);

    // Whatever EventLog is set to, it is a documented start type.
    let MutationValue::Dword(captured) = mutation.before else {
        panic!("captured {:?}", mutation.before);
    };
    assert!(captured <= SERVICE_DISABLED, "{captured}");
}

#[test]
fn a_real_services_run_state_can_be_captured() {
    let mut mutation = run_state(READ_ONLY_SERVICE, "stopped");

    let result = ServiceRunStateAdapter.capture(&mut mutation);
    assert!(result.success(), "{result}");
    assert!(mutation.existed_before);
    // EventLog is running on any healthy system.
    assert_eq!(mutation.before, MutationValue::from("running"));
}

#[test]
fn verify_reports_a_mismatch_against_live_state() {
    // Claim EventLog should be stopped. It is not, so verify must say so
    // rather than trusting the intent.
    let result = ServiceRunStateAdapter.verify(&run_state(READ_ONLY_SERVICE, "stopped"));
    assert!(!result.success());
    assert!(result.message().contains("running"), "{result}");

    let result = ServiceRunStateAdapter.verify(&run_state(READ_ONLY_SERVICE, "running"));
    assert!(result.success(), "{result}");
}

#[test]
fn start_type_verify_compares_against_the_live_value() {
    let mut probe = start_type(READ_ONLY_SERVICE, MutationValue::Dword(SERVICE_DISABLED));
    assert!(ServiceStartTypeAdapter.capture(&mut probe).success());
    let MutationValue::Dword(live) = probe.before else {
        panic!("captured {:?}", probe.before);
    };

    // EventLog is never disabled on a working machine.
    assert_ne!(live, SERVICE_DISABLED);
    assert!(!ServiceStartTypeAdapter.verify(&probe).success());
}

#[test]
fn a_nonexistent_service_fails_cleanly_on_every_path() {
    let mut missing = start_type(MISSING_SERVICE, MutationValue::Dword(SERVICE_DISABLED));
    assert!(!ServiceStartTypeAdapter.capture(&mut missing).success());
    assert!(!ServiceStartTypeAdapter.apply(&missing).success());
    assert!(!ServiceStartTypeAdapter.verify(&missing).success());

    let mut missing_state = run_state(MISSING_SERVICE, "stopped");
    assert!(!ServiceRunStateAdapter.capture(&mut missing_state).success());
    assert!(!ServiceRunStateAdapter.apply(&missing_state).success());
    assert!(!ServiceRunStateAdapter.verify(&missing_state).success());
}

#[test]
fn revert_without_a_captured_pre_state_fails_rather_than_guessing() {
    // `before` deliberately absent. Guessing a "sensible" default would
    // silently reconfigure a service to something it never was.
    let no_capture = start_type(READ_ONLY_SERVICE, MutationValue::Dword(SERVICE_DISABLED));
    assert!(!ServiceStartTypeAdapter.revert(&no_capture).success());

    let no_capture_state = run_state(READ_ONLY_SERVICE, "stopped");
    assert!(!ServiceRunStateAdapter.revert(&no_capture_state).success());
}

#[test]
fn malformed_values_are_refused_before_the_service_is_touched() {
    // Only "running" and "stopped" are modelled. Pausing has different
    // restore semantics, and supporting it by accident would produce a
    // mutation that cannot be reverted.
    assert!(
        !ServiceRunStateAdapter
            .apply(&run_state(READ_ONLY_SERVICE, "paused"))
            .success()
    );

    // C++ fell back to SERVICE_DISABLED for a start type it could not read,
    // so a malformed mutation disabled the service.
    for after in [
        MutationValue::Absent,
        MutationValue::from("disabled"),
        MutationValue::Dword(0), // boot start: drivers only
        MutationValue::Dword(9),
    ] {
        let result = ServiceStartTypeAdapter.apply(&start_type(READ_ONLY_SERVICE, after.clone()));
        assert!(!result.success(), "{after:?} was accepted");
    }
}

#[test]
fn elevation_is_detectable() {
    // The value depends on how the suite was launched, so it is not asserted.
    // What matters is that the token can be read, and read consistently: the
    // elevated tier gates on it. Unelevated, service apply/revert coverage
    // needs `--features platform-tests` in an elevated shell.
    let elevated = PrivilegeAdapter.is_elevated();
    assert_eq!(PrivilegeAdapter.is_elevated(), elevated);
}

/// Mutating coverage, against a service that exists only for this test.
#[cfg(feature = "platform-tests")]
// Setup helpers sit outside `#[test]` functions; a failed setup aborts.
#[allow(clippy::unwrap_used)]
mod elevated {
    use windows::Win32::System::Services::{
        CloseServiceHandle, CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW, SC_HANDLE,
        SC_MANAGER_CREATE_SERVICE, SERVICE_DEMAND_START, SERVICE_ERROR_IGNORE,
        SERVICE_WIN32_OWN_PROCESS,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use zerphyx_platform::service_adapter::SERVICE_DEMAND_START as DEMAND;

    /// Creates a demand-start service that is never started, and deletes it
    /// on drop. Its binary is never run, so it changes nothing else.
    ///
    /// Each test gets its own name: the tests run in parallel, and with a
    /// shared name one test's setup would delete the service another test is
    /// still using.
    struct ThrowawayService {
        name: String,
    }

    fn close(handle: SC_HANDLE) {
        // SAFETY: `handle` is a live SCM or service handle, closed once.
        let _ = unsafe { CloseServiceHandle(handle) };
    }

    impl ThrowawayService {
        fn create() -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "ZerphyxPlatformTestSvc-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            );
            remove(&name);
            // SAFETY: local SCM; the handles are closed below.
            let manager = unsafe {
                OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CREATE_SERVICE)
            }
            .unwrap();
            let wide = HSTRING::from(name.as_str());
            // SAFETY: every string is NUL-terminated and outlives the call.
            let service = unsafe {
                CreateServiceW(
                    manager,
                    &wide,
                    &wide,
                    0x000F_01FF, // SERVICE_ALL_ACCESS
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_DEMAND_START,
                    SERVICE_ERROR_IGNORE,
                    w!(r"C:\Windows\System32\cmd.exe"),
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                )
            }
            .unwrap();
            close(service);
            close(manager);
            Self { name }
        }
    }

    /// Deletes the service `name`. Failure means there was nothing to remove.
    fn remove(name: &str) {
        // SAFETY: local SCM; handles are closed below.
        let Ok(manager) = (unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), 0xF003F) })
        else {
            return;
        };
        let name = HSTRING::from(name);
        // SAFETY: `name` outlives the call; DELETE access is 0x10000.
        if let Ok(service) = unsafe { OpenServiceW(manager, &name, 0x0001_0000) } {
            // SAFETY: `service` was opened with DELETE access.
            let _ = unsafe { DeleteService(service) };
            close(service);
        }
        close(manager);
    }

    /// Asserts success, showing the adapter's message when it fails --
    /// these tests only run on the CI runner, so the log is all there is.
    fn succeeds(result: zerphyx_core::ActionResult) {
        assert!(result.success(), "{result}");
    }

    impl Drop for ThrowawayService {
        fn drop(&mut self) {
            remove(&self.name);
        }
    }

    #[test]
    fn the_start_type_is_disabled_verified_and_restored() {
        assert!(
            PrivilegeAdapter.is_elevated(),
            "platform-tests needs an elevated shell"
        );
        let service = ThrowawayService::create();
        let mut adapter = ServiceStartTypeAdapter;

        let mut mutation = start_type(&service.name, MutationValue::Dword(SERVICE_DISABLED));
        succeeds(adapter.capture(&mut mutation));
        assert_eq!(mutation.before, MutationValue::Dword(DEMAND));

        succeeds(adapter.apply(&mutation));
        succeeds(adapter.verify(&mutation));

        succeeds(adapter.revert(&mutation));
        let mut recheck = start_type(&service.name, MutationValue::Dword(DEMAND));
        succeeds(adapter.capture(&mut recheck));
        assert_eq!(recheck.before, MutationValue::Dword(DEMAND));
    }

    #[test]
    fn stopping_a_stopped_service_is_a_clean_noop() {
        assert!(
            PrivilegeAdapter.is_elevated(),
            "platform-tests needs an elevated shell"
        );
        let service = ThrowawayService::create();
        let mut adapter = ServiceRunStateAdapter;

        let mut mutation = run_state(&service.name, "stopped");
        succeeds(adapter.capture(&mut mutation));
        assert_eq!(mutation.before, MutationValue::from("stopped"));

        let applied = adapter.apply(&mutation);
        assert!(applied.success(), "{applied}");
        assert_eq!(applied.new_value(), Some("noop"));
        succeeds(adapter.verify(&mutation));
        succeeds(adapter.revert(&mutation));
    }
}
