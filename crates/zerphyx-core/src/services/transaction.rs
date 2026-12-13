//! The transactional engine -- the core of v2.
//!
//! ```text
//! 1. plan()      PolicyEngine produced the ordered mutation vector
//! 2. capture()   each adapter fills `before`. Read-only. Nothing changed.
//! 3. persist()   journal.begin() + append_all() + flush
//!                <-- POINT OF NO RETURN. Every pre-state is now durable.
//! 4. apply()     execute each mutation; mark() + flush after each
//! 5. verify()    re-read live state, compare against `after`
//! 6. commit()    journal.commit()
//! ```
//!
//! Failure anywhere in 4, 5 or 6 triggers a rollback: walk backward, revert
//! every applied mutation, mark each `Reverted`. No partial application is
//! ever left in place.

use std::collections::BTreeMap;

use crate::{
    ActionResult, Clock, Journal, LogSink, Mutation, MutationAdapter, MutationKind, MutationStatus,
    OptimizationSession, SessionStatus,
};

/// Maps each [`MutationKind`] to the adapter that executes it.
#[derive(Default)]
pub struct AdapterRegistry {
    adapters: BTreeMap<MutationKind, Box<dyn MutationAdapter>>,
}

impl std::fmt::Debug for AdapterRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdapterRegistry")
            .field("kinds", &self.adapters.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl AdapterRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `adapter` for its kind, replacing any previous one.
    pub fn register(&mut self, adapter: Box<dyn MutationAdapter>) {
        self.adapters.insert(adapter.kind(), adapter);
    }

    fn find_mut(&mut self, kind: MutationKind) -> Option<&mut (dyn MutationAdapter + 'static)> {
        self.adapters.get_mut(&kind).map(AsMut::as_mut)
    }

    /// Kinds in `plan` with no registered adapter, deduplicated, in plan order.
    #[must_use]
    pub fn missing_for(&self, plan: &[Mutation]) -> Vec<MutationKind> {
        let mut missing = Vec::new();
        for mutation in plan {
            if !self.adapters.contains_key(&mutation.kind) && !missing.contains(&mutation.kind) {
                missing.push(mutation.kind);
            }
        }
        missing
    }
}

/// Which mutations a rollback walks over.
///
/// The two callers know different things. A rollback inside a live
/// transaction has the true status of every mutation. A rollback driven by a
/// journal read off the disk does not: the journal is written after the
/// fact, so its last mark may be one step behind what happened to the
/// machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RollbackScope {
    /// Only what is recorded as Applied or Verified. Correct when the status
    /// comes from this process's own memory.
    AppliedOnly,
    /// Everything not already reverted, whatever the recorded status.
    /// Correct -- and necessary -- when the status comes from a journal
    /// written by a process that died.
    Pessimistic,
}

/// Result of a transaction or a rollback.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionOutcome {
    pub success: bool,
    pub status: SessionStatus,
    pub session: OptimizationSession,
    pub results: Vec<ActionResult>,

    /// A failure occurred and a rollback ran.
    pub rolled_back: bool,

    /// The rollback restored everything. `rolled_back && !rollback_complete`
    /// is the case that demands manual intervention.
    pub rollback_complete: bool,
}

impl Default for TransactionOutcome {
    fn default() -> Self {
        Self {
            success: false,
            status: SessionStatus::Failed,
            session: OptimizationSession::default(),
            results: Vec::new(),
            rolled_back: false,
            rollback_complete: false,
        }
    }
}

impl TransactionOutcome {
    fn failed(&mut self, plan: Vec<Mutation>) {
        self.success = false;
        self.status = SessionStatus::Failed;
        self.session.status = SessionStatus::Failed;
        self.session.mutations = plan;
    }
}

/// Decides, during a rollback driven by a journal, whether a mutation may be
/// reverted. See [`TargetGuard`](crate::TargetGuard).
pub type RevertPermit<'p> = &'p dyn Fn(&Mutation) -> bool;

