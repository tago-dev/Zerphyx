//! Requests onto use cases. One host, one thread, one transaction at a time:
//! the pipe loop serializes every request that reaches it.
//!
//! Portable and free of Win32: every dependency is a core port, so the host
//! is tested against `zerphyx-testkit` fakes, on Linux too.

use zerphyx_core::{
    ActionResult, ActivateCompetitiveMode, AnalyzeEnvironment, BUILT_IN_PROFILES, GameProfile,
    LogSink, OptimizationSession, PolicyEngine, Privilege, ProcessQuery, RecoveryManager,
    RecoveryReport, RestoreSystem, SafetyValidator, SessionStatus, Transaction, TransactionOutcome,
};
use zerphyx_ipc::{Event, ProfileList, RejectReason, Request, Response, ServiceState, Status};

use crate::wire::{session_summary, transaction_report};

/// What the host needs besides its transaction. Borrowed: they outlive it.
#[derive(Clone, Copy)]
pub struct Ports<'a> {
    pub engine: &'a PolicyEngine,
    pub safety: &'a SafetyValidator,
    pub privilege: &'a dyn Privilege,
    pub processes: &'a dyn ProcessQuery,
    pub log: &'a dyn LogSink,
}

impl std::fmt::Debug for Ports<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ports").finish_non_exhaustive()
    }
}

/// The outcome of starting up: crashed transactions undone, then sessions
/// still active ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartReport {
    pub crashed: RecoveryReport,
    pub ended: RecoveryReport,
}

impl StartReport {
    #[must_use]
    pub fn clean(&self) -> bool {
        self.crashed.clean() && self.ended.clean()
    }

    /// As the `RecoveryCompleted` event reports it.
    #[must_use]
    pub fn event(&self) -> Event {
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        Event::RecoveryCompleted {
            found: count(self.crashed.sessions_found + self.ended.sessions_found),
            recovered: count(self.crashed.sessions_recovered + self.ended.sessions_recovered),
            failed: count(self.crashed.sessions_failed + self.ended.sessions_failed),
        }
    }
}

pub struct Host<'a> {
    ports: Ports<'a>,
    transaction: Transaction<'a>,
    selected: String,
    active: Option<OptimizationSession>,
}

impl std::fmt::Debug for Host<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host")
            .field("selected", &self.selected)
            .field("active", &self.active.as_ref().map(|s| &s.id))
            .finish_non_exhaustive()
    }
}

fn reject(reason: RejectReason, detail: impl Into<String>) -> Response {
    Response::Reject {
        reason,
        detail: detail.into(),
    }
}

impl<'a> Host<'a> {
    #[must_use]
    pub fn new(ports: Ports<'a>, transaction: Transaction<'a>) -> Self {
        Self {
            ports,
            transaction,
            selected: "standard".to_owned(),
            active: None,
        }
    }

    /// Before the pipe opens: undo what a crash left half-done, then end
    /// what is still active -- an optimization never outlives the service
    /// (MIGRATION.md, R3 decision). Both are guarded by the policy.
    pub fn start(&mut self) -> StartReport {
        let recovery = RecoveryManager::new(self.ports.engine, self.ports.log);
        let crashed = recovery.recover_if_needed(&mut self.transaction);
        let ended = recovery.end_active_sessions(&mut self.transaction);
        StartReport { crashed, ended }
    }

    #[must_use]
    pub fn status(&self) -> Status {
        Status {
            state: if self.active.is_some() {
                ServiceState::Active
            } else {
                ServiceState::Idle
            },
            selected_profile: self.selected.clone(),
            active_session: self.active.as_ref().map(session_summary),
        }
    }

