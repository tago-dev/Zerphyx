//! Shared by the elevated, mutating end-to-end tests (`console`, `service`).

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;

use zerphyx_core::Privilege;
use zerphyx_ipc::{Request, Response};
use zerphyx_platform::{PowerAdapter, PrivilegeAdapter};

pub fn policy() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../policy/policy.toml")
}

pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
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

pub fn activate(client: &mut zerphyx_ipc::Client<std::fs::File>) {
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

pub fn high_performance() -> String {
    // The scheme `standard` switches to, from the policy file.
    let text = std::fs::read_to_string(policy()).unwrap();
    let table = zerphyx_platform::parse_policy(&text).unwrap();
    table.power_plan_high_performance().to_ascii_lowercase()
}

pub fn assert_elevated() {
    assert!(
        PrivilegeAdapter.is_elevated(),
        "platform-tests needs an elevated shell"
    );
}

/// Starts from a scheme `standard` changes, and returns it.
pub fn baseline_scheme() -> String {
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
    baseline
}

pub fn active_scheme() -> String {
    PowerAdapter::active_scheme_guid().unwrap()
}
