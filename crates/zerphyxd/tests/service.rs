//! `zerphyxd` installed and run by the Service Control Manager, real
//! adapters, real journal: start, a session through the pipe, then an SCM
//! stop -- which must roll the session back before the service reports
//! `Stopped`, so the next start finds nothing to end. Mutating and elevated,
//! so behind `--features platform-tests`; CI runs it on its disposable
//! runner.

#![cfg(all(windows, feature = "platform-tests"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows_service::service::{
    ServiceAccess, ServiceErrorControl, ServiceExitCode, ServiceInfo, ServiceStartType,
    ServiceState, ServiceType,
};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use zerphyx_ipc::{Request, Response};

mod common;
use common::{
    TempDir, activate, active_scheme, assert_elevated, baseline_scheme, high_performance, policy,
};

const ZERPHYXD: &str = env!("CARGO_BIN_EXE_zerphyxd");
const TIMEOUT: Duration = Duration::from_secs(30);

/// The binary registered under a throwaway name, as LocalSystem, pointed at
/// a test journal, pipe and log. Stopped and deleted on drop.
struct Installed {
    service: windows_service::service::Service,
    pipe: String,
    log: PathBuf,
}

impl Installed {
    fn install(name: &str, journal: &Path, pipe: &str, log: &Path) -> Self {
        let manager = ServiceManager::local_computer(
            None::<&str>,
            ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
        )
        .unwrap();
        // A leftover from an aborted run would make create fail.
        if let Ok(old) = manager.open_service(name, ServiceAccess::all()) {
            let _ = old.stop();
            let _ = old.delete();
            drop(old);
            std::thread::sleep(Duration::from_secs(1));
        }
        let info = ServiceInfo {
            name: OsString::from(name),
            display_name: OsString::from(format!("{name} (zerphyxd test)")),
            service_type: ServiceType::OWN_PROCESS,
            start_type: ServiceStartType::OnDemand,
            error_control: ServiceErrorControl::Normal,
            executable_path: PathBuf::from(ZERPHYXD),
            launch_arguments: vec![
                "--policy".into(),
                policy().into_os_string(),
                "--journal".into(),
                journal.as_os_str().to_owned(),
                // The test binaries are not signed.
                "--allow-unsigned-clients".into(),
                "--pipe".into(),
                pipe.into(),
                "--log".into(),
                log.as_os_str().to_owned(),
            ],
            dependencies: Vec::new(),
            account_name: None, // LocalSystem
            account_password: None,
        };
        let service = manager
            .create_service(
                &info,
                ServiceAccess::START
                    | ServiceAccess::STOP
                    | ServiceAccess::QUERY_STATUS
                    | ServiceAccess::DELETE,
            )
            .unwrap();
        Self {
            service,
            pipe: pipe.to_owned(),
            log: log.to_owned(),
        }
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn wait_for(&self, state: ServiceState) -> windows_service::service::ServiceStatus {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let status = self.service.query_status().unwrap();
            if status.current_state == state {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "service never reached {state:?} (is {:?}); log:\n{}",
                status.current_state,
                self.log()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// `Running` is reported once the pipe is open, after recovery.
    fn start(&self) {
        self.service.start::<&str>(&[]).unwrap();
        self.wait_for(ServiceState::Running);
        assert!(
            zerphyx_ipc::client::connect(&self.pipe, Duration::ZERO).is_ok(),
            "Running, but the pipe is not open; log:\n{}",
            self.log()
        );
    }

    fn stop(&self) -> ServiceExitCode {
        self.service.stop().unwrap();
        self.wait_for(ServiceState::Stopped).exit_code
    }

    fn client(&self) -> zerphyx_ipc::Client<std::fs::File> {
        zerphyx_ipc::client::connect(&self.pipe, TIMEOUT).unwrap()
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        if let Ok(status) = self.service.query_status()
            && status.current_state != ServiceState::Stopped
        {
            let _ = self.service.stop();
            let deadline = Instant::now() + TIMEOUT;
            while Instant::now() < deadline
                && self
                    .service
                    .query_status()
                    .is_ok_and(|s| s.current_state != ServiceState::Stopped)
            {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        let _ = self.service.delete();
    }
}

#[test]
fn an_scm_stop_ends_the_active_session_before_the_service_stops() {
    assert_elevated();
    let baseline = baseline_scheme();

    let dir = TempDir::new("service");
    let journal = dir.0.join("journal");
    std::fs::create_dir_all(&journal).unwrap();
    let name = format!("ZerphyxdTest{}", std::process::id());
    let pipe = format!(r"\\.\pipe\zerphyxd-service-{}", std::process::id());
    let service = Installed::install(&name, &journal, &pipe, &dir.0.join("zerphyxd.log"));

    service.start();
    activate(&mut service.client());
    assert_eq!(active_scheme().to_ascii_lowercase(), high_performance());

    // The SCM stop: the session is rolled back before `Stopped` is reported.
    assert_eq!(
        service.stop(),
        ServiceExitCode::NO_ERROR,
        "log:\n{}",
        service.log()
    );
    assert_eq!(
        active_scheme(),
        baseline,
        "the optimization outlived the service; log:\n{}",
        service.log()
    );

    // And it was closed in the journal by the stop, not left for start-up
    // recovery: the next start finds nothing.
    service.start();
    let log = service.log();
    assert!(
        log.contains("start-up: 0 crashed and 0 active session(s) found"),
        "the second start found something to undo; log:\n{log}"
    );
    let Response::Status(status) = service.client().call(Request::GetStatus).unwrap() else {
        panic!("no status");
    };
    assert_eq!(status.state, zerphyx_ipc::ServiceState::Idle);
    assert_eq!(service.stop(), ServiceExitCode::NO_ERROR, "log:\n{log}");
}
