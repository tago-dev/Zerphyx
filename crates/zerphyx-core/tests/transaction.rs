//! Transaction -- the six phases, rollback, and crash semantics.
//! Port of `tests/unit/test_transaction.cpp`.
//!
//! The assertion that matters throughout: after any failure, the system is
//! bit-identical to what it was before the transaction started.

use zerphyx_core::{
    AdapterRegistry, Mutation, MutationKind, MutationValue, SessionStatus, Transaction,
};
use zerphyx_testkit::{FakeAdapter, FakeClock, FakeJournal, FakeSystem, RecordingLogSink};

struct Fixture {
    system: FakeSystem,
    power: FakeAdapter,
    registry: FakeAdapter,
    timer: FakeAdapter,
    journal: FakeJournal,
    log: RecordingLogSink,
    clock: FakeClock,
}

impl Fixture {
    fn new() -> Self {
        let system = FakeSystem::new();
        // "reg:existing" exists; "reg:absent" does not -- that difference
        // drives the delete-vs-restore path.
        system.seed("active_scheme", "balanced-guid");
        system.seed("reg:existing", 20_u32);
        system.seed("system", 156_250_u32);
        Self {
            power: FakeAdapter::new(MutationKind::PowerPlan, &system),
            registry: FakeAdapter::new(MutationKind::RegistryValue, &system),
            timer: FakeAdapter::new(MutationKind::TimerResolution, &system),
            system,
            journal: FakeJournal::new(),
            log: RecordingLogSink::new(),
            clock: FakeClock::default(),
        }
    }

    fn make_with(&self, extra: &[&FakeAdapter]) -> Transaction<'_> {
        let mut adapters = AdapterRegistry::new();
        adapters.register(self.power.boxed());
        adapters.register(self.registry.boxed());
        adapters.register(self.timer.boxed());
        for adapter in extra {
            adapters.register(adapter.boxed());
        }
        Transaction::new(adapters, self.journal.boxed(), &self.log, &self.clock)
    }

    fn make(&self) -> Transaction<'_> {
        self.make_with(&[])
    }

    fn plan() -> Vec<Mutation> {
        vec![
            Mutation::new(MutationKind::RegistryValue, "reg:existing", 0_u32.into()),
            Mutation::new(MutationKind::RegistryValue, "reg:absent", 1_u32.into()),
            Mutation::new(
                MutationKind::PowerPlan,
                "active_scheme",
                "high-performance-guid".into(),
            ),
            Mutation::new(MutationKind::TimerResolution, "system", 10_000_u32.into()),
        ]
    }
}

#[test]
fn successful_transaction_applies_everything_and_commits() {
    let f = Fixture::new();
    let outcome = f.make().run(Fixture::plan(), "standard");

    assert!(outcome.success);
    assert_eq!(outcome.session.status, SessionStatus::Committed);
    assert!(f.journal.view().committed);
    assert_eq!(f.journal.view().final_status, SessionStatus::Committed);

    assert_eq!(f.system.get("reg:existing"), MutationValue::Dword(0));
    assert_eq!(f.system.get("reg:absent"), MutationValue::Dword(1));
    assert_eq!(
        f.system.get("active_scheme"),
        "high-performance-guid".into()
    );
}

#[test]
fn pre_state_is_journaled_before_anything_is_applied() {
    let f = Fixture::new();
    let _outcome = f.make().run(Fixture::plan(), "standard");

    let journal = f.journal.view();
    assert_eq!(journal.records.len(), 4);
    assert_eq!(journal.records[0].before, MutationValue::Dword(20));
    assert!(journal.records[0].existed_before);

    // The absent key was recorded as absent -- this is what makes revert
    // delete it instead of writing a default.
    assert!(!journal.records[1].existed_before);
    assert_eq!(journal.records[1].before, MutationValue::Absent);
}

