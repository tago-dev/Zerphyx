//! Turns a [`GameProfile`] into an ordered mutation plan.
//!
//! Pure: no I/O, no clock, no live system reads. `before` is left empty --
//! filling it is `capture()`'s job during the transaction. The engine only
//! decides *what should change and in what order*.

use crate::services::safety_validator::is_protected_service;
use crate::{GameProfile, Mutation, MutationKind, MutationValue, PolicyTable, TweakValue};

/// Target of the single power-plan mutation.
pub const POWER_PLAN_TARGET: &str = "active_scheme";

/// Target of the single timer-resolution mutation.
pub const TIMER_TARGET: &str = "system";

/// Windows service start type written to disable a service
/// (`SERVICE_DISABLED`). The platform layer maps it to the SCM constant.
pub const SERVICE_DISABLED: u32 = 4;

/// Value of a `ServiceRunState` mutation that stops a service.
pub const SERVICE_STOPPED: &str = "stopped";

/// Value of a `ProcessPriority` mutation.
pub const PRIORITY_HIGH: &str = "high";

/// 1 ms in the 100-nanosecond units the timer APIs use.
pub const HIGH_RESOLUTION_TIMER_100NS: u32 = 10_000;

/// Plans mutations from the policy table.
#[derive(Debug, Clone)]
pub struct PolicyEngine {
    policy: PolicyTable,
}

impl PolicyEngine {
    #[must_use]
    pub fn new(policy: PolicyTable) -> Self {
        Self { policy }
    }

    #[must_use]
    pub fn policy(&self) -> &PolicyTable {
        &self.policy
    }

    /// Ordering is deliberate and matters for rollback: mutations are
    /// reverted in exactly reverse order, so the cheapest and most isolated
    /// changes are applied last and undone first.
    ///
    /// 1. services (slowest, most disruptive)
    /// 2. registry
    /// 3. power plan
    /// 4. process priority
    /// 5. timer resolution (cheapest, process-local)
    #[must_use]
    pub fn plan(&self, profile: &GameProfile) -> Vec<Mutation> {
        let mut plan = Vec::new();

        // 1. Services -- two mutations each: stop, then disable. Reverting
        //    walks backward, giving [restore start type, restart service],
        //    the only order that works: a disabled service cannot be started.
        for service in &profile.disable_services {
            plan.push(Mutation::new(
                MutationKind::ServiceRunState,
                service.clone(),
                MutationValue::from(SERVICE_STOPPED),
            ));
            plan.push(Mutation::new(
                MutationKind::ServiceStartType,
                service.clone(),
                MutationValue::Dword(SERVICE_DISABLED),
            ));
        }

        // 2. Registry -- fixed-path tweaks only. Per-adapter tweaks carry an
        //    unexpanded placeholder and are expanded by the platform layer
        //    once it can enumerate adapters with an active IP.
        if profile.registry_tweaks {
            for tweak in self.policy.direct_registry_tweaks() {
                let after = match &tweak.value {
                    TweakValue::Dword(value) => MutationValue::Dword(*value),
                    TweakValue::Str(value) => MutationValue::Str(value.clone()),
                };
                plan.push(Mutation::new(
                    MutationKind::RegistryValue,
                    tweak.target_id(),
                    after,
                ));
            }
        }

        // 3. Power plan
        if profile.power_plan {
            plan.push(Mutation::new(
                MutationKind::PowerPlan,
                POWER_PLAN_TARGET,
                MutationValue::from(self.policy.power_plan_high_performance()),
            ));
        }

        // 4. Process priority -- the PID is not known at plan time. The
        //    caller fills it in once a game is detected; an entry with an
        //    empty target is skipped by the transaction.
        if profile.process_priority {
            plan.push(Mutation::new(
                MutationKind::ProcessPriority,
                String::new(),
                MutationValue::from(PRIORITY_HIGH),
            ));
        }

        // 5. Timer resolution
        if profile.high_resolution_timer {
            plan.push(Mutation::new(
                MutationKind::TimerResolution,
                TIMER_TARGET,
                MutationValue::Dword(HIGH_RESOLUTION_TIMER_100NS),
            ));
        }

        plan
    }

    /// Executables the process watcher should look for, sorted.
    #[must_use]
    pub fn known_game_executables(&self) -> Vec<String> {
        let mut executables: Vec<String> = self.policy.game_processes().values().cloned().collect();
        executables.sort();
        executables
    }

    /// Friendly name for an executable, case-insensitive. Falls back to the
    /// executable name itself, as v1 does.
    #[must_use]
    pub fn game_name(&self, executable: &str) -> String {
        self.policy
            .game_processes()
            .iter()
            .find(|(_, exe)| exe.eq_ignore_ascii_case(executable))
            .map_or_else(|| executable.to_owned(), |(name, _)| name.clone())
    }

    /// True when `mutation` is one this policy could have planned.
    ///
    /// This is the rule shared by activation and crash recovery: a mutation
    /// the policy cannot produce is never applied, and never reverted.
    /// Recovery runs as LocalSystem and writes HKLM, so it must not be a
    /// primitive that writes whatever a journal file says -- v1 restored
    /// arbitrary registry values, elevated, from a user-writable JSON file.
    #[must_use]
    pub fn can_produce(&self, mutation: &Mutation) -> bool {
        match mutation.kind {
            MutationKind::PowerPlan => mutation.target == POWER_PLAN_TARGET,
            MutationKind::TimerResolution => mutation.target == TIMER_TARGET,

            // Any target, including the empty "no game running" one. The
            // platform adapter checks process identity before reverting, so
            // a reused PID is never touched.
            MutationKind::ProcessPriority => true,

            MutationKind::ServiceRunState | MutationKind::ServiceStartType => {
                let critical = self
                    .policy
                    .critical_services()
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(&mutation.target));
                let tunable = self
                    .policy
                    .competitive_tunable_services()
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(&mutation.target));
                tunable && !critical && !is_protected_service(&mutation.target)
            }

            MutationKind::RegistryValue => self
                .policy
                .registry_tweaks()
                .iter()
                .any(|tweak| tweak.matches_target(&mutation.target)),
        }
    }
}
