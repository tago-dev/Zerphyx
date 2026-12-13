//! RecoveryManager -- what the write-ahead journal was built for.
//! Port of `tests/unit/test_recovery_manager.cpp`, plus the policy guard.

use zerphyx_core::{
    ActionResult, AdapterRegistry, Mutation, MutationKind, MutationStatus, MutationValue,
    OptimizationSession, PolicyEngine, PolicyTable, RecoveryManager, RegistryTweak, SessionStatus,
    TargetGuard, Transaction, TweakValue,
};
use zerphyx_testkit::{
    FakeAdapter, FakeClock, FakeJournal, FakeSystem, PermitAll, RecordingLogSink,
};

struct Fixture {
    system: FakeSystem,
    power: FakeAdapter,
    registry: FakeAdapter,
    journal: FakeJournal,
    log: RecordingLogSink,
    clock: FakeClock,
}

impl Fixture {
    fn new() -> Self {
        let system = FakeSystem::new();
        Self {
            power: FakeAdapter::new(MutationKind::PowerPlan, &system),
            registry: FakeAdapter::new(MutationKind::RegistryValue, &system),
            system,
            journal: FakeJournal::new(),
            log: RecordingLogSink::new(),
            clock: FakeClock::default(),
        }
    }

    fn transaction(&self) -> Transaction<'_> {
        let mut adapters = AdapterRegistry::new();
        adapters.register(self.power.boxed());
        adapters.register(self.registry.boxed());
        Transaction::new(adapters, self.journal.boxed(), &self.log, &self.clock)
    }

    fn recover_with(&self, guard: &dyn TargetGuard) -> zerphyx_core::RecoveryReport {
        let mut transaction = self.transaction();
        RecoveryManager::new(guard, &self.log).recover_if_needed(&mut transaction)
    }

    fn recover(&self) -> zerphyx_core::RecoveryReport {
        self.recover_with(&PermitAll)
    }

    /// A session as recovery would find it: mutations recorded with their
    /// captured pre-state, both marked Applied, no commit record.
    fn crashed_session() -> OptimizationSession {
        OptimizationSession {
            id: "crashed-1".to_owned(),
            status: SessionStatus::Crashed,
            mutations: vec![
                Mutation {
                    kind: MutationKind::PowerPlan,
                    target: "active_scheme".to_owned(),
                    before: "balanced-guid".into(),
                    after: "high-performance-guid".into(),
                    existed_before: true,
                    status: MutationStatus::Applied,
                },
                Mutation {
                    kind: MutationKind::RegistryValue,
                    target: "reg:absent".to_owned(),
                    before: MutationValue::Absent,
                    after: 1_u32.into(),
                    existed_before: false,
                    status: MutationStatus::Applied,
                },
            ],
            ..OptimizationSession::default()
        }
    }

    fn crash_left_behind(&self) {
        self.system.seed("active_scheme", "high-performance-guid");
        self.system.seed("reg:absent", 1_u32);
    }
}

fn mentions(results: &[ActionResult], needle: &str) -> bool {
    results.iter().any(|r| r.message().contains(needle))
}

#[test]
fn no_incomplete_sessions_is_a_clean_noop() {
    let f = Fixture::new();
    let report = f.recover();

    assert!(report.clean());
    assert!(!report.anything_to_do());
    assert_eq!(report.sessions_recovered, 0);
}

#[test]
fn a_crashed_session_is_rolled_back_from_the_journal_alone() {
    let f = Fixture::new();
    f.crash_left_behind();
    f.journal
        .state()
        .incomplete
        .push(Fixture::crashed_session());

    let report = f.recover();

    assert!(report.clean());
    assert_eq!(report.sessions_found, 1);
    assert_eq!(report.sessions_recovered, 1);

    // Restored purely from journal contents -- no adapter held in-memory
    // state, because a fresh process would not have any. The exact scenario
    // v1 could not handle.
    assert_eq!(f.system.get("active_scheme"), "balanced-guid".into());
    assert!(!f.system.has("reg:absent"));

    // Closed as Recovered, not as a user restore.
    assert!(f.journal.view().committed);
    assert_eq!(f.journal.view().final_status, SessionStatus::Recovered);
}

