//! Platform tier: process priority and process queries against real Win32.
//!
//! Port of the process section of `tests/platform/test_adapters.cpp`, plus
//! the process-identity rule from ARCHITECTURE.md ("revert does nothing
//! unless pid, executable and creation time all still match").
//!
//! Priorities are changed on a child process this test spawns and kills, not
//! on the test runner: tests run in parallel threads of one process, and a
//! child can also be made to exit, which is the case recovery meets most.

#![cfg(windows)]
// Helpers outside `#[test]` functions (spawning the child, probing its
// priority) abort the test on a broken setup; clippy.toml's test exemption
// does not reach them.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use std::process::{Child, Command, Stdio};

use common::ScratchDir;
use zerphyx_core::{
    AdapterRegistry, Journal, JournalCodec, Mutation, MutationAdapter, MutationKind, MutationValue,
    ProcessQuery as _, Transaction,
};
use zerphyx_platform::{FileJournal, ProcessAdapter, ProcessIdentity, ProcessQuery};
use zerphyx_testkit::{FakeClock, RecordingLogSink};

/// `PROCESS_CREATION_FLAGS` values, as `GetPriorityClass` reports them.
const NORMAL: u32 = 0x20;
const ABOVE_NORMAL: u32 = 0x8000;
const HIGH: u32 = 0x80;

/// A long-lived, harmless child process, killed on drop.
///
/// Its starting priority class is recorded rather than assumed. Windows
/// hands an idle or below-normal class down to child processes, and the
/// GitHub Actions runner runs the test binary below normal -- so the child
/// starts at `0x4000`, not `NORMAL`. "Restored" means back to what it was.
struct Victim {
    child: Child,
    start: u32,
}