#[test]
fn capture_failure_aborts_before_the_journal_exists() {
    let f = Fixture::new();
    let before = f.system.snapshot();
    f.registry
        .knobs()
        .fail_capture_for
        .insert("reg:absent".into());

    let outcome = f.make().run(Fixture::plan(), "standard");

    assert!(!outcome.success);
    assert!(!f.journal.view().begun);
    assert!(f.registry.applied().is_empty());
    assert_eq!(f.system.snapshot(), before);
}

#[test]
fn journal_begin_failure_leaves_the_system_untouched() {
    let f = Fixture::new();
    let before = f.system.snapshot();
    f.journal.state().fail_at_write = Some(0);

    let outcome = f.make().run(Fixture::plan(), "standard");

    assert!(!outcome.success);
    assert_eq!(f.system.snapshot(), before);
}

#[test]
fn journal_append_failure_leaves_the_system_untouched() {
    let f = Fixture::new();
    let before = f.system.snapshot();
    f.journal.state().fail_at_write = Some(1);

    let outcome = f.make().run(Fixture::plan(), "standard");

    assert!(!outcome.success);
    // Nothing was applied: the point of no return was never crossed.
    assert!(f.registry.applied().is_empty());
    assert!(f.power.applied().is_empty());
    assert_eq!(f.system.snapshot(), before);
}

#[test]
fn apply_failure_rolls_back_to_the_exact_pre_state() {
    let f = Fixture::new();
    let before = f.system.snapshot();
    f.power
        .knobs()
        .fail_apply_for
        .insert("active_scheme".into());

    let outcome = f.make().run(Fixture::plan(), "standard");

    assert!(!outcome.success);
    assert!(outcome.rolled_back);
    assert!(outcome.rollback_complete);
    assert_eq!(f.system.snapshot(), before);

    // Including the key that did not exist before -- it must be gone, not
    // present with a default.
    assert!(!f.system.has("reg:absent"));
}

#[test]
fn rollback_runs_in_reverse_order() {
    let f = Fixture::new();
    f.timer.knobs().fail_apply_for.insert("system".into());

    let _outcome = f.make().run(Fixture::plan(), "standard");

    // Applied: reg:existing, reg:absent, active_scheme (timer failed).
    // Reverted must be the mirror image.
    assert_eq!(f.power.reverted(), vec!["active_scheme"]);
    assert_eq!(f.registry.reverted(), vec!["reg:absent", "reg:existing"]);
}

#[test]
fn verify_catches_an_adapter_that_reports_success_without_writing() {
    let f = Fixture::new();
    let before = f.system.snapshot();

    // The adapter claims success but changes nothing. Without a verify phase
    // this would commit a transaction that did nothing.
    f.registry
        .knobs()
        .silently_ignore_apply_for
        .insert("reg:existing".into());

    let outcome = f.make().run(Fixture::plan(), "standard");

    assert!(!outcome.success);
    assert!(outcome.rolled_back);
    assert_eq!(f.system.snapshot(), before);
}

#[test]
fn a_failed_revert_is_reported_instead_of_being_swallowed() {
    let f = Fixture::new();
    f.timer.knobs().fail_apply_for.insert("system".into());
    f.power
        .knobs()
        .fail_revert_for
        .insert("active_scheme".into());

    let outcome = f.make().run(Fixture::plan(), "standard");

    assert!(!outcome.success);
    assert!(outcome.rolled_back);
    assert!(!outcome.rollback_complete);

    // One failed revert must not strand the rest.
    assert_eq!(f.registry.reverted().len(), 2);
    assert!(!f.system.has("reg:absent"));
}

/// Writes in a clean run: begin, append, 4 x Applied, 4 x Verified, commit.
const CLEAN_RUN_WRITES: usize = 11;

#[test]
fn a_clean_run_performs_the_expected_journal_writes() {
    let f = Fixture::new();
    let _outcome = f.make().run(Fixture::plan(), "standard");
    assert_eq!(f.journal.view().writes, CLEAN_RUN_WRITES);
}