// Recovery reverts a Captured mutation too. "Captured" in a journal means
// "not applied, OR applied and the mark never reached the disk"; the two are
// indistinguishable. Reverting the first costs nothing, skipping the second
// leaves the machine modified forever.
#[test]
fn a_session_that_crashed_before_applying_anything_is_reverted_harmlessly() {
    let f = Fixture::new();
    f.system.seed("active_scheme", "balanced-guid");
    let before = f.system.snapshot();

    let mut session = Fixture::crashed_session();
    for mutation in &mut session.mutations {
        mutation.status = MutationStatus::Captured;
    }
    f.journal.state().incomplete.push(session);

    let report = f.recover();

    assert!(report.clean());
    assert_eq!(report.sessions_recovered, 1);
    // It did revert -- pessimism is the point -- and changed nothing.
    assert_eq!(f.power.reverted(), ["active_scheme"]);
    assert_eq!(f.system.snapshot(), before);
}

#[test]
fn a_partially_applied_session_reverts_everything_that_could_be_live() {
    let f = Fixture::new();
    f.system.seed("active_scheme", "high-performance-guid");

    let mut session = Fixture::crashed_session();
    session.mutations[1].status = MutationStatus::Captured;
    f.journal.state().incomplete.push(session);

    let report = f.recover();

    assert!(report.clean());
    // Reverse order, and the Captured one is included.
    assert_eq!(f.registry.reverted(), ["reg:absent"]);
    assert_eq!(f.power.reverted(), ["active_scheme"]);
    assert_eq!(f.system.get("active_scheme"), "balanced-guid".into());
    assert!(!f.system.has("reg:absent"));
}

#[test]
fn a_failed_recovery_is_reported_not_hidden() {
    let f = Fixture::new();
    f.system.seed("active_scheme", "high-performance-guid");
    f.power
        .knobs()
        .fail_revert_for
        .insert("active_scheme".into());
    f.journal
        .state()
        .incomplete
        .push(Fixture::crashed_session());

    let report = f.recover();

    assert!(!report.clean());
    assert_eq!(report.sessions_failed, 1);
    assert!(mentions(&report.results, "Manual verification"));
}

// The crashed journal was written by a process that no longer exists. If
// recovery does not reopen it first, every write fails, the session never
// gets a commit record, and it is reverted again on every boot.
#[test]
fn a_recovered_session_is_reopened_and_closed_so_it_is_not_replayed() {
    let f = Fixture::new();
    f.crash_left_behind();
    f.journal
        .state()
        .incomplete
        .push(Fixture::crashed_session());

    let report = f.recover();

    assert!(report.clean());
    assert_eq!(f.journal.view().resumed, ["crashed-1"]);
    assert!(f.journal.view().committed);
}

#[test]
fn a_session_with_no_mutation_records_is_still_closed() {
    let f = Fixture::new();
    // Crashed between `begin` and `append_all`: nothing durable to undo.
    let session = OptimizationSession {
        id: "crashed-1".to_owned(),
        status: SessionStatus::Crashed,
        ..OptimizationSession::default()
    };
    f.journal.state().incomplete.push(session);

    let report = f.recover();

    assert!(report.clean());
    assert_eq!(report.sessions_recovered, 1);
    assert_eq!(f.journal.view().resumed, ["crashed-1"]);
    assert!(f.journal.view().committed);
}

#[test]
fn a_session_that_crashed_before_applying_anything_is_still_closed() {
    let f = Fixture::new();
    let mut session = Fixture::crashed_session();
    for mutation in &mut session.mutations {
        mutation.status = MutationStatus::Captured;
    }
    f.journal.state().incomplete.push(session);

    let report = f.recover();

    assert!(report.clean());
    assert_eq!(f.journal.view().resumed, ["crashed-1"]);
    assert!(f.journal.view().committed);
}

