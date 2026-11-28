//! Use cases: activate, restore, analyze.
//!
//! No Win32 calls. Every dependency arrives through a trait, so each use case
//! is unit-testable against `zerphyx-testkit` fakes with no mocking
//! framework. The [`Transaction`] is passed to `execute` rather than stored,
//! so activation and restoration can share one transaction (and one journal)
//! without aliasing.

use crate::{
    ActionResult, GameProfile, LogSink, MutationKind, OptimizationSession, PolicyEngine, Privilege,
    ProcessQuery, SafetyValidator, SessionStatus, Transaction, TransactionOutcome,
};

/// Environment checks and game detection.
#[derive(Clone, Copy)]
pub struct AnalyzeEnvironment<'a> {
    privilege: &'a dyn Privilege,
    processes: &'a dyn ProcessQuery,
    engine: &'a PolicyEngine,
}

impl std::fmt::Debug for AnalyzeEnvironment<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnalyzeEnvironment").finish_non_exhaustive()
    }
}

impl<'a> AnalyzeEnvironment<'a> {
    #[must_use]
    pub fn new(
        privilege: &'a dyn Privilege,
        processes: &'a dyn ProcessQuery,
        engine: &'a PolicyEngine,
    ) -> Self {
        Self {
            privilege,
            processes,
            engine,
        }
    }

    pub fn validate(&self) -> ActionResult {
        if self.privilege.is_elevated() {
            ActionResult::ok("environment_check", "Environment ready for optimization")
        } else {
            ActionResult::fail("environment_check", "Administrator privileges are required")
        }
    }

    pub fn detect_game(&self) -> ActionResult {
        let Some(detected) = self
            .processes
            .find_game_process(&self.engine.known_game_executables())
        else {
            return ActionResult::ok("game_detection", "No supported game detected");
        };

        let name = self.engine.game_name(&detected.executable);
        ActionResult::ok(
            "game_detection",
            format!("{name} detected (PID: {})", detected.pid),
        )
        .with_new(name)
    }
}

/// Turns Competitive Mode on.
#[derive(Clone, Copy)]
pub struct ActivateCompetitiveMode<'a> {
    engine: &'a PolicyEngine,
    safety: &'a SafetyValidator,
    environment: AnalyzeEnvironment<'a>,
    processes: &'a dyn ProcessQuery,
    log: &'a dyn LogSink,
}

impl std::fmt::Debug for ActivateCompetitiveMode<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActivateCompetitiveMode")
            .finish_non_exhaustive()
    }
}

impl<'a> ActivateCompetitiveMode<'a> {
    #[must_use]
    pub fn new(
        engine: &'a PolicyEngine,
        safety: &'a SafetyValidator,
        environment: AnalyzeEnvironment<'a>,
        processes: &'a dyn ProcessQuery,
        log: &'a dyn LogSink,
    ) -> Self {
        Self {
            engine,
            safety,
            environment,
            processes,
            log,
        }
    }

    fn rejected(mut results: Vec<ActionResult>, profile: &GameProfile) -> TransactionOutcome {
        let mut outcome = TransactionOutcome {
            results: std::mem::take(&mut results),
            ..TransactionOutcome::default()
        };
        outcome.session.profile_name.clone_from(&profile.name);
        outcome.session.status = SessionStatus::Failed;
        outcome
    }

    /// Validation order is not arbitrary. Safety and environment checks both
    /// run before capture, so a rejected activation leaves no journal and
    /// nothing to undo.
    pub fn execute(
        &self,
        transaction: &mut Transaction<'_>,
        profile: &GameProfile,
    ) -> TransactionOutcome {
        let mut results = Vec::new();

        // --- Pre-checks. All of these run before anything becomes durable.
        let safety = self.safety.validate();
        let safety_ok = safety.success();
        if !safety_ok {
            self.log
                .error(&format!("Safety validation failed: {}", safety.message()));
        }
        results.push(safety);
        if !safety_ok {
            return Self::rejected(results, profile);
        }

        let environment = self.environment.validate();
        let environment_ok = environment.success();
        if !environment_ok {
            self.log.error(&format!(
                "Environment validation failed: {}",
                environment.message()
            ));
        }
        results.push(environment);
        if !environment_ok {
            return Self::rejected(results, profile);
        }

        // --- Plan
        let mut plan = self.engine.plan(profile);

        // Bind the process-priority mutation to a live PID if a game is
        // already running. If not, the entry stays empty and the transaction
        // skips it -- the watcher applies priority when a game starts later.
        if plan.iter().any(|m| m.kind == MutationKind::ProcessPriority)
            && let Some(detected) = self
                .processes
                .find_game_process(&self.engine.known_game_executables())
        {
            for mutation in plan
                .iter_mut()
                .filter(|m| m.kind == MutationKind::ProcessPriority)
            {
                mutation.target = detected.pid.to_string();
            }
        }

        // Re-validate the concrete plan, not just the static table. A profile
        // can name services the policy table never listed.
        let plan_safety = self.safety.validate_plan(&plan);
        let plan_safety_ok = plan_safety.success();
        if !plan_safety_ok {
            self.log.error(&format!(
                "Planned mutations rejected: {}",
                plan_safety.message()
            ));
        }
        results.push(plan_safety);
        if !plan_safety_ok {
            return Self::rejected(results, profile);
        }

        // Activation and recovery share one rule: nothing is applied that
        // recovery would refuse to revert. Otherwise a crash could leave a
        // change that no restart is allowed to undo.
        let unproducible: Vec<String> = plan
            .iter()
            .filter(|m| !self.engine.can_produce(m))
            .map(|m| format!("{} '{}'", m.kind, m.target))
            .collect();
        if !unproducible.is_empty() {
            let message = format!(
                "Planned mutations are outside the policy table: {}",
                unproducible.join(", ")
            );
            self.log.error(&message);
            results.push(ActionResult::fail("policy_check_plan", message));
            return Self::rejected(results, profile);
        }

        self.log.info(&format!(
            "Activating competitive mode (profile: {}, {} mutations)",
            profile.name,
            plan.len()
        ));

        let mut outcome = transaction.run(plan, &profile.name);

        // Pre-check results ahead of the transaction's own.
        results.append(&mut outcome.results);
        outcome.results = results;
        outcome
    }
}

/// Turns Competitive Mode off.
#[derive(Clone, Copy)]
pub struct RestoreSystem<'a> {
    log: &'a dyn LogSink,
}

impl std::fmt::Debug for RestoreSystem<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RestoreSystem").finish_non_exhaustive()
    }
}

impl<'a> RestoreSystem<'a> {
    #[must_use]
    pub fn new(log: &'a dyn LogSink) -> Self {
        Self { log }
    }

    pub fn execute(
        &self,
        transaction: &mut Transaction<'_>,
        session: OptimizationSession,
    ) -> TransactionOutcome {
        if session.applied_count() == 0 {
            let mut outcome = TransactionOutcome {
                session,
                success: true,
                rollback_complete: true,
                status: SessionStatus::Restored,
                ..TransactionOutcome::default()
            };
            outcome.session.status = SessionStatus::Restored;
            outcome
                .results
                .push(ActionResult::ok("restore", "Nothing to restore.").with_new("noop"));
            return outcome;
        }

        self.log.info("Deactivating competitive mode");
        transaction.revert_session(session)
    }
}
