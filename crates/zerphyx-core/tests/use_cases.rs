//! Application layer. Port of `tests/unit/test_use_cases.cpp` (itself ported
//! from `tests/unit/application/test_use_cases.py`).

use zerphyx_core::{
    ActivateCompetitiveMode, AdapterRegistry, AnalyzeEnvironment, DetectedProcess, GameProfile,
    MutationKind, OptimizationSession, PolicyEngine, PolicyTable, RegistryTweak, RestoreSystem,
    SafetyValidator, Transaction,
};
use zerphyx_testkit::{
    FakeAdapter, FakeClock, FakeJournal, FakePrivilege, FakeProcessQuery, FakeSystem,
    RecordingLogSink,
};

struct Fixture {
    system: FakeSystem,
    power: FakeAdapter,
    priority: FakeAdapter,
    timer: FakeAdapter,
    journal: FakeJournal,
    log: RecordingLogSink,
    clock: FakeClock,
    privilege: FakePrivilege,
    processes: FakeProcessQuery,
    engine: PolicyEngine,
    safety: SafetyValidator,
}

impl Fixture {
    fn new() -> Self {
        let system = FakeSystem::new();
        system.seed("active_scheme", "balanced-guid");
        system.seed("system", 156_250_u32);
        Self {
            power: FakeAdapter::new(MutationKind::PowerPlan, &system),
            priority: FakeAdapter::new(MutationKind::ProcessPriority, &system),
            timer: FakeAdapter::new(MutationKind::TimerResolution, &system),
            system,
            journal: FakeJournal::new(),
            log: RecordingLogSink::new(),
            clock: FakeClock::default(),
            privilege: FakePrivilege::default(),
            processes: FakeProcessQuery::default(),
            engine: PolicyEngine::new(PolicyTable::new(
                "hp-guid",
                ["WinDefend"],
                ["SysMain"],
                Vec::<RegistryTweak>::new(),
                [("Counter-Strike 2", "cs2.exe")],
            )),
            safety: SafetyValidator::new(["WinDefend"], ["SysMain"], Vec::new()),
        }
    }

    fn transaction(&self) -> Transaction<'_> {
        let mut adapters = AdapterRegistry::new();
        adapters.register(self.power.boxed());
        adapters.register(self.priority.boxed());
        adapters.register(self.timer.boxed());
        Transaction::new(adapters, self.journal.boxed(), &self.log, &self.clock)
    }

    fn environment(&self) -> AnalyzeEnvironment<'_> {
        AnalyzeEnvironment::new(&self.privilege, &self.processes, &self.engine)
    }

    fn activate_with<'a>(&'a self, safety: &'a SafetyValidator) -> ActivateCompetitiveMode<'a> {
        ActivateCompetitiveMode::new(
            &self.engine,
            safety,
            self.environment(),
            &self.processes,
            &self.log,
        )
    }

    fn activate(&self) -> ActivateCompetitiveMode<'_> {
        self.activate_with(&self.safety)
    }
}

#[test]
fn environment_validation_passes_when_elevated() {
    let f = Fixture::new();
    assert!(f.environment().validate().success());
}

#[test]
fn environment_validation_requires_elevation() {
    let f = Fixture {
        privilege: FakePrivilege { elevated: false },
        ..Fixture::new()
    };
    let result = f.environment().validate();

    assert!(!result.success());
    assert!(result.message().contains("Administrator"));
}

#[test]
fn game_detection_with_no_game_running() {
    let f = Fixture::new();
    let result = f.environment().detect_game();

    assert!(result.success());
    assert!(result.message().contains("No supported game"));
}

#[test]
fn game_detection_resolves_the_friendly_name() {
    let mut f = Fixture::new();
    f.processes.detected = Some(DetectedProcess {
        pid: 4321,
        executable: "cs2.exe".to_owned(),
    });
    let result = f.environment().detect_game();

    assert!(result.success());
    assert_eq!(result.new_value(), Some("Counter-Strike 2"));
    assert!(result.message().contains("4321"));
}

#[test]
fn activation_aborts_before_the_journal_when_not_elevated() {
    let f = Fixture {
        privilege: FakePrivilege { elevated: false },
        ..Fixture::new()
    };
    let before = f.system.snapshot();

    let outcome = f
        .activate()
        .execute(&mut f.transaction(), &GameProfile::standard());

    assert!(!outcome.success);
    assert!(!f.journal.view().begun);
    assert_eq!(f.system.snapshot(), before);
}

#[test]
fn activation_aborts_when_safety_validation_fails() {
    let f = Fixture::new();
    // A policy that marks a critical service as tunable.
    let unsafe_policy = SafetyValidator::new(["WinDefend"], ["WinDefend"], Vec::new());
    let before = f.system.snapshot();

    let outcome = f
        .activate_with(&unsafe_policy)
        .execute(&mut f.transaction(), &GameProfile::standard());

    assert!(!outcome.success);
    assert!(!f.journal.view().begun);
    assert_eq!(f.system.snapshot(), before);
}

#[test]
fn activation_binds_the_priority_mutation_to_a_live_pid() {
    let mut f = Fixture::new();
    f.processes.detected = Some(DetectedProcess {
        pid: 4321,
        executable: "cs2.exe".to_owned(),
    });

    let outcome = f
        .activate()
        .execute(&mut f.transaction(), &GameProfile::standard());

    assert!(outcome.success);
    assert_eq!(f.priority.applied(), ["4321"]);
}

#[test]
fn activation_with_no_game_running_skips_priority_but_still_succeeds() {
    let f = Fixture::new();

    let outcome = f
        .activate()
        .execute(&mut f.transaction(), &GameProfile::standard());

    assert!(outcome.success);
    assert!(f.priority.applied().is_empty());
    assert_eq!(f.power.applied(), ["active_scheme"]);
}

#[test]
fn activation_refuses_a_service_outside_the_policy_table() {
    // A custom profile naming a service the policy never lists. Applying it
    // would create a change recovery is not allowed to revert.
    let f = Fixture::new();
    let before = f.system.snapshot();
    let profile = GameProfile {
        name: "custom".to_owned(),
        disable_services: vec!["Spooler".to_owned()],
        ..GameProfile::standard()
    };

    let outcome = f.activate().execute(&mut f.transaction(), &profile);

    assert!(!outcome.success);
    assert!(!f.journal.view().begun);
    assert!(
        outcome
            .results
            .iter()
            .any(|r| r.message().contains("outside the policy table"))
    );
    assert_eq!(f.system.snapshot(), before);
}

#[test]
fn restoring_a_session_with_nothing_applied_is_a_noop() {
    let f = Fixture::new();
    let session = OptimizationSession {
        id: "empty".to_owned(),
        ..OptimizationSession::default()
    };

    let outcome = RestoreSystem::new(&f.log).execute(&mut f.transaction(), session);

    assert!(outcome.success);
    assert_eq!(
        outcome.results.last().and_then(|r| r.new_value()),
        Some("noop")
    );
}

#[test]
fn activate_then_restore_returns_the_system_to_its_starting_state() {
    let f = Fixture::new();
    let before = f.system.snapshot();
    let mut transaction = f.transaction();

    let activated = f
        .activate()
        .execute(&mut transaction, &GameProfile::standard());
    assert!(activated.success);
    assert_ne!(f.system.snapshot(), before);

    let restored = RestoreSystem::new(&f.log).execute(&mut transaction, activated.session);

    assert!(restored.success);
    assert_eq!(f.system.snapshot(), before);
}