#[test]
fn a_journal_that_cannot_be_reopened_fails_loudly_instead_of_pretending() {
    let f = Fixture::new();
    f.system.seed("active_scheme", "high-performance-guid");
    f.journal
        .state()
        .incomplete
        .push(Fixture::crashed_session());
    f.journal.state().fail_resume_for.insert("crashed-1".into());

    let report = f.recover();

    assert!(!report.clean());
    assert_eq!(report.sessions_failed, 1);
    assert_eq!(report.sessions_recovered, 0);

    // Nothing was reverted: rolling back without being able to record it
    // would make the next start revert a second time.
    assert!(f.power.reverted().is_empty());
    assert_eq!(
        f.system.get("active_scheme"),
        "high-performance-guid".into()
    );
}

#[test]
fn multiple_crashed_sessions_are_all_processed() {
    let f = Fixture::new();
    f.crash_left_behind();
    f.journal
        .state()
        .incomplete
        .push(Fixture::crashed_session());

    let mut second = Fixture::crashed_session();
    second.id = "crashed-2".to_owned();
    for mutation in &mut second.mutations {
        mutation.status = MutationStatus::Captured;
    }
    f.journal.state().incomplete.push(second);

    let report = f.recover();

    assert_eq!(report.sessions_found, 2);
    assert_eq!(report.sessions_recovered, 2);
    assert!(report.clean());
}

// ---------------------------------------------------------------------------
// The policy guard: recovery never writes what the policy cannot produce.
// ---------------------------------------------------------------------------

const TWEAK_TARGET: &str = "HKEY_LOCAL_MACHINE\\SOFTWARE\\Test|SystemResponsiveness";

fn engine() -> PolicyEngine {
    let tweak = RegistryTweak {
        hive: "HKEY_LOCAL_MACHINE".to_owned(),
        sub_key: "SOFTWARE\\Test".to_owned(),
        value_name: "SystemResponsiveness".to_owned(),
        value: TweakValue::Dword(0),
        ..RegistryTweak::default()
    };
    PolicyEngine::new(PolicyTable::new(
        "hp-guid",
        ["WinDefend"],
        ["SysMain"],
        vec![tweak],
        [("Counter-Strike 2", "cs2.exe")],
    ))
}

fn registry_mutation(target: &str) -> Mutation {
    Mutation {
        kind: MutationKind::RegistryValue,
        target: target.to_owned(),
        before: 20_u32.into(),
        after: 0_u32.into(),
        existed_before: true,
        status: MutationStatus::Applied,
    }
}

#[test]
fn a_forged_journal_target_is_refused_and_the_rest_is_restored() {
    let f = Fixture::new();
    let forged = "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run|Payload";
    f.system.seed("active_scheme", "high-performance-guid");
    f.system.seed(TWEAK_TARGET, 0_u32);
    f.system.seed(forged, "attacker.exe");

    let session = OptimizationSession {
        id: "forged".to_owned(),
        mutations: vec![
            Fixture::crashed_session().mutations[0].clone(),
            registry_mutation(TWEAK_TARGET),
            // "Restore" an autorun entry, as an attacker writing the journal
            // would want LocalSystem to do.
            Mutation {
                before: "attacker.exe".into(),
                ..registry_mutation(forged)
            },
        ],
        ..OptimizationSession::default()
    };
    f.journal.state().incomplete.push(session);

    let report = f.recover_with(&engine());

    // Reported for manual verification, never silently "recovered".
    assert!(!report.clean());
    assert_eq!(report.sessions_failed, 1);
    assert!(mentions(&report.results, "Refused to revert"));
    assert!(f.log.contains("cannot produce this target"));

    // The forged target was never touched by the adapter...
    assert_eq!(f.registry.reverted(), [TWEAK_TARGET]);
    // ...and the legitimate mutations were still restored.
    assert_eq!(f.system.get(TWEAK_TARGET), MutationValue::Dword(20));
    assert_eq!(f.system.get("active_scheme"), "balanced-guid".into());

    // Closed as Failed, so it is not replayed on every boot.
    assert!(f.journal.view().committed);
    assert_eq!(f.journal.view().final_status, SessionStatus::Failed);
}

