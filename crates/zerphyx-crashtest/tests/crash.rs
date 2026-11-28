//! The gate for the whole rewrite. Port of `tests/crash/test_crash_recovery.cpp`.
//!
//! MIGRATION.md, phase R2 exit: "terminate the harness at every mutation
//! boundary; on restart, recovery restores state bit-identical to
//! pre-transaction. Automated, every boundary, every adapter."
//!
//! This drives `zerphyx-crash-harness`, kills it at boundary N for every N
//! the transaction has, runs recovery in a fresh process, and compares the
//! live machine state with what it was before.
//!
//! One subtlety, because getting it wrong would make this file assert the
//! opposite of the truth: "restores to pre-transaction state" does NOT apply
//! once the commit record is durable. A committed transaction is a finished
//! optimization; rolling it back on the next start would mean no
//! optimization ever survived a restart. So the expected end state is the
//! baseline in every case except the one where the journal really holds a
//! `Committed` record -- decided by decoding the journal on disk, not by
//! trusting anything the harness said before it died.

#![cfg(windows)]
// Child-process plumbing lives outside `#[test]` functions; a broken setup
// must abort the gate, not be reported as a recovery result.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use zerphyx_core::{JournalCodec, SessionStatus};
use zerphyx_crashtest::{CRASH_EXIT_CODE, SESSION_ID, scratch, service};

