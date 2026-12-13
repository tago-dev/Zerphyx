//! The R3 exit criterion as it will ship: the real `zerphyx-cli` against
//! `zerphyxd` installed and started by the Service Control Manager, as
//! LocalSystem. The default server check (the SCM's PID for the service)
//! must pass, `activate standard` must change the machine and `deactivate`
//! undo it; once the service is stopped, a squatter on its pipe must be
//! refused. Creates and deletes a throwaway service, changes the power
//! scheme: behind `--features platform-tests`, elevated CI runner only,
//! after `cargo build -p zerphyxd`.

#![cfg(all(windows, feature = "platform-tests"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use windows_service::service::{
    ServiceAccess, ServiceErrorControl, ServiceInfo, ServiceStartType, ServiceState, ServiceType,
};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use zerphyx_core::Privilege;
use zerphyx_platform::{PipeListener, PipeSecurity, PowerAdapter, PrivilegeAdapter};

const CLI: &str = env!("CARGO_BIN_EXE_zerphyx-cli");
const TIMEOUT: Duration = Duration::from_secs(30);

fn policy() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../policy/policy.toml")
}

fn zerphyxd() -> PathBuf {
    let path = Path::new(CLI).with_file_name("zerphyxd.exe");
    assert!(
        path.is_file(),
        "{} is missing: run `cargo build -p zerphyxd` first",
        path.display()
    );
    path
}

/// zerphyxd registered under a throwaway name, as LocalSystem, pointed at
/// a test journal, pipe and log. Stopped and deleted on drop.
struct Installed {
    service: windows_service::service::Service,
    log: PathBuf,
}

impl Installed {
    fn install(name: &str, journal: &Path, pipe: &str, log: &Path) -> Self {
        let manager = ServiceManager::local_computer(
            None::<&str>,
            ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
        )
        .unwrap();
        if let Ok(old) = manager.open_service(name, ServiceAccess::all()) {
            let _ = old.stop();
            let _ = old.delete();
            drop(old);
            std::thread::sleep(Duration::from_secs(1));
        }
        let info = ServiceInfo {
            name: OsString::from(name),
            display_name: OsString::from(format!("{name} (zerphyx-cli test)")),
            service_type: ServiceType::OWN_PROCESS,
            start_type: ServiceStartType::OnDemand,
            error_control: ServiceErrorControl::Normal,
            executable_path: zerphyxd(),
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
            log: log.to_owned(),
        }
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn wait_for(&self, state: ServiceState) {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let status = self.service.query_status().unwrap();
            if status.current_state == state {
                return;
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
}

impl Drop for Installed {
    fn drop(&mut self) {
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
        let _ = self.service.delete();
    }
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn cli(service: &str, pipe: &str, args: &[&str]) -> Run {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(CLI)
        .args(["--service", service, "--pipe", pipe, "--timeout", "20"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    Run {
        code: status.code(),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    }
}

fn high_performance() -> String {
    let text = std::fs::read_to_string(policy()).unwrap();
    let table = zerphyx_platform::parse_policy(&text).unwrap();
    table.power_plan_high_performance().to_ascii_lowercase()
}

fn scheme() -> String {
    PowerAdapter::active_scheme_guid()
        .unwrap()
        .to_ascii_lowercase()
}

#[test]
fn activate_runs_through_the_installed_service_and_a_squatter_is_refused() {
    assert!(
        PrivilegeAdapter.is_elevated(),
        "platform-tests needs an elevated shell"
    );
    if scheme() == high_performance() {
        let status = Command::new("powercfg")
            .args(["/setactive", "381b4222-f694-41f0-9685-ff5bb260df2e"])
            .status()
            .unwrap();
        assert!(status.success(), "powercfg /setactive failed");
    }
    let baseline = scheme();
    assert_ne!(baseline, high_performance());

    let dir = TempDir(std::env::temp_dir().join(format!("zerphyx-cli-scm-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    let journal = dir.0.join("journal");
    std::fs::create_dir_all(&journal).unwrap();
    let name = format!("ZerphyxCliTest{}", std::process::id());
    let pipe = format!(r"\\.\pipe\zerphyx-cli-scm-{}", std::process::id());
    let service = Installed::install(&name, &journal, &pipe, &dir.0.join("zerphyxd.log"));

    service.service.start::<&str>(&[]).unwrap();
    service.wait_for(ServiceState::Running);

    let on = cli(&name, &pipe, &["activate", "standard"]);
    assert_eq!(
        on.code,
        Some(0),
        "{}\n{}\nlog:\n{}",
        on.stdout,
        on.stderr,
        service.log()
    );
    assert!(on.stdout.starts_with("activated standard"), "{}", on.stdout);
    assert_eq!(
        scheme(),
        high_performance(),
        "the power scheme did not move"
    );

    let status = cli(&name, &pipe, &["status"]);
    assert_eq!(status.code, Some(0), "{}", status.stderr);
    assert!(
        status.stdout.contains("service:  active"),
        "{}",
        status.stdout
    );

    let off = cli(&name, &pipe, &["deactivate"]);
    assert_eq!(off.code, Some(0), "{}\n{}", off.stdout, off.stderr);
    assert_eq!(scheme(), baseline, "the power scheme did not come back");

    // Stopped: the pipe is gone, and whoever takes it is not the service.
    service.service.stop().unwrap();
    service.wait_for(ServiceState::Stopped);
    let gone = cli(&name, &pipe, &["status"]);
    assert_eq!(gone.code, Some(1));
    assert!(gone.stderr.contains("not running"), "{}", gone.stderr);

    let _squatter = PipeListener::bind(
        &pipe,
        PipeSecurity::from_sddl("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)"),
    )
    .unwrap();
    let squatted = cli(&name, &pipe, &["activate", "standard"]);
    assert_eq!(squatted.code, Some(1), "{}", squatted.stdout);
    assert!(
        squatted
            .stderr
            .contains(&format!("the {name} service is not running")),
        "{}",
        squatted.stderr
    );
    assert_eq!(scheme(), baseline);
}