impl Victim {
    fn spawn() -> Self {
        let child = Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let start = current_class(child.id());
        // The tests apply HIGH and ABOVE_NORMAL. Starting at either would let
        // a "restored" check pass without anything having changed.
        assert!(
            start != HIGH && start != ABOVE_NORMAL,
            "child started at {start:#x}; the tests cannot tell a change from no change"
        );
        Self { child, start }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The priority class the child had before any test touched it.
    fn start_class(&self) -> u32 {
        self.start
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Victim {
    fn drop(&mut self) {
        self.kill();
    }
}

fn priority(target: impl Into<String>, after: &str) -> Mutation {
    Mutation::new(
        MutationKind::ProcessPriority,
        target,
        MutationValue::from(after),
    )
}

/// Reads a process's current class through the adapter's own capture.
fn current_class(pid: u32) -> u32 {
    let mut probe = priority(pid.to_string(), "normal");
    assert!(ProcessAdapter.capture(&mut probe).success());
    match probe.before {
        MutationValue::Dword(class) => class,
        other => panic!("unexpected capture {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// ProcessQuery
// ---------------------------------------------------------------------------

#[test]
fn this_process_is_detected_as_alive() {
    let query = ProcessQuery;
    assert!(query.is_process_alive(std::process::id()));
    assert!(!query.is_process_alive(0xFFFF_FFFC));
}

#[test]
fn an_exited_process_is_not_alive() {
    let mut victim = Victim::spawn();
    let pid = victim.pid();
    assert!(ProcessQuery.is_process_alive(pid));
    victim.kill();
    assert!(!ProcessQuery.is_process_alive(pid));
}

#[test]
fn the_running_test_executable_is_found_by_name() {
    let exe = std::env::current_exe().unwrap();
    let name = exe.file_name().unwrap().to_string_lossy().to_uppercase();

    // Case-insensitive, as in v1.
    let found = ProcessQuery.find_game_process(&[name]).unwrap();
    assert!(ProcessQuery.is_process_alive(found.pid));
    assert!(found.executable.to_lowercase().ends_with(".exe"));
}

#[test]
fn an_unknown_executable_is_not_detected() {
    assert!(
        ProcessQuery
            .find_game_process(&["definitely-not-running-xyz.exe".to_owned()])
            .is_none()
    );
    assert!(ProcessQuery.find_game_process(&[]).is_none());
}

// ---------------------------------------------------------------------------
// ProcessAdapter
// ---------------------------------------------------------------------------

#[test]
fn capture_pins_the_full_identity() {
    let victim = Victim::spawn();
    let mut mutation = priority(victim.pid().to_string(), "high");

    assert!(ProcessAdapter.capture(&mut mutation).success());

    let identity = ProcessIdentity::parse(&mutation.target).unwrap();
    assert_eq!(identity.pid, victim.pid());
    assert!(identity.executable.eq_ignore_ascii_case("PING.EXE"));
    assert!(identity.created > 0);
    assert!(mutation.existed_before);
    assert_eq!(mutation.before, MutationValue::Dword(victim.start_class()));

    // Capturing again is idempotent: the pinned target still names the same
    // process.
    let pinned = mutation.target.clone();
    assert!(ProcessAdapter.capture(&mut mutation).success());
    assert_eq!(mutation.target, pinned);
}

#[test]
fn priority_is_applied_verified_and_restored() {
    let victim = Victim::spawn();
    let mut adapter = ProcessAdapter;
    let mut mutation = priority(victim.pid().to_string(), "above_normal");

    assert!(adapter.capture(&mut mutation).success());
    assert!(adapter.apply(&mutation).success());
    assert!(adapter.verify(&mutation).success());
    assert_eq!(current_class(victim.pid()), ABOVE_NORMAL);

    assert!(adapter.revert(&mutation).success());
    assert_eq!(current_class(victim.pid()), victim.start_class());
}

#[test]
fn verify_catches_a_priority_changed_behind_our_back() {
    let victim = Victim::spawn();
    let mut adapter = ProcessAdapter;
    let mut mutation = priority(victim.pid().to_string(), "high");
    assert!(adapter.capture(&mut mutation).success());
    assert!(adapter.apply(&mutation).success());

    let mut interference = priority(mutation.target.clone(), "below_normal");
    assert!(adapter.capture(&mut interference).success());
    assert!(adapter.apply(&interference).success());

    assert!(!adapter.verify(&mutation).success());
}

#[test]
fn a_reused_pid_is_never_touched() {
    let victim = Victim::spawn();
    let mut adapter = ProcessAdapter;

    let mut mutation = priority(victim.pid().to_string(), "high");
    assert!(adapter.capture(&mut mutation).success());
    assert!(adapter.apply(&mutation).success());

    // The journal says "this PID, but a different process instance": what a
    // crash followed by PID reuse looks like to recovery.
    let mut forged = ProcessIdentity::parse(&mutation.target).unwrap();
    forged.created += 1;
    let mut stale = mutation.clone();
    stale.target = forged.to_string();

    let result = adapter.revert(&stale);
    assert!(result.success(), "{result}");
    assert_eq!(result.new_value(), Some("process_exited"));
    // The live process kept the priority: revert did not touch it.
    assert_eq!(current_class(victim.pid()), HIGH);

    // Applying to it is refused for the same reason.
    assert!(!adapter.apply(&stale).success());
}

#[test]
fn reverting_after_the_process_exited_is_clean() {
    let mut victim = Victim::spawn();
    let mut adapter = ProcessAdapter;
    let mut mutation = priority(victim.pid().to_string(), "high");
    assert!(adapter.capture(&mut mutation).success());
    assert!(adapter.apply(&mutation).success());

    victim.kill();

    // The priority went with the process. Failing here would make an
    // otherwise clean rollback look incomplete.
    let reverted = adapter.revert(&mutation);
    assert!(reverted.success(), "{reverted}");
    assert_eq!(reverted.new_value(), Some("process_exited"));

    let verified = adapter.verify(&mutation);
    assert!(verified.success(), "{verified}");
}

#[test]
fn realtime_priority_is_not_reachable_through_the_adapter() {
    let victim = Victim::spawn();
    let mut adapter = ProcessAdapter;

    // A realtime game process can starve kernel threads and freeze the
    // machine. It must not be expressible -- by name or by raw value.
    let mut by_name = priority(victim.pid().to_string(), "realtime");
    assert!(adapter.capture(&mut by_name).success());
    assert!(!adapter.apply(&by_name).success());

    let mut by_value = by_name.clone();
    by_value.after = MutationValue::Dword(0x100);
    assert!(!adapter.apply(&by_value).success());

    // Nor through a tampered journal's `before`.
    let mut restore = by_name.clone();
    restore.before = MutationValue::Dword(0x100);
    assert!(!adapter.revert(&restore).success());

    assert_eq!(current_class(victim.pid()), victim.start_class());
}

#[test]
fn invalid_targets_fail_cleanly() {
    let mut adapter = ProcessAdapter;

    let mut garbage = priority("not-a-number", "high");
    assert!(!adapter.capture(&mut garbage).success());
    assert!(!adapter.apply(&garbage).success());
    assert!(!adapter.revert(&garbage).success());

    // A bare PID was never captured, so its identity is unknown: apply and
    // revert refuse rather than guess.
    let bare = priority(std::process::id().to_string(), "high");
    assert!(!adapter.apply(&bare).success());
    let mut bare_revert = bare.clone();
    bare_revert.before = MutationValue::Dword(NORMAL);
    assert!(!adapter.revert(&bare_revert).success());

    let mut missing = priority("4294967292", "high");
    assert!(!adapter.capture(&mut missing).success());
}

#[test]
fn an_unbound_entry_passes_through_capture_and_revert() {
    // No game running at activation: the core leaves the target empty and
    // skips it at apply time, but capture still sees it. Failing there would
    // abort every activation made with no game open.
    let mut adapter = ProcessAdapter;
    let mut mutation = priority("", "high");

    assert!(adapter.capture(&mut mutation).success());
    assert!(!mutation.existed_before);
    assert!(adapter.revert(&mutation).success());
}

// ---------------------------------------------------------------------------
// Through the core
// ---------------------------------------------------------------------------

#[test]
fn a_transaction_journals_the_identity_not_the_bare_pid() {
    let scratch = ScratchDir::new();
    let victim = Victim::spawn();
    let (log, clock) = (RecordingLogSink::new(), FakeClock::default());

    let mut adapters = AdapterRegistry::new();
    adapters.register(Box::new(ProcessAdapter));
    let outcome = Transaction::new(
        adapters,
        Box::new(FileJournal::new(scratch.path())),
        &log,
        &clock,
    )
    .run(vec![priority(victim.pid().to_string(), "high")], "standard");
    assert!(outcome.success, "{:?}", outcome.results);
    assert_eq!(current_class(victim.pid()), HIGH);

    let bytes = std::fs::read(scratch.path().join(format!("{}.zjl", outcome.session.id))).unwrap();
    let decoded = JournalCodec::decode(&bytes);
    let identity = ProcessIdentity::parse(&decoded.mutations[0].target).unwrap();
    assert_eq!(identity.pid, victim.pid());

    // And the session restores the original priority through the core.
    let mut adapters = AdapterRegistry::new();
    adapters.register(Box::new(ProcessAdapter));
    let mut journal = FileJournal::new(scratch.path());
    assert!(journal.begin("restore", "standard").success());
    let restored =
        Transaction::new(adapters, Box::new(journal), &log, &clock).revert_session(outcome.session);
    assert!(restored.success, "{:?}", restored.results);
    assert_eq!(current_class(victim.pid()), victim.start_class());
}