/// Executes plans against the registered adapters.
pub struct Transaction<'a> {
    adapters: AdapterRegistry,
    journal: Box<dyn Journal>,
    log: &'a dyn LogSink,
    clock: &'a dyn Clock,
}

impl std::fmt::Debug for Transaction<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transaction")
            .field("adapters", &self.adapters)
            .finish_non_exhaustive()
    }
}

impl<'a> Transaction<'a> {
    #[must_use]
    pub fn new(
        adapters: AdapterRegistry,
        journal: Box<dyn Journal>,
        log: &'a dyn LogSink,
        clock: &'a dyn Clock,
    ) -> Self {
        Self {
            adapters,
            journal,
            log,
            clock,
        }
    }

    /// The journal, for recovery: it lists incomplete sessions and reopens
    /// them before reverting.
    pub fn journal_mut(&mut self) -> &mut dyn Journal {
        self.journal.as_mut()
    }

    /// Writes a status mark whose failure is not fatal at this point (during
    /// a rollback, or after a mutation already failed). It is still logged:
    /// no journal failure is ever silently dropped.
    fn mark_or_log(&mut self, index: usize, status: MutationStatus, target: &str) {
        let marked = self.journal.mark(index, status);
        if !marked.success() {
            self.log.warning(&format!(
                "Could not journal {status} for '{target}': {}",
                marked.message()
            ));
        }
    }

    /// Commit on a path that has already failed. Logged, not fatal: the
    /// outcome is a failure either way, and an uncommitted journal is safe
    /// because recovery replays it pessimistically.
    fn commit_or_log(&mut self, status: SessionStatus) {
        let committed = self.journal.commit(status);
        if !committed.success() {
            self.log.warning(&format!(
                "Could not commit the journal as {status}: {}",
                committed.message()
            ));
        }
    }

    // -----------------------------------------------------------------------
    // Phase 2 -- capture. Read-only by contract.
    // -----------------------------------------------------------------------
    fn capture_all(
        &mut self,
        plan: &mut [Mutation],
        results: &mut Vec<ActionResult>,
    ) -> ActionResult {
        for mutation in plan.iter_mut() {
            let Some(adapter) = self.adapters.find_mut(mutation.kind) else {
                return ActionResult::fail(
                    "capture",
                    format!("no adapter registered for {}", mutation.kind),
                );
            };

            let result = adapter.capture(mutation);
            let ok = result.success();
            let message = result.message().to_owned();
            results.push(result);
            if !ok {
                // We cannot guarantee we know how to undo this mutation.
                // Abort before the journal exists -- nothing has been written
                // and nothing has been changed.
                return ActionResult::fail(
                    "capture",
                    format!(
                        "Failed to capture pre-state for '{}': {message}",
                        mutation.target
                    ),
                );
            }
            mutation.status = MutationStatus::Captured;
        }
        ActionResult::ok("capture", "Captured pre-state for all mutations")
    }

    // -----------------------------------------------------------------------
    // Phase 4 -- apply. The journal is durable from here on.
    // -----------------------------------------------------------------------
    fn apply_all(&mut self, plan: &mut [Mutation], results: &mut Vec<ActionResult>) -> bool {
        for (index, mutation) in plan.iter_mut().enumerate() {
            // A ProcessPriority entry with no PID means no game was running at
            // activation time. Skipped, not failed -- the watcher applies
            // priority later when a game starts.
            if mutation.kind == MutationKind::ProcessPriority && mutation.target.is_empty() {
                results.push(ActionResult::ok(
                    "process_priority",
                    "No game process detected; priority mutation skipped",
                ));
                continue;
            }

            let Some(adapter) = self.adapters.find_mut(mutation.kind) else {
                // Unreachable after the coverage check in `run`, but a
                // missing adapter is a failure, never a panic.
                results.push(ActionResult::fail(
                    "apply",
                    format!("no adapter registered for {}", mutation.kind),
                ));
                return false;
            };

            let result = adapter.apply(mutation);
            let ok = result.success();
            let message = result.message().to_owned();
            results.push(result);

            if !ok {
                mutation.status = MutationStatus::Failed;
                self.mark_or_log(index, MutationStatus::Failed, &mutation.target);
                self.log.error(&format!(
                    "Apply failed for '{}': {message}",
                    mutation.target
                ));
                return false;
            }

            mutation.status = MutationStatus::Applied;

            // Durable after EVERY apply. If the process dies on the next
            // instruction, recovery must know this one landed.
            let marked = self.journal.mark(index, MutationStatus::Applied);
            if !marked.success() {
                results.push(marked);
                self.log.error(&format!(
                    "Journal mark failed after applying '{}'; treating as transaction failure",
                    mutation.target
                ));
                return false;
            }
        }
        true
    }

