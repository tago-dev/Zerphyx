//! The host against `zerphyx-testkit` fakes: every request, start-up, and
//! the active-session bookkeeping. Portable: runs on Linux too.

// Helpers outside `#[test]` bodies abort on an unexpected answer.
#![allow(clippy::panic)]

use zerphyx_core::{
    AdapterRegistry, Mutation, MutationKind, MutationStatus, OptimizationSession, PolicyEngine,
    PolicyTable, RegistryTweak, SafetyValidator, SessionStatus, Transaction,
};
use zerphyx_ipc::{Event, RejectReason, Request, Response, ServiceState, SessionState};
use zerphyx_testkit::{
    FakeAdapter, FakeClock, FakeJournal, FakePrivilege, FakeProcessQuery, FakeSystem,
    RecordingLogSink,
};
use zerphyxd::host::{Host, Ports};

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

    fn host(&self) -> Host<'_> {
        let mut adapters = AdapterRegistry::new();
        adapters.register(self.power.boxed());
        adapters.register(self.priority.boxed());
        adapters.register(self.timer.boxed());
        let transaction = Transaction::new(adapters, self.journal.boxed(), &self.log, &self.clock);
        Host::new(
            Ports {
                engine: &self.engine,
                safety: &self.safety,
                privilege: &self.privilege,
                processes: &self.processes,
                log: &self.log,
            },
            transaction,
        )
    }
}

fn activate(name: &str) -> Request {
    Request::ActivateProfile {
        name: name.to_owned(),
    }
}

fn rejected(response: &Response, reason: RejectReason) -> bool {
    matches!(response, Response::Reject { reason: r, .. } if *r == reason)
}

fn report(response: Response) -> zerphyx_ipc::TransactionReport {
    match response {
        Response::TransactionResult(report) => report,
        other => panic!("expected a transaction result, got {other:?}"),
    }
}

#[test]
fn a_fresh_host_is_idle_on_the_standard_profile() {
    let f = Fixture::new();
    let mut host = f.host();
    let Response::Status(status) = host.handle(Request::GetStatus) else {
        panic!("no status");
    };
    assert_eq!(status.state, ServiceState::Idle);
    assert_eq!(status.selected_profile, "standard");
    assert!(status.active_session.is_none());

    let Response::ProfileList(list) = host.handle(Request::ListProfiles) else {
        panic!("no profile list");
    };
    assert_eq!(list.profiles, ["standard", "ultra"]);
}

#[test]
fn set_profile_accepts_built_ins_only() {
    let f = Fixture::new();
    let mut host = f.host();
    assert_eq!(
        host.handle(Request::SetProfile {
            name: "ULTRA".to_owned()
        }),
        Response::Ack
    );
    assert_eq!(host.status().selected_profile, "ultra");

    let refused = host.handle(Request::SetProfile {
        name: "custom".to_owned(),
    });
    assert!(
        rejected(&refused, RejectReason::UnknownProfile),
        "{refused:?}"
    );
    assert_eq!(host.status().selected_profile, "ultra");
}

#[test]
fn activate_then_deactivate_round_trips_the_machine() {
    let f = Fixture::new();
    let mut host = f.host();

    let activated = report(host.handle(activate("standard")));
    assert!(activated.success, "{:?}", activated.results);
    assert_eq!(activated.session.state, SessionState::Committed);
    assert_eq!(f.system.get("active_scheme"), "hp-guid".into());

    let status = host.status();
    assert_eq!(status.state, ServiceState::Active);
    assert_eq!(
        status.active_session.map(|s| s.id),
        Some(activated.session.id.clone())
    );

    let restored = report(host.handle(Request::Deactivate));
    assert!(restored.success, "{:?}", restored.results);
    assert!(restored.rollback_complete);
    assert_eq!(restored.session.state, SessionState::Restored);
    assert_eq!(f.system.get("active_scheme"), "balanced-guid".into());
    // The journal was reopened before the rollback wrote to it.
    assert_eq!(f.journal.view().resumed, vec![activated.session.id]);
    assert_eq!(f.journal.view().final_status, SessionStatus::Restored);
    assert_eq!(host.status().state, ServiceState::Idle);
}

#[test]
fn a_second_activation_is_refused_while_one_is_active() {
    let f = Fixture::new();
    let mut host = f.host();
    assert!(report(host.handle(activate("standard"))).success);

    let again = host.handle(activate("standard"));
    assert!(rejected(&again, RejectReason::InvalidRequest), "{again:?}");
    assert_eq!(f.power.applied().len(), 1, "nothing applied twice");
}

#[test]
fn deactivating_with_nothing_active_is_refused() {
    let f = Fixture::new();
    let mut host = f.host();
    assert!(rejected(
        &host.handle(Request::Deactivate),
        RejectReason::InvalidRequest
    ));
}

