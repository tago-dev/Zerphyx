//! The real `zerphyxd --console`, real adapters, real journal: what the
//! service does to a machine. Mutating and elevated, so behind
//! `--features platform-tests`; CI runs it on its disposable runner.

#![cfg(all(windows, feature = "platform-tests"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use zerphyx_core::Privilege;
use zerphyx_ipc::{Request, Response, ServiceState};
use zerphyx_platform::{PowerAdapter, PrivilegeAdapter};

const ZERPHYXD: &str = env!("CARGO_BIN_EXE_zerphyxd");
const TIMEOUT: Duration = Duration::from_secs(20);

fn policy() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../policy/policy.toml")
}

/// A `zerphyxd --console` child, killed on drop -- TerminateProcess, the
/// same way a crash ends it.
struct Service {
    child: Child,
    pipe: String,
}

impl Service {
    fn start(journal: &Path, pipe: &str) -> Self {
        let child = Command::new(ZERPHYXD)
            .arg("--console")
            .arg("--policy")
            .arg(policy())
            .arg("--journal")
            .arg(journal)
            .args(["--pipe", pipe])
            .stdin(Stdio::null())
            .spawn()
            .expect("zerphyxd starts");
        let service = Self {
            child,
            pipe: pipe.to_owned(),
        };
        service.wait_for_pipe();
        service
    }

    /// The pipe appears only after start-up recovery has finished.
    fn wait_for_pipe(&self) {
        let deadline = Instant::now() + TIMEOUT;
        while zerphyx_ipc::client::connect(&self.pipe, Duration::ZERO).is_err() {
            assert!(Instant::now() < deadline, "zerphyxd never opened its pipe");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn client(&self) -> zerphyx_ipc::Client<std::fs::File> {
        zerphyx_ipc::client::connect(&self.pipe, TIMEOUT).unwrap()
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.kill();
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!("zerphyxd-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn pipe_name(tag: &str) -> String {
    format!(r"\\.\pipe\zerphyxd-console-{tag}-{}", std::process::id())
}

fn activate(client: &mut zerphyx_ipc::Client<std::fs::File>) {
    let Response::TransactionResult(report) = client
        .call(Request::ActivateProfile {
            name: "standard".to_owned(),
        })
        .unwrap()
    else {
        panic!("no transaction result");
    };
    assert!(report.success, "{:#?}", report.results);
}

fn high_performance() -> String {
    // The scheme `standard` switches to, from the policy file.
    let text = std::fs::read_to_string(policy()).unwrap();
    let table = zerphyx_platform::parse_policy(&text).unwrap();
    table.power_plan_high_performance().to_ascii_lowercase()
}

fn assert_elevated() {
    assert!(
        PrivilegeAdapter.is_elevated(),
        "platform-tests needs an elevated shell"
    );
}

/// One test, not two: both change the machine's power scheme, and run in
/// parallel they would read each other's changes.
#[test]
fn the_service_applies_restores_and_ends_what_a_crash_left_active() {
    assert_elevated();
    if PowerAdapter::active_scheme_guid()
        .unwrap()
        .eq_ignore_ascii_case(&high_performance())
    {
        // Already where `standard` goes: nothing would change and the test
        // would prove nothing. Start from Balanced instead (the runner is
        // discarded after the job).
        let status = Command::new("powercfg")
            .args(["/setactive", "381b4222-f694-41f0-9685-ff5bb260df2e"])
            .status()
            .unwrap();
        assert!(status.success(), "powercfg /setactive failed");
    }
    let baseline = PowerAdapter::active_scheme_guid().unwrap();
    assert_ne!(
        baseline.to_ascii_lowercase(),
        high_performance(),
        "the runner must not already be on high performance, or the test proves nothing"
    );

    // 1. Activate and deactivate through the pipe.
    {
        let journal = TempDir::new("roundtrip");
        let service = Service::start(&journal.0, &pipe_name("roundtrip"));
        let mut client = service.client();
        activate(&mut client);
        assert_eq!(
            PowerAdapter::active_scheme_guid()
                .unwrap()
                .to_ascii_lowercase(),
            high_performance()
        );
        let Response::TransactionResult(off) = client.call(Request::Deactivate).unwrap() else {
            panic!("no transaction result");
        };
        assert!(off.success, "{:#?}", off.results);
        assert_eq!(PowerAdapter::active_scheme_guid().unwrap(), baseline);
    }

    // 2. Kill the service while an optimization is active; the next start
    //    must end it before it opens the pipe (R3 decision).
    let journal = TempDir::new("killed");
    let pipe = pipe_name("killed");
    {
        let mut service = Service::start(&journal.0, &pipe);
        activate(&mut service.client());
        service.kill();
    }
    assert_eq!(
        PowerAdapter::active_scheme_guid()
            .unwrap()
            .to_ascii_lowercase(),
        high_performance(),
        "a killed service cannot have restored anything"
    );

    let service = Service::start(&journal.0, &pipe);
    assert_eq!(PowerAdapter::active_scheme_guid().unwrap(), baseline);
    let Response::Status(status) = service.client().call(Request::GetStatus).unwrap() else {
        panic!("no status");
    };
    assert_eq!(status.state, ServiceState::Idle);
}