    // -----------------------------------------------------------------------
    // Phase 5 -- verify.
    // -----------------------------------------------------------------------
    fn verify_all(&mut self, plan: &mut [Mutation], results: &mut Vec<ActionResult>) -> bool {
        for (index, mutation) in plan.iter_mut().enumerate() {
            if mutation.status != MutationStatus::Applied {
                continue;
            }

            let Some(adapter) = self.adapters.find_mut(mutation.kind) else {
                results.push(ActionResult::fail(
                    "verify",
                    format!("no adapter registered for {}", mutation.kind),
                ));
                return false;
            };

            let result = adapter.verify(mutation);
            let ok = result.success();
            let message = result.message().to_owned();
            results.push(result);

            if !ok {
                mutation.status = MutationStatus::Failed;
                self.mark_or_log(index, MutationStatus::Failed, &mutation.target);
                self.log.error(&format!(
                    "Verify failed for '{}': {message}",
                    mutation.target
                ));
                return false;
            }

            mutation.status = MutationStatus::Verified;

            // The one journal write that may fail without aborting.
            //
            // The journal still says Applied. If the process dies now,
            // recovery reverts a mutation that was actually fine --
            // pessimistic but correct. Aborting instead would roll back a
            // fully applied and verified optimization for no safety gain.
            //
            // Logged rather than discarded: a journal that cannot write here
            // will probably fail to commit too, and that IS fatal.
            let marked = self.journal.mark(index, MutationStatus::Verified);
            if !marked.success() {
                self.log.warning(&format!(
                    "Could not journal Verified for '{}'; journal remains at Applied (recoverable). {}",
                    mutation.target,
                    marked.message()
                ));
                results.push(marked);
            }
        }
        true
    }

    // -----------------------------------------------------------------------
    // Rollback -- reverse order.
    // -----------------------------------------------------------------------
    fn rollback(
        &mut self,
        plan: &mut [Mutation],
        results: &mut Vec<ActionResult>,
        scope: RollbackScope,
        permit: Option<RevertPermit<'_>>,
    ) -> bool {
        let mut complete = true;

        // The last thing applied is the first thing undone.
        for (index, mutation) in plan.iter_mut().enumerate().rev() {
            let revert_this = match scope {
                RollbackScope::Pessimistic => mutation.may_be_live(),
                RollbackScope::AppliedOnly => mutation.is_applied(),
            };
            if !revert_this {
                continue;
            }

            if let Some(permit) = permit
                && !permit(mutation)
            {
                complete = false;
                let message = format!(
                    "Refused to revert {} '{}': the policy table cannot produce this target",
                    mutation.kind, mutation.target
                );
                self.log.error(&message);
                results.push(ActionResult::fail("rollback", message));
                continue;
            }

            let Some(adapter) = self.adapters.find_mut(mutation.kind) else {
                complete = false;
                results.push(ActionResult::fail(
                    "rollback",
                    format!("no adapter to revert {}", mutation.kind),
                ));
                continue;
            };

            let result = adapter.revert(mutation);
            let ok = result.success();
            let message = result.message().to_owned();
            results.push(result);

            if ok {
                mutation.status = MutationStatus::Reverted;
                self.mark_or_log(index, MutationStatus::Reverted, &mutation.target);
            } else {
                // Keep going. One failed revert must not strand the remaining
                // mutations -- partial restoration beats none, and the
                // failure is reported so the user can act.
                complete = false;
                mutation.status = MutationStatus::Failed;
                self.mark_or_log(index, MutationStatus::Failed, &mutation.target);
                self.log.error(&format!(
                    "Rollback failed for '{}': {message}",
                    mutation.target
                ));
            }
        }

        complete
    }

