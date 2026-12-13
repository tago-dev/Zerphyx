//! The real `zerphyx-cli` against the real `zerphyxd --console` with the
//! real adapters: the R3 exit criterion, `zerphyx-cli activate <profile>`
//! performing a full transaction through the service. Mutating and
//! elevated, so behind `--features platform-tests`; CI runs it on its
//! disposable runner, after building zerphyxd (`cargo build -p zerphyxd`):
//! Cargo only gives a test the binaries of its own package.

#![cfg(all(windows, feature = "platform-tests"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use zerphyx_core::Privilege;
use zerphyx_platform::{PowerAdapter, PrivilegeAdapter};

const CLI: &str = env!("CARGO_BIN_EXE_zerphyx-cli");
const TIMEOUT: Duration = Duration::from_secs(20);

fn policy() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../policy/policy.toml")
}

/// zerphyxd.exe from the same target directory as this crate's binary.
fn zerphyxd() -> PathBuf {
    let path = Path::new(CLI).with_file_name("zerphyxd.exe");
    assert!(
        path.is_file(),
        "{} is missing: run `cargo build -p zerphyxd` first",
        path.display()
    );
    path
}

/// A `zerphyxd --console` child, killed on drop.
struct Service {
    child: Child,
}

impl Service {
    fn start(journal: &Path, pipe: &str) -> Self {
        let child = Command::new(zerphyxd())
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
        let service = Self { child };
        // The pipe appears only after start-up recovery has finished.
        let deadline = Instant::now() + TIMEOUT;
        while zerphyx_ipc::client::open(pipe, Duration::ZERO).is_err() {
            assert!(Instant::now() < deadline, "zerphyxd never opened its pipe");
            std::thread::sleep(Duration::from_millis(100));
        }
        service
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!("zerphyx-cli-{tag}-{}", std::process::id()));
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

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn cli(pipe: &str, args: &[&str]) -> Run {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(CLI)
        .args(["--pipe", pipe, "--timeout", "20"])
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

/// One test: every step changes or reads the machine's power scheme, and
/// in parallel they would read each other's changes.
#[test]
fn activate_runs_a_full_transaction_through_the_service() {
    assert!(
        PrivilegeAdapter.is_elevated(),
        "platform-tests needs an elevated shell"
    );
    if scheme() == high_performance() {
        // Already where `standard` goes: the test would prove nothing.
        // Start from Balanced (the runner is discarded after the job).
        let status = Command::new("powercfg")
            .args(["/setactive", "381b4222-f694-41f0-9685-ff5bb260df2e"])
            .status()
            .unwrap();
        assert!(status.success(), "powercfg /setactive failed");
    }
    let baseline = scheme();
    assert_ne!(baseline, high_performance());

    let journal = TempDir::new("e2e");
    let pipe = format!(r"\\.\pipe\zerphyx-cli-e2e-{}", std::process::id());
    let _service = Service::start(&journal.0, &pipe);

    // The default check wants the installed service, which this is not:
    // refused before anything is sent.
    let refused = cli(&pipe, &["status"]);
    assert_eq!(refused.code, Some(1), "{}", refused.stderr);
    assert!(
        refused
            .stderr
            .contains("is not served by the Zerphyx service"),
        "{}",
        refused.stderr
    );

    let console = |args: &[&str]| {
        let mut all = vec!["--console-service"];
        all.extend_from_slice(args);
        cli(&pipe, &all)
    };

    let on = console(&["activate", "standard"]);
    assert_eq!(on.code, Some(0), "{}\n{}", on.stdout, on.stderr);
    assert!(on.stdout.starts_with("activated standard"), "{}", on.stdout);
    assert_eq!(
        scheme(),
        high_performance(),
        "the power scheme did not move"
    );

    let status = console(&["status"]);
    assert_eq!(status.code, Some(0), "{}", status.stderr);
    assert!(
        status.stdout.contains("service:  active"),
        "{}",
        status.stdout
    );

    // A second activation is refused, and changes nothing.
    let again = console(&["activate", "ultra"]);
    assert_eq!(again.code, Some(1));
    assert!(again.stderr.contains("already active"), "{}", again.stderr);

    let off = console(&["deactivate"]);
    assert_eq!(off.code, Some(0), "{}\n{}", off.stdout, off.stderr);
    assert!(
        off.stdout.starts_with("deactivated standard"),
        "{}",
        off.stdout
    );
    assert_eq!(scheme(), baseline, "the power scheme did not come back");

    let unknown = console(&["activate", "competitive"]);
    assert_eq!(unknown.code, Some(1));
    assert!(
        unknown.stderr.contains("UnknownProfile"),
        "{}",
        unknown.stderr
    );
    assert_eq!(scheme(), baseline);
}