#[test]
fn an_unknown_profile_is_refused_before_anything_runs() {
    let f = Fixture::new();
    let mut host = f.host();
    // "competitive" is the mode, not a profile name.
    let refused = host.handle(activate("competitive"));
    assert!(
        rejected(&refused, RejectReason::UnknownProfile),
        "{refused:?}"
    );
    assert!(!f.journal.view().begun);
}

#[test]
fn a_failed_activation_leaves_nothing_active() {
    let f = Fixture {
        privilege: FakePrivilege { elevated: false },
        ..Fixture::new()
    };
    let mut host = f.host();
    let failed = report(host.handle(activate("standard")));
    assert!(!failed.success);
    assert!(
        failed
            .results
            .iter()
            .any(|r| r.message.contains("Administrator"))
    );
    assert_eq!(host.status().state, ServiceState::Idle);
    assert!(f.power.applied().is_empty());
}

#[test]
fn force_rollback_only_knows_the_active_session() {
    let f = Fixture::new();
    let mut host = f.host();
    let unknown = host.handle(Request::ForceRollback {
        session_id: "nope".to_owned(),
    });
    assert!(rejected(&unknown, RejectReason::UnknownSession));

    let id = report(host.handle(activate("standard"))).session.id;
    let restored = report(host.handle(Request::ForceRollback { session_id: id }));
    assert!(restored.success);
    assert_eq!(host.status().state, ServiceState::Idle);
}

#[test]
fn hello_and_history_are_not_the_hosts_to_answer() {
    let f = Fixture::new();
    let mut host = f.host();
    assert!(rejected(
        &host.handle(Request::Hello {
            protocol_version: 1
        }),
        RejectReason::InvalidRequest
    ));
    assert!(rejected(
        &host.handle(Request::GetJournalHistory { limit: 5 }),
        RejectReason::Internal
    ));
}

#[test]
fn start_ends_a_session_left_active_by_the_previous_run() {
    // What a reboot looks like to the service: the journal says an
    // optimization is on. It must not outlive the service (R3 decision).
    let f = Fixture::new();
    f.system.seed("active_scheme", "hp-guid");
    f.journal.state().active.push(OptimizationSession {
        id: "left-over".to_owned(),
        profile_name: "standard".to_owned(),
        status: SessionStatus::Committed,
        started_unix: 1,
        mutations: vec![Mutation {
            kind: MutationKind::PowerPlan,
            target: "active_scheme".to_owned(),
            before: "balanced-guid".into(),
            after: "hp-guid".into(),
            existed_before: true,
            status: MutationStatus::Applied,
        }],
    });

    let mut host = f.host();
    let start = host.start();

    assert!(start.clean(), "{start:?}");
    assert_eq!(start.ended.sessions_found, 1);
    assert_eq!(start.ended.sessions_recovered, 1);
    assert_eq!(f.system.get("active_scheme"), "balanced-guid".into());
    assert_eq!(f.journal.view().final_status, SessionStatus::Restored);
    assert_eq!(
        start.event(),
        Event::RecoveryCompleted {
            found: 1,
            recovered: 1,
            failed: 0
        }
    );
    assert_eq!(host.status().state, ServiceState::Idle);
}

#[test]
fn start_with_a_clean_journal_does_nothing() {
    let f = Fixture::new();
    let mut host = f.host();
    let start = host.start();
    assert!(start.clean());
    assert_eq!(
        start.event(),
        Event::RecoveryCompleted {
            found: 0,
            recovered: 0,
            failed: 0
        }
    );
    assert!(f.journal.view().resumed.is_empty());
}

#[test]
fn stopping_ends_the_active_session() {
    let f = Fixture::new();
    let mut host = f.host();
    let activated = report(host.handle(activate("standard")));
    assert!(activated.success, "{:?}", activated.results);
    assert_eq!(f.system.get("active_scheme"), "hp-guid".into());

    let Some(stopped) = host.stop() else {
        panic!("an active session must be ended at stop");
    };
    let stopped = report(stopped);
    assert!(stopped.success, "{:?}", stopped.results);
    assert!(stopped.rollback_complete);
    assert_eq!(stopped.session.id, activated.session.id);
    // An optimization never outlives the service.
    assert_eq!(f.system.get("active_scheme"), "balanced-guid".into());
    assert_eq!(f.journal.view().final_status, SessionStatus::Restored);
    assert_eq!(host.status().state, ServiceState::Idle);
}

#[test]
fn stopping_with_nothing_active_touches_nothing() {
    let f = Fixture::new();
    let mut host = f.host();
    assert!(host.stop().is_none());
    assert!(f.power.applied().is_empty());
    assert!(f.journal.view().resumed.is_empty());
}
