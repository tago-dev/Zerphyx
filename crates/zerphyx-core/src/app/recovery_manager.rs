//! Crash recovery -- the payoff for the write-ahead journal.
//!
//! At service start, any journal without a commit record is replayed
//! backward: every mutation that may be live is reverted, in reverse order,
//! after its target is checked against the policy. Because the service
//! starts at boot, this runs even if the user never opens the UI again.
//!
//! In v1 this could not work: the pre-state only existed inside a dead
//! process's heap.

use crate::{ActionResult, LogSink, Mutation, PolicyEngine, SessionStatus, Transaction};

/// Decides whether recovery may revert a journaled mutation.
///
/// Recovery runs as LocalSystem and writes HKLM. It must never be a
/// primitive that writes whatever a file says: v1 restored registry values
/// and service start types, elevated, from a user-writable JSON file.
pub trait TargetGuard {
    fn permits(&self, mutation: &Mutation) -> bool;
}

impl TargetGuard for PolicyEngine {
    fn permits(&self, mutation: &Mutation) -> bool {
        self.can_produce(mutation)
    }
}

/// Summary of one recovery pass.
#[must_use]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    pub sessions_found: usize,
    pub sessions_recovered: usize,
    pub sessions_failed: usize,
    pub results: Vec<ActionResult>,
}

impl RecoveryReport {
    #[must_use]
    pub fn clean(&self) -> bool {
        self.sessions_failed == 0
    }

    #[must_use]
    pub fn anything_to_do(&self) -> bool {
        self.sessions_found > 0
    }
}

/// Finds crashed sessions and rolls them back.
#[derive(Clone, Copy)]
pub struct RecoveryManager<'a> {
    guard: &'a dyn TargetGuard,
    log: &'a dyn LogSink,
}

impl std::fmt::Debug for RecoveryManager<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecoveryManager").finish_non_exhaustive()
    }
}

impl<'a> RecoveryManager<'a> {
    #[must_use]
    pub fn new(guard: &'a dyn TargetGuard, log: &'a dyn LogSink) -> Self {
        Self { guard, log }
    }

    /// Ends every session the journal still holds as active (MIGRATION.md,
    /// R3: an optimization never outlives the service). Run at service start,
    /// after [`recover_if_needed`](Self::recover_if_needed).
    ///
    /// After a reboot, services and registry values are still changed while
    /// priority and timer are gone; after a service restart, all of it may
    /// still be in place. Either way the machine goes back to its pre-state,
    /// as v1 did. Each mutation passes the guard first: the session comes
    /// from a file, not from this process.
    pub fn end_active_sessions(&self, transaction: &mut Transaction<'_>) -> RecoveryReport {
        let mut report = RecoveryReport::default();
        let active = transaction.journal_mut().load_active();
        report.sessions_found = active.len();

        for session in active {
            let resumed = transaction.journal_mut().resume(&session.id);
            if !resumed.success() {
                report.sessions_failed += 1;
                report.results.push(resumed);
                report.results.push(ActionResult::fail(
                    "end_active_session",
                    format!(
                        "Could not reopen active session {}; it is left for the next start",
                        session.id
                    ),
                ));
                continue;
            }

            self.log.warning(&format!(
                "Session {} (profile {}) was still active at start; restoring",
                session.id, session.profile_name
            ));
            let guard = self.guard;
            let mut outcome =
                transaction.restore_session_guarded(session, &|mutation| guard.permits(mutation));
            report.results.append(&mut outcome.results);
            if outcome.success {
                report.sessions_recovered += 1;
            } else {
                report.sessions_failed += 1;
            }
        }
        report
    }

    pub fn recover_if_needed(&self, transaction: &mut Transaction<'_>) -> RecoveryReport {
        let mut report = RecoveryReport::default();

        let incomplete = transaction.journal_mut().load_incomplete();
        report.sessions_found = incomplete.len();

        if incomplete.is_empty() {
            report.results.push(
                ActionResult::ok("recovery", "No incomplete sessions found").with_new("noop"),
            );
            return report;
        }

        self.log.warning(&format!(
            "Found {} incomplete session(s); starting recovery",
            incomplete.len()
        ));

        for session in incomplete {
            // Reopen before writing anything. The session was written by a
            // dead process, so there is no open handle for it yet. Skipping
            // this makes every recovery write fail and the session replay on
            // every subsequent start.
            let resumed = transaction.journal_mut().resume(&session.id);
            if !resumed.success() {
                report.sessions_failed += 1;
                self.log.error(&format!(
                    "Recovery skipped session {}: {}",
                    session.id,
                    resumed.message()
                ));
                let message = format!(
                    "Could not reopen the journal for session {}; it was left untouched so a later start can retry. {}",
                    session.id,
                    resumed.message()
                );
                report.results.push(resumed);
                report.results.push(ActionResult::fail("recovery", message));
                continue;
            }

            // The only case with genuinely nothing to undo is a journal with
            // no mutation records at all: the crash landed between `begin` and
            // `append_all`, before any pre-state was durable and therefore
            // before anything could have been applied.
            //
            // Deciding this on `applied_count() == 0` would be wrong in the
            // most damaging direction: a process that died between the first
            // apply and its mark leaves a journal reporting zero applied
            // mutations and a machine that has already been modified.
            if session.mutations.is_empty() {
                let committed = transaction.journal_mut().commit(SessionStatus::Recovered);
                if committed.success() {
                    report.sessions_recovered += 1;
                    report.results.push(
                        ActionResult::ok(
                            "recovery",
                            format!(
                                "Session {} crashed before any pre-state was durable; nothing to undo",
                                session.id
                            ),
                        )
                        .with_new("clean"),
                    );
                } else {
                    // Nothing to undo, but an unclosed journal would be found
                    // again on every start. Report it.
                    report.sessions_failed += 1;
                    report.results.push(committed);
                }
                continue;
            }

            self.log.warning(&format!(
                "Recovering session {} with {} journaled mutation(s), {} marked applied",
                session.id,
                session.mutations.len(),
                session.applied_count()
            ));

            let guard = self.guard;
            let mut outcome =
                transaction.recover_session(session, &|mutation| guard.permits(mutation));

            report.results.append(&mut outcome.results);
            if outcome.success {
                report.sessions_recovered += 1;
            } else {
                report.sessions_failed += 1;
            }
        }

        report.results.push(if report.clean() {
            ActionResult::ok("recovery", "All incomplete sessions recovered")
        } else {
            ActionResult::fail(
                "recovery",
                format!(
                    "{} session(s) could not be fully recovered. Manual verification is required.",
                    report.sessions_failed
                ),
            )
        });
        report
    }
}