#[test]
fn a_legitimate_journal_passes_the_policy_guard() {
    let f = Fixture::new();
    f.system.seed("active_scheme", "high-performance-guid");
    f.system.seed(TWEAK_TARGET, 0_u32);

    let session = OptimizationSession {
        id: "legit".to_owned(),
        mutations: vec![
            Fixture::crashed_session().mutations[0].clone(),
            registry_mutation(TWEAK_TARGET),
        ],
        ..OptimizationSession::default()
    };
    f.journal.state().incomplete.push(session);

    let report = f.recover_with(&engine());

    assert!(report.clean());
    assert_eq!(f.system.get(TWEAK_TARGET), MutationValue::Dword(20));
    assert_eq!(f.system.get("active_scheme"), "balanced-guid".into());
}

// ---------------------------------------------------------------------------
// Ending sessions still active at start (R3 decision: an optimization never
// outlives the service).
// ---------------------------------------------------------------------------

struct DenyAll;

impl TargetGuard for DenyAll {
    fn permits(&self, _: &Mutation) -> bool {
        false
    }
}

impl Fixture {
    fn end_active_with(&self, guard: &dyn TargetGuard) -> zerphyx_core::RecoveryReport {
        let mut transaction = self.transaction();
        RecoveryManager::new(guard, &self.log).end_active_sessions(&mut transaction)
    }

    /// The crashed session's mutations, but committed as active.
    fn active_session() -> OptimizationSession {
        OptimizationSession {
            id: "active-1".to_owned(),
            status: SessionStatus::Committed,
            ..Self::crashed_session()
        }
    }
}

#[test]
fn no_active_session_means_nothing_to_end() {
    let f = Fixture::new();
    let report = f.end_active_with(&PermitAll);
    assert_eq!(report.sessions_found, 0);
    assert!(report.clean());
    assert!(f.journal.view().resumed.is_empty());
}

#[test]
fn an_active_session_is_restored_and_closed_as_restored() {
    let f = Fixture::new();
    f.crash_left_behind();
    f.journal.state().active.push(Fixture::active_session());

    let report = f.end_active_with(&PermitAll);

    assert_eq!(report.sessions_found, 1);
    assert_eq!(report.sessions_recovered, 1);
    assert!(report.clean(), "{:?}", report.results);
    // Reopened first, so the rollback's marks and commit can be written.
    assert_eq!(f.journal.view().resumed, vec!["active-1".to_owned()]);
    assert_eq!(f.journal.view().final_status, SessionStatus::Restored);
    assert_eq!(f.system.get("active_scheme"), "balanced-guid".into());
    assert!(!f.system.has("reg:absent"));
}

#[test]
fn ending_an_active_session_still_obeys_the_guard() {
    // The session comes from a file: a tampered journal must not become a
    // way to write arbitrary targets as LocalSystem.
    let f = Fixture::new();
    f.crash_left_behind();
    f.journal.state().active.push(Fixture::active_session());

    let report = f.end_active_with(&DenyAll);

    assert_eq!(report.sessions_failed, 1);
    assert!(f.power.reverted().is_empty());
    assert!(f.registry.reverted().is_empty());
    assert_eq!(f.journal.view().final_status, SessionStatus::Failed);
}

#[test]
fn an_active_session_that_cannot_be_reopened_is_left_for_the_next_start() {
    let f = Fixture::new();
    f.crash_left_behind();
    f.journal.state().active.push(Fixture::active_session());
    f.journal
        .state()
        .fail_resume_for
        .insert("active-1".to_owned());

    let report = f.end_active_with(&PermitAll);

    assert_eq!(report.sessions_failed, 1);
    assert!(mentions(&report.results, "next start"));
    // Nothing reverted without a journal to record it in.
    assert!(f.power.reverted().is_empty());
    assert_eq!(
        f.system.get("active_scheme"),
        "high-performance-guid".into()
    );
}
