//! The real `zerphyxd --console`, real adapters, real journal: what the
//! service does to a machine. Mutating and elevated, so behind
//! `--features platform-tests`; CI runs it on its disposable runner.

#![cfg(all(windows, feature = "platform-tests"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use zerphyx_ipc::{Request, Response, ServiceState};
use zerphyx_platform::PowerAdapter;

mod common;
use common::{TempDir, activate, assert_elevated, baseline_scheme, high_performance, policy};

const ZERPHYXD: &str = env!("CARGO_BIN_EXE_zerphyxd");
const TIMEOUT: Duration = Duration::from_secs(20);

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
            // The test binaries are not signed.
            .arg("--allow-unsigned-clients")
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

fn pipe_name(tag: &str) -> String {
    format!(r"\\.\pipe\zerphyxd-console-{tag}-{}", std::process::id())
}

/// One test, not two: both change the machine's power scheme, and run in
/// parallel they would read each other's changes.
#[test]
fn the_service_applies_restores_and_ends_what_a_crash_left_active() {
    assert_elevated();
    let baseline = baseline_scheme();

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
