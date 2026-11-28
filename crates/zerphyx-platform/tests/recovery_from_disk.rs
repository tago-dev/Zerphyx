//! The core's transaction and recovery running on the real disk journal.
//!
//! The adapters are the testkit fakes, so these tests change nothing on the
//! machine; what they prove is that the write-ahead contract holds end to end
//! once bytes go through `FileJournal` instead of an in-memory fake: a
//! session interrupted by a dead process is restored from disk alone, and
//! recovery converges -- the next start finds nothing left to do.

#![cfg(windows)]

mod common;

use common::ScratchDir;
use zerphyx_core::{
    AdapterRegistry, Journal, Mutation, MutationKind, MutationStatus, MutationValue,
    RecoveryManager, SessionStatus, Transaction,
};
use zerphyx_platform::FileJournal;
use zerphyx_testkit::{FakeAdapter, FakeClock, FakeSystem, PermitAll, RecordingLogSink};

fn registry(adapter: &FakeAdapter) -> AdapterRegistry {
    let mut adapters = AdapterRegistry::new();
    adapters.register(adapter.boxed());
    adapters
}

fn planned(target: &str, after: u32) -> Mutation {
    Mutation::new(
        MutationKind::RegistryValue,
        target,
        MutationValue::Dword(after),
    )
}

#[test]
fn a_committed_transaction_leaves_nothing_to_recover() {
    let scratch = ScratchDir::new();
    let system = FakeSystem::new();
    system.seed("reg:existing", 20_u32);
    let adapter = FakeAdapter::new(MutationKind::RegistryValue, &system);
    let (log, clock) = (RecordingLogSink::new(), FakeClock::default());

    let outcome = Transaction::new(
        registry(&adapter),
        Box::new(FileJournal::new(scratch.path())),
        &log,
        &clock,
    )
    .run(
        vec![planned("reg:existing", 0), planned("reg:absent", 1)],
        "standard",
    );

    assert!(outcome.success, "{:?}", outcome.results);
    assert_eq!(system.get("reg:existing"), MutationValue::Dword(0));

    let mut restarted = FileJournal::new(scratch.path());
    assert!(restarted.load_incomplete().is_empty());
}

#[test]
fn a_rolled_back_transaction_is_closed_on_disk() {
    let scratch = ScratchDir::new();
    let system = FakeSystem::new();
    system.seed("reg:existing", 20_u32);
    let before = system.snapshot();
    let adapter = FakeAdapter::new(MutationKind::RegistryValue, &system);
    adapter.knobs().fail_apply_for.insert("reg:absent".into());
    let (log, clock) = (RecordingLogSink::new(), FakeClock::default());

    let outcome = Transaction::new(
        registry(&adapter),
        Box::new(FileJournal::new(scratch.path())),
        &log,
        &clock,
    )
    .run(
        vec![planned("reg:existing", 0), planned("reg:absent", 1)],
        "standard",
    );

    assert!(!outcome.success);
    assert!(outcome.rollback_complete);
    assert_eq!(system.snapshot(), before);

    // A rollback that completed is a closed history, not a crash.
    assert!(
        FileJournal::new(scratch.path())
            .load_incomplete()
            .is_empty()
    );
}

#[test]
fn a_session_cut_by_a_dead_process_is_restored_from_disk_alone() {
    let scratch = ScratchDir::new();
    let system = FakeSystem::new();
    system.seed("reg:existing", 20_u32);
    let before = system.snapshot();

    // The process that dies: pre-state durable, first change applied and
    // marked, second change applied but its mark never written -- the window
    // pessimistic recovery exists for.
    {
        let mut journal = FileJournal::new(scratch.path());
        assert!(journal.begin("session-dead", "standard").success());

        let mut plan = vec![planned("reg:existing", 0), planned("reg:absent", 1)];
        plan[0].before = MutationValue::Dword(20);
        plan[0].existed_before = true;
        for mutation in &mut plan {
            mutation.status = MutationStatus::Captured;
        }
        assert!(journal.append_all(&plan).success());

        system.seed("reg:existing", 0_u32);
        assert!(journal.mark(0, MutationStatus::Applied).success());
        system.seed("reg:absent", 1_u32);
        // dies here
    }
    assert_ne!(system.snapshot(), before);

    // The restarted service: a fresh journal instance and nothing in memory.
    let adapter = FakeAdapter::new(MutationKind::RegistryValue, &system);
    let (log, clock) = (RecordingLogSink::new(), FakeClock::default());
    let mut transaction = Transaction::new(
        registry(&adapter),
        Box::new(FileJournal::new(scratch.path())),
        &log,
        &clock,
    );
    let report = RecoveryManager::new(&PermitAll, &log).recover_if_needed(&mut transaction);

    assert_eq!(report.sessions_found, 1);
    assert_eq!(report.sessions_recovered, 1, "{:?}", report.results);
    assert!(report.clean());
    assert_eq!(system.snapshot(), before);
    assert!(!system.has("reg:absent"));

    // Convergence: the journal on disk now says Recovered, so the next start
    // does not revert again (and stomp a value the user set since).
    let mut next_start = FileJournal::new(scratch.path());
    assert!(next_start.load_incomplete().is_empty());

    let bytes = std::fs::read(scratch.path().join("session-dead.zjl")).unwrap();
    let decoded = zerphyx_core::JournalCodec::decode(&bytes);
    assert!(decoded.committed);
    assert_eq!(decoded.final_status, SessionStatus::Recovered);
}
