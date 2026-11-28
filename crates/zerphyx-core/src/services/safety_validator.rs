//! Compiled-in protection rules, enforced before anything becomes durable.
//!
//! Runs before the journal is written, so a rejected transaction leaves no
//! trace and nothing to undo. Fail-closed: any violation aborts.
//!
//! There is no `Default`. In v1 an argument-less validator silently validated
//! the real table; once the policy moved out of the domain, that default
//! would have validated *nothing* and approved everything. Construction is
//! explicit so no fail-open path exists.

use std::collections::HashSet;

use crate::{ActionResult, Mutation, MutationKind, PolicyTable, RegistryTweak};

/// Services that may never be stopped or reconfigured, whatever the policy
/// file or a profile says. Not configurable, not plugin-overridable.
///
/// `policy/policy.toml` lists the same set under `[services].critical` for
/// audit; a test asserts the two agree.
pub const PROTECTED_SERVICES: [&str; 15] = [
    "wuauserv",
    "WinDefend",
    "BFE",
    "MpsSvc",
    "RpcSs",
    "EventLog",
    "Dhcp",
    "Dnscache",
    "LanmanWorkstation",
    "nsi",
    "vgc",
    "vgk",
    "EasyAntiCheat",
    "BEService",
    "faceit",
];

/// Registry path fragments that may never be touched. Lowercase, matched as
/// case-insensitive substrings.
pub const FORBIDDEN_REGISTRY_FRAGMENTS: [&str; 9] = [
    "bcd", // boot configuration
    "windows defender",
    "windefend",
    "securityhealthservice",
    "easyanticheat",
    "beservice",
    "battleye",
    "secureboot",
    "\\boot\\",
];

/// True for a service in the compiled-in protected set (case-insensitive).
#[must_use]
pub fn is_protected_service(name: &str) -> bool {
    PROTECTED_SERVICES
        .iter()
        .any(|protected| protected.eq_ignore_ascii_case(name))
}

fn forbidden_fragment_in(path: &str) -> Option<&'static str> {
    let lower = path.to_ascii_lowercase();
    FORBIDDEN_REGISTRY_FRAGMENTS
        .iter()
        .copied()
        .find(|fragment| lower.contains(fragment))
}

/// Static and per-plan safety checks.
#[derive(Debug, Clone)]
pub struct SafetyValidator {
    /// Lowercased; always includes [`PROTECTED_SERVICES`].
    critical_services: HashSet<String>,
    competitive_services: Vec<String>,
    registry_tweaks: Vec<RegistryTweak>,
}

impl SafetyValidator {
    /// All three sets are required on purpose -- see the module docs. The
    /// compiled-in [`PROTECTED_SERVICES`] are always added to
    /// `critical_services`.
    #[must_use]
    pub fn new(
        critical_services: impl IntoIterator<Item = impl AsRef<str>>,
        competitive_services: impl IntoIterator<Item = impl Into<String>>,
        registry_tweaks: Vec<RegistryTweak>,
    ) -> Self {
        let mut critical: HashSet<String> = critical_services
            .into_iter()
            .map(|s| s.as_ref().to_ascii_lowercase())
            .collect();
        critical.extend(PROTECTED_SERVICES.iter().map(|s| s.to_ascii_lowercase()));
        Self {
            critical_services: critical,
            competitive_services: competitive_services.into_iter().map(Into::into).collect(),
            registry_tweaks,
        }
    }

    /// The production constructor.
    #[must_use]
    pub fn from_policy(policy: &PolicyTable) -> Self {
        Self::new(
            policy.critical_services(),
            policy.competitive_tunable_services().iter().cloned(),
            policy.registry_tweaks().to_vec(),
        )
    }

    fn is_critical(&self, service: &str) -> bool {
        self.critical_services
            .contains(&service.to_ascii_lowercase())
    }

    /// Static validation of the configured policy: no critical service is
    /// marked tunable, no tweak targets a forbidden path.
    pub fn validate(&self) -> ActionResult {
        let mut violations = Vec::new();

        for service in &self.competitive_services {
            if self.is_critical(service) {
                violations.push(format!(
                    "service '{service}' is marked critical and cannot be tuned"
                ));
            }
        }

        for tweak in &self.registry_tweaks {
            let path = format!("{}\\{}", tweak.sub_key, tweak.value_name);
            if let Some(fragment) = forbidden_fragment_in(&path) {
                violations.push(format!(
                    "registry tweak '{path}' matches forbidden fragment '{fragment}'"
                ));
            }
        }

        if violations.is_empty() {
            ActionResult::ok("safety_check", "Safety validation passed")
        } else {
            ActionResult::fail(
                "safety_check",
                format!("Safety violations: {}", violations.join("; ")),
            )
        }
    }

    /// Validation of a concrete plan, immediately before capture. Catches
    /// anything a plugin or profile injected at runtime that the static table
    /// could not have shown.
    pub fn validate_plan(&self, plan: &[Mutation]) -> ActionResult {
        let mut violations = Vec::new();

        for mutation in plan {
            // Exhaustive on purpose: a new MutationKind does not compile
            // until someone decides here how it is validated. In the C++
            // port, ServiceRunState was added while this check still looked
            // only at ServiceStartType -- so stopping a critical service
            // would have passed.
            match mutation.kind {
                MutationKind::ServiceStartType | MutationKind::ServiceRunState => {
                    if self.is_critical(&mutation.target) {
                        violations.push(format!(
                            "planned mutation ({}) targets critical service '{}'",
                            mutation.kind, mutation.target
                        ));
                    }
                }
                MutationKind::RegistryValue => {
                    if let Some(fragment) = forbidden_fragment_in(&mutation.target) {
                        violations.push(format!(
                            "planned registry mutation '{}' matches forbidden fragment '{fragment}'",
                            mutation.target
                        ));
                    }
                }
                MutationKind::PowerPlan
                | MutationKind::ProcessPriority
                | MutationKind::TimerResolution => {}
            }
        }

        if violations.is_empty() {
            ActionResult::ok(
                "safety_check_plan",
                "Planned mutations passed safety validation",
            )
        } else {
            ActionResult::fail(
                "safety_check_plan",
                format!("Safety violations: {}", violations.join("; ")),
            )
        }
    }
}