const HARNESS: &str = env!("CARGO_BIN_EXE_zerphyx-crash-harness");

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn harness(journal: &Path, world: &World<'_>, mode: &str, kill_at: u32) -> Run {
    let mut command = Command::new(HARNESS);
    command
        .args(["--mode", mode, "--journal"])
        .arg(journal)
        .args(["--session", SESSION_ID, "--pid", &world.pid.to_string()])
        .args(["--kill-at", &kill_at.to_string()]);
    if let Some(service) = world.service {
        command.args(["--service", service]);
    }
    let output = command
        .stdin(Stdio::null())
        .output()
        .expect("the harness starts");
    Run {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn field(run: &Run, name: &str) -> Option<u32> {
    run.stdout
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{name}=")))
        .and_then(|value| value.trim().parse().ok())
}

/// A process for the priority mutation to act on. It must outlive the
/// crashing harness -- a priority class dies with its process, so targeting
/// the harness itself would leave the priority path silently untested.
struct Sleeper(Child);

impl Sleeper {
    fn spawn() -> Self {
        let child = Command::new(HARNESS)
            .args(["--mode", "sleep"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the sleeper starts");
        Self(child)
    }

    fn pid(&self) -> u32 {
        self.0.id()
    }
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The journal directory, emptied before every iteration.
struct JournalDir(PathBuf);

impl JournalDir {
    fn new() -> Self {
        let dir = Self(std::env::temp_dir().join(format!("zerphyx-crash-{}", std::process::id())));
        dir.clear();
        dir
    }

    fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.0);
        std::fs::create_dir_all(&self.0).expect("the journal directory is creatable");
    }

    /// `Some(status)` when the journal on disk holds a commit record.
    fn committed_status(&self) -> Option<SessionStatus> {
        let bytes = std::fs::read(self.0.join(format!("{SESSION_ID}.zjl"))).ok()?;
        let decoded = JournalCodec::decode(&bytes);
        decoded.committed.then_some(decoded.final_status)
    }
}

impl Drop for JournalDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Everything the plan touches: the sleeper's priority, and -- in the
/// elevated variant -- the throwaway service.
struct World<'a> {
    pid: u32,
    service: Option<&'a str>,
}

impl World<'_> {
    fn probe(&self) -> String {
        let mut probe = scratch::probe(self.pid);
        if let Some(name) = self.service {
            probe.push_str(&service::probe(name));
        }
        probe
    }

    fn reset(&self) {
        scratch::reset_baseline(self.pid).unwrap();
        if let Some(name) = self.service {
            service::reset_baseline(name).unwrap();
        }
    }
}

/// Restores the scratch state even when an assertion fails mid-sweep. (The
/// service is deleted by its own guard.)
struct ScratchGuard(u32);

impl Drop for ScratchGuard {
    fn drop(&mut self) {
        let _ = scratch::reset_baseline(self.0);
        scratch::remove_scratch_key();
    }
}

/// The elevated variant's service: registered here, deleted on drop.
#[cfg(feature = "platform-tests")]
fn gate_service() -> Option<service::GateService> {
    use zerphyx_core::Privilege;
    assert!(
        zerphyx_platform::PrivilegeAdapter.is_elevated(),
        "platform-tests needs an elevated shell"
    );
    Some(service::GateService::install(Path::new(HARNESS)).unwrap())
}

#[cfg(not(feature = "platform-tests"))]
fn gate_service() -> Option<service::GateService> {
    None
}

/// One test, not one per boundary: every iteration mutates the same HKCU key,
/// the same sleeper and the same service, so parallel iterations would fail
/// each other for reasons that have nothing to do with the code. For the
/// same reason the elevated variant is this test with a service added, not a
/// second test running beside it.
#[test]
fn recovery_restores_the_machine_after_a_crash_at_every_mutation_boundary() {
    let sleeper = Sleeper::spawn();
    let gate_service = gate_service();
    let world = World {
        pid: sleeper.pid(),
        service: gate_service.as_ref().map(|service| service.name.as_str()),
    };
    let journal = JournalDir::new();
    let _cleanup = ScratchGuard(world.pid);

    world.reset();
    let baseline = world.probe();
    if let Some(name) = world.service {
        assert_eq!(
            service::probe(name),
            format!(
                "Service.state=4\nService.start={}\n",
                service::BASELINE_START_TYPE
            ),
            "the service must be running on demand start before the sweep"
        );
    }

    // One uninterrupted run: how many boundaries there are, and what a fully
    // applied optimization looks like.
    let complete = harness(&journal.0, &world, "run", 0);
    assert_eq!(
        complete.code,
        Some(0),
        "uninterrupted run failed:\n{}",
        complete.stderr
    );
    let boundaries = field(&complete, "boundaries").expect("the harness reports its boundaries");
    // The C++ plan (3 registry + priority) had 30. This one adds power and
    // timer, and the service pair adds six boundaries per mutation; fewer
    // would mean a decorator stopped ticking somewhere.
    let minimum = if world.service.is_some() { 42 } else { 30 };
    assert!(boundaries >= minimum, "only {boundaries} boundaries");

    let optimized = world.probe();
    assert_ne!(
        optimized, baseline,
        "the plan must actually change something"
    );
    if let Some(name) = world.service {
        // SERVICE_STOPPED (1), SERVICE_DISABLED (4): the real policy's pair
        // really ran against a real process.
        assert_eq!(
            service::probe(name),
            "Service.state=1\nService.start=4\n",
            "the service was not stopped and disabled"
        );
    }
    assert_eq!(journal.committed_status(), Some(SessionStatus::Committed));

    let mut finished_before_recovery = 0;
    for kill_at in 1..=boundaries {
        let at = format!("kill at boundary {kill_at} of {boundaries}");

        journal.clear();
        world.reset();
        assert_eq!(world.probe(), baseline, "{at}: reset failed");

        let crashed = harness(&journal.0, &world, "run", kill_at);
        // It must die where asked -- not finish, not fall over some other
        // way. A clean exit would mean the boundary was never reached and the
        // iteration proved nothing.
        assert_eq!(
            crashed.code.map(i32::cast_unsigned),
            Some(CRASH_EXIT_CODE),
            "{at}: harness did not die on cue\nstdout:\n{}\nstderr:\n{}",
            crashed.stdout,
            crashed.stderr
        );

        // Baseline or optimized is decided by the bytes on disk, before
        // recovery gets a chance to change them.
        let committed = journal.committed_status() == Some(SessionStatus::Committed);
        if committed {
            finished_before_recovery += 1;
        }

        let recovery = harness(&journal.0, &world, "recover", 0);
        assert_eq!(
            recovery.code,
            Some(0),
            "{at}: recovery failed\nstdout:\n{}\nstderr:\n{}",
            recovery.stdout,
            recovery.stderr
        );

        let recovered = world.probe();
        if committed {
            assert_eq!(
                recovered, optimized,
                "{at}: recovery undid a committed transaction"
            );
        } else {
            assert_eq!(
                recovered, baseline,
                "{at}: machine not restored\nrecovery log:\n{}",
                recovery.stderr
            );
        }

        // Convergence: a second start finds nothing to do. If it still saw
        // the session as incomplete, recovery would revert it on every boot.
        let second = harness(&journal.0, &world, "recover", 0);
        assert_eq!(
            second.code,
            Some(0),
            "{at}: second recovery failed\n{}",
            second.stderr
        );
        assert_eq!(
            field(&second, "found"),
            Some(0),
            "{at}: recovery did not converge"
        );
        assert_eq!(
            world.probe(),
            recovered,
            "{at}: second recovery moved state"
        );
    }

    // Only the kills after the commit record is durable leave it optimized:
    // the tick right after commit, and nothing else. If this count changes,
    // the boundaries moved and the gate should be re-read.
    assert_eq!(finished_before_recovery, 1);
}