    /// Answers one request that already passed the connection gate.
    pub fn handle(&mut self, request: Request) -> Response {
        match request {
            Request::GetStatus => Response::Status(self.status()),
            Request::ListProfiles => Response::ProfileList(ProfileList {
                profiles: BUILT_IN_PROFILES
                    .iter()
                    .map(|&name| name.to_owned())
                    .collect(),
                selected: self.selected.clone(),
            }),
            Request::SetProfile { name } => {
                match GameProfile::built_in(&name, self.ports.engine.policy()) {
                    Some(profile) => {
                        self.selected = profile.name;
                        Response::Ack
                    }
                    None => reject(RejectReason::UnknownProfile, format!("no profile '{name}'")),
                }
            }
            Request::ActivateProfile { name } => self.activate(&name),
            Request::Deactivate => self.deactivate(),
            Request::ForceRollback { session_id } => {
                if self.active.as_ref().is_some_and(|s| s.id == session_id) {
                    self.deactivate()
                } else {
                    // Sessions left by an earlier run are ended at start; the
                    // only live session there can be is the active one.
                    reject(
                        RejectReason::UnknownSession,
                        format!("'{session_id}' is not the active session"),
                    )
                }
            }
            Request::GetJournalHistory { .. } => reject(
                RejectReason::Internal,
                "journal history is not available yet",
            ),
            Request::Hello { .. } => reject(
                RejectReason::InvalidRequest,
                "Hello is answered by the connection, not the host",
            ),
        }
    }

    /// When the service stops: end the active session, if there is one,
    /// before the process goes -- an optimization never outlives the service
    /// (MIGRATION.md, R3 decision). Returns the rollback's answer, `None`
    /// when nothing was active.
    ///
    /// If the journal cannot be reopened the session stays recorded as
    /// active, and the next start ends it before the pipe opens; either way
    /// nothing optimized is left behind past the next start.
    pub fn stop(&mut self) -> Option<Response> {
        let id = self.active.as_ref()?.id.clone();
        self.ports
            .log
            .info(&format!("ending session {id} before the service stops"));
        let response = self.deactivate();
        match &response {
            Response::TransactionResult(report) if report.success && report.rollback_complete => {
                self.ports.log.info(&format!("session {id} ended"));
            }
            _ => self.ports.log.error(&format!(
                "session {id} was not fully ended before the service stopped; \
                 the next start rolls back what the journal still holds: {response:?}"
            )),
        }
        Some(response)
    }

    fn activate(&mut self, name: &str) -> Response {
        if let Some(active) = &self.active {
            return reject(
                RejectReason::InvalidRequest,
                format!(
                    "profile '{}' is already active (session {}); deactivate it first",
                    active.profile_name, active.id
                ),
            );
        }
        let Some(profile) = GameProfile::built_in(name, self.ports.engine.policy()) else {
            return reject(RejectReason::UnknownProfile, format!("no profile '{name}'"));
        };

        let Ports {
            engine,
            safety,
            privilege,
            processes,
            log,
        } = self.ports;
        let environment = AnalyzeEnvironment::new(privilege, processes, engine);
        let outcome = ActivateCompetitiveMode::new(engine, safety, environment, processes, log)
            .execute(&mut self.transaction, &profile);

        if outcome.success && outcome.session.status == SessionStatus::Committed {
            self.active = Some(outcome.session.clone());
        }
        Response::TransactionResult(transaction_report(&outcome))
    }

    fn deactivate(&mut self) -> Response {
        let Some(session) = self.active.take() else {
            return reject(RejectReason::InvalidRequest, "nothing is active");
        };

        // The commit that ended the activation closed the journal; reopen it
        // so the rollback's marks and its Restored record can be written.
        let resumed = self.transaction.journal_mut().resume(&session.id);
        if !resumed.success() {
            let detail = format!(
                "could not reopen the journal of session {}: {}",
                session.id,
                resumed.message()
            );
            self.active = Some(session);
            return reject(RejectReason::Internal, detail);
        }

        let outcome = if session.applied_count() == 0 {
            // RestoreSystem has nothing to undo and would leave the journal
            // open; close it here, or the next start finds it still active.
            self.close_with_nothing_to_undo(session)
        } else {
            RestoreSystem::new(self.ports.log).execute(&mut self.transaction, session)
        };
        // A rollback that did not complete is closed as Failed and reported
        // loudly; it is not active any more either way.
        Response::TransactionResult(transaction_report(&outcome))
    }

    fn close_with_nothing_to_undo(
        &mut self,
        mut session: OptimizationSession,
    ) -> TransactionOutcome {
        let committed = self
            .transaction
            .journal_mut()
            .commit(SessionStatus::Restored);
        session.status = SessionStatus::Restored;
        TransactionOutcome {
            success: committed.success(),
            status: SessionStatus::Restored,
            session,
            rolled_back: false,
            rollback_complete: true,
            results: vec![
                committed,
                ActionResult::ok("restore", "Nothing to restore.").with_new("noop"),
            ],
        }
    }
}