    /// Rolls back after a failure in phases 4–6 and fills the outcome.
    fn abort_with_rollback(
        &mut self,
        mut plan: Vec<Mutation>,
        outcome: &mut TransactionOutcome,
        what_failed: &str,
    ) {
        outcome.rolled_back = true;
        outcome.rollback_complete = self.rollback(
            &mut plan,
            &mut outcome.results,
            RollbackScope::AppliedOnly,
            None,
        );
        outcome.failed(plan);

        outcome.results.push(if outcome.rollback_complete {
            ActionResult::fail(
                "transaction",
                format!(
                    "{what_failed}; rollback completed. System restored to pre-transaction state."
                ),
            )
        } else {
            ActionResult::fail(
                "transaction",
                format!("{what_failed} and rollback FAILED. Manual verification required."),
            )
        });
    }

    /// Runs all six phases. `plan` is consumed.
    pub fn run(&mut self, mut plan: Vec<Mutation>, profile_name: &str) -> TransactionOutcome {
        let mut outcome = TransactionOutcome::default();
        outcome.session.id = self.clock.new_session_id();
        outcome.session.profile_name = profile_name.to_owned();
        outcome.session.started_unix = self.clock.now_unix();

        // Phase 1 already happened (PolicyEngine). Confirm every mutation can
        // be executed before touching anything.
        let missing = self.adapters.missing_for(&plan);
        if !missing.is_empty() {
            let kinds: Vec<&str> = missing.iter().map(|k| k.as_str()).collect();
            outcome.results.push(ActionResult::fail(
                "plan",
                format!("No adapter registered for: {}", kinds.join(", ")),
            ));
            outcome.failed(plan);
            return outcome;
        }

        // Phase 2 -- capture. Nothing is durable and nothing has changed, so
        // any failure here is a clean abort.
        let captured = self.capture_all(&mut plan, &mut outcome.results);
        if !captured.success() {
            outcome.results.push(captured);
            outcome.failed(plan);
            self.log
                .error("Capture failed; aborting before journal. Nothing was changed.");
            return outcome;
        }

        // Phase 3 -- persist. THE POINT OF NO RETURN.
        let began = self.journal.begin(&outcome.session.id, profile_name);
        if !began.success() {
            outcome.results.push(began);
            outcome.failed(plan);
            self.log
                .error("Journal begin failed; aborting. Nothing was changed.");
            return outcome;
        }

        let appended = self.journal.append_all(&plan);
        if !appended.success() {
            outcome.results.push(appended);
            self.commit_or_log(SessionStatus::Failed);
            outcome.failed(plan);
            self.log
                .error("Journal append failed; aborting. Nothing was changed.");
            return outcome;
        }

        self.log.info(&format!(
            "Journal durable for session {}; beginning apply phase",
            outcome.session.id
        ));

        // Phases 4 and 5.
        let applied = self.apply_all(&mut plan, &mut outcome.results);
        let verified = applied && self.verify_all(&mut plan, &mut outcome.results);

        if !verified {
            self.abort_with_rollback(plan, &mut outcome, "Optimization aborted");
            self.commit_or_log(SessionStatus::Failed);
            return outcome;
        }

        // Phase 6 -- commit.
        let committed = self.journal.commit(SessionStatus::Committed);
        let commit_ok = committed.success();
        let commit_message = committed.message().to_owned();
        outcome.results.push(committed);

        if !commit_ok {
            // Reporting failure while leaving the system modified would break
            // the all-or-nothing guarantee: the user is told it failed, but
            // every mutation stays in place until the next service start
            // replays the uncommitted journal. Roll back now instead. The
            // journal stays uncommitted, so recovery still finds it -- but
            // every mutation is then marked Reverted and replay is a no-op.
            self.log.error(&format!(
                "Journal commit failed; rolling back to preserve all-or-nothing. {commit_message}"
            ));
            self.abort_with_rollback(plan, &mut outcome, "Could not commit the journal");
            return outcome;
        }

        outcome.success = true;
        outcome.status = SessionStatus::Committed;
        outcome.session.status = SessionStatus::Committed;
        outcome.session.mutations = plan;

        self.log.info(&format!(
            "Transaction committed for session {}",
            outcome.session.id
        ));
        outcome
    }