/// The exhaustive one: phase R2's acceptance criterion, proven here at the
/// domain level first.
#[test]
fn failure_at_every_journal_write_leaves_the_system_recoverable() {
    for failure_point in 0..CLEAN_RUN_WRITES {
        let f = Fixture::new();
        let before = f.system.snapshot();
        f.journal.state().fail_at_write = Some(failure_point);

        let outcome = f.make().run(Fixture::plan(), "standard");

        // All-or-nothing, not always-fail. One journal write is legitimately
        // survivable: mark(Verified). Every other failure point must leave
        // the system exactly as it was found.
        if outcome.success {
            assert_eq!(
                f.system.get("reg:existing"),
                MutationValue::Dword(0),
                "write #{failure_point}"
            );
            assert_eq!(
                f.system.get("active_scheme"),
                "high-performance-guid".into(),
                "write #{failure_point}"
            );
            assert_eq!(
                f.system.get("reg:absent"),
                MutationValue::Dword(1),
                "write #{failure_point}"
            );
        } else {
            assert_eq!(f.system.snapshot(), before, "write #{failure_point}");
        }
    }
}

#[test]
fn a_commit_failure_still_rolls_back() {
    // Regression guard for a real defect in the C++ port: reporting failure
    // while leaving the system modified.
    let f = Fixture::new();
    let before = f.system.snapshot();
    f.journal.state().fail_at_write = Some(CLEAN_RUN_WRITES - 1);

    let outcome = f.make().run(Fixture::plan(), "standard");

    assert!(!outcome.success);
    assert!(outcome.rolled_back);
    assert!(outcome.rollback_complete);
    assert_eq!(f.system.snapshot(), before);
}

#[test]
fn a_failed_verified_mark_is_survivable_and_reported() {
    let f = Fixture::new();
    f.journal.state().fail_at_write = Some(6); // first mark(Verified)

    let outcome = f.make().run(Fixture::plan(), "standard");

    assert!(outcome.success);
    assert!(f.log.contains("journal remains at Applied"));
}

#[test]
fn a_journal_failure_during_rollback_is_logged_not_dropped() {
    // The C++ engine discarded these marks with static_cast<void>. Here they
    // are logged: the rollback still completes, and the lost mark is visible.
    let f = Fixture::new();
    f.timer.knobs().fail_apply_for.insert("system".into());
    // begin, append, 3 x Applied, Failed(timer) = 6 writes; the 7th is the
    // first Reverted mark of the rollback.
    f.journal.state().fail_at_write = Some(6);

    let outcome = f.make().run(Fixture::plan(), "standard");

    assert!(!outcome.success);
    assert!(outcome.rollback_complete);
    assert!(f.log.contains("Could not journal reverted"));
}

#[test]
fn revert_session_restores_a_committed_session() {
    let f = Fixture::new();
    let before = f.system.snapshot();
    let mut transaction = f.make();

    let activated = transaction.run(Fixture::plan(), "standard");
    assert!(activated.success);
    assert_ne!(f.system.snapshot(), before);

    let restored = transaction.revert_session(activated.session);

    assert!(restored.success);
    assert!(restored.rollback_complete);
    assert_eq!(restored.status, SessionStatus::Restored);
    assert_eq!(f.system.snapshot(), before);
}

#[test]
fn a_plan_with_no_registered_adapter_is_rejected_before_capture() {
    let f = Fixture::new();
    let before = f.system.snapshot();

    // No ServiceStartType adapter is registered.
    let plan = vec![Mutation::new(
        MutationKind::ServiceStartType,
        "SysMain",
        4_u32.into(),
    )];

    let outcome = f.make().run(plan, "standard");

    assert!(!outcome.success);
    assert!(!f.journal.view().begun);
    assert_eq!(f.system.snapshot(), before);
}

#[test]
fn a_process_priority_mutation_with_no_pid_is_skipped_not_failed() {
    let f = Fixture::new();
    let process = FakeAdapter::new(MutationKind::ProcessPriority, &f.system);

    let plan = vec![Mutation::new(
        MutationKind::ProcessPriority,
        "",
        "high".into(),
    )];

    let outcome = f.make_with(&[&process]).run(plan, "standard");

    assert!(outcome.success);
    assert!(process.applied().is_empty());
}