    /// Deliberate rollback of a committed session (the user turns
    /// Competitive Mode off).
    ///
    /// Always pessimistic: every caller reaches this with a session
    /// reconstructed from a journal, and a journal's last status mark is
    /// written after the change it describes. Trusting the recorded status
    /// left the first mutation of a transaction permanently applied when the
    /// process died between its apply and its mark -- recovery reported
    /// success and changed nothing. The C++ crash tier caught it at boundary
    /// 6 of 30.
    pub fn revert_session(&mut self, session: OptimizationSession) -> TransactionOutcome {
        self.revert_session_inner(session, None, SessionStatus::Restored)
    }

    /// Crash-recovery rollback: like [`revert_session`](Self::revert_session),
    /// but every mutation must pass `permit` before it is reverted, and a
    /// complete rollback closes the journal as `Recovered`.
    ///
    /// A mutation that fails `permit` is not reverted and makes the rollback
    /// incomplete, so the session is reported for manual verification.
    pub fn recover_session(
        &mut self,
        session: OptimizationSession,
        permit: RevertPermit<'_>,
    ) -> TransactionOutcome {
        self.revert_session_inner(session, Some(permit), SessionStatus::Recovered)
    }

    /// Ending an active session found in a journal at start: like
    /// [`revert_session`](Self::revert_session) -- a deliberate restore that
    /// closes as `Restored` -- but, since the session came from disk rather
    /// than from this process, every mutation must pass `permit` first.
    pub fn restore_session_guarded(
        &mut self,
        session: OptimizationSession,
        permit: RevertPermit<'_>,
    ) -> TransactionOutcome {
        self.revert_session_inner(session, Some(permit), SessionStatus::Restored)
    }

    fn revert_session_inner(
        &mut self,
        session: OptimizationSession,
        permit: Option<RevertPermit<'_>>,
        status_when_complete: SessionStatus,
    ) -> TransactionOutcome {
        let mut outcome = TransactionOutcome {
            session,
            rolled_back: true,
            ..TransactionOutcome::default()
        };

        self.log.info(&format!(
            "Reverting session {} ({} marked applied; reverting every mutation that could be live)",
            outcome.session.id,
            outcome.session.applied_count()
        ));

        let mut mutations = std::mem::take(&mut outcome.session.mutations);
        outcome.rollback_complete = self.rollback(
            &mut mutations,
            &mut outcome.results,
            RollbackScope::Pessimistic,
            permit,
        );
        outcome.session.mutations = mutations;

        outcome.success = outcome.rollback_complete;
        outcome.status = if outcome.rollback_complete {
            status_when_complete
        } else {
            SessionStatus::Failed
        };
        outcome.session.status = outcome.status;

        let committed = self.journal.commit(outcome.status);
        if !committed.success() {
            outcome.success = false;
        }
        outcome.results.push(committed);

        outcome.results.push(if outcome.rollback_complete {
            ActionResult::ok("restore", "Restoration completed successfully.")
        } else {
            ActionResult::fail(
                "restore",
                "Restoration failed. Manual verification is required.",
            )
        });
        outcome
    }
}
