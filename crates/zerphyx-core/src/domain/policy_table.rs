//! Policy data -- pure, no I/O.
//!
//! The domain defines the *shape* of the policy; loading it from
//! `policy/policy.toml` is the platform layer's job. That separation is what
//! lets v1 (Python) and v2 (Rust) consume the same table without diverging.

use std::collections::{BTreeMap, HashSet};

/// Whether Microsoft documents the tweak. See `docs/POLICY_AUDIT.md`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Provenance {
    /// Documented for Windows 10/11.
    Documented,
    /// Documented, but only in older material.
    LegacyDocumented,
    /// No official documentation -- needs a decision.
    #[default]
    Undocumented,
}

/// What the tweak actually does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Effect {
    #[default]
    Active,
    /// Verified: the OS ignores or overrides the value.
    NoOp,
    /// Takes effect -- and reverts -- only after a reboot.
    RequiresReboot,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RegistryValueType {
    #[default]
    Dword,
    Sz,
}

/// The value a tweak writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TweakValue {
    Dword(u32),
    Str(String),
}

impl Default for TweakValue {
    fn default() -> Self {
        Self::Dword(0)
    }
}

/// Placeholder in a per-adapter `sub_key`, expanded once per network adapter.
pub const ADAPTER_GUID_PLACEHOLDER: &str = "{adapter_guid}";

/// One reversible registry tweak with traceable provenance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegistryTweak {
    pub hive: String,
    pub sub_key: String,
    pub value_name: String,
    pub value: TweakValue,
    pub value_type: RegistryValueType,
    pub provenance: Provenance,
    pub effect: Effect,
    pub doc: String,
    pub note: String,

    /// True when `sub_key` contains [`ADAPTER_GUID_PLACEHOLDER`] and must be
    /// expanded per network adapter. Writing the placeholder literally would
    /// create a bogus registry key.
    pub per_adapter: bool,
}

impl RegistryTweak {
    #[must_use]
    pub fn is_documented(&self) -> bool {
        self.provenance != Provenance::Undocumented
    }

    #[must_use]
    pub fn is_effective(&self) -> bool {
        self.effect != Effect::NoOp
    }

    /// `"HIVE\\Sub\\Key|ValueName"` -- the stable identity used as a mutation
    /// target and as the journal key.
    #[must_use]
    pub fn target_id(&self) -> String {
        format!("{}\\{}|{}", self.hive, self.sub_key, self.value_name)
    }

    /// True when `target` is a mutation target this tweak can produce.
    ///
    /// For a per-adapter tweak the placeholder must have been replaced by a
    /// braced GUID and nothing else, so a crafted target cannot smuggle a
    /// different path through the placeholder position.
    #[must_use]
    pub fn matches_target(&self, target: &str) -> bool {
        let template = self.target_id();
        if !self.per_adapter {
            return template.eq_ignore_ascii_case(target);
        }
        let Some((prefix, suffix)) = template.split_once(ADAPTER_GUID_PLACEHOLDER) else {
            return false;
        };
        if target.len() < prefix.len() + suffix.len() {
            return false;
        }
        let (Some(head), Some(tail)) = (
            target.get(..prefix.len()),
            target.get(target.len() - suffix.len()..),
        ) else {
            return false;
        };
        let Some(middle) = target.get(prefix.len()..target.len() - suffix.len()) else {
            return false;
        };
        head.eq_ignore_ascii_case(prefix)
            && tail.eq_ignore_ascii_case(suffix)
            && is_braced_guid(middle)
    }
}

/// `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}` with hex digits, nothing else.
#[must_use]
pub fn is_braced_guid(text: &str) -> bool {
    let Some(inner) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) else {
        return false;
    };
    let groups: Vec<&str> = inner.split('-').collect();
    let lengths = [8, 4, 4, 4, 12];
    groups.len() == lengths.len()
        && groups
            .iter()
            .zip(lengths)
            .all(|(group, len)| group.len() == len && group.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The complete policy consumed by the domain.
///
/// There is no `Default`: a safety validator built from an empty policy would
/// validate nothing and approve everything. Construction is explicit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyTable {
    power_plan_high_performance: String,
    critical_services: HashSet<String>,
    competitive_tunable_services: Vec<String>,
    registry_tweaks: Vec<RegistryTweak>,
    game_processes: BTreeMap<String, String>,
}

impl PolicyTable {
    /// `game_processes` maps a friendly game name to its executable.
    #[must_use]
    pub fn new(
        power_plan_high_performance: impl Into<String>,
        critical_services: impl IntoIterator<Item = impl Into<String>>,
        competitive_tunable_services: impl IntoIterator<Item = impl Into<String>>,
        registry_tweaks: Vec<RegistryTweak>,
        game_processes: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        Self {
            power_plan_high_performance: power_plan_high_performance.into(),
            critical_services: critical_services.into_iter().map(Into::into).collect(),
            competitive_tunable_services: competitive_tunable_services
                .into_iter()
                .map(Into::into)
                .collect(),
            registry_tweaks,
            game_processes: game_processes
                .into_iter()
                .map(|(name, exe)| (name.into(), exe.into()))
                .collect(),
        }
    }

    #[must_use]
    pub fn power_plan_high_performance(&self) -> &str {
        &self.power_plan_high_performance
    }

    #[must_use]
    pub fn critical_services(&self) -> &HashSet<String> {
        &self.critical_services
    }

    #[must_use]
    pub fn competitive_tunable_services(&self) -> &[String] {
        &self.competitive_tunable_services
    }

    #[must_use]
    pub fn registry_tweaks(&self) -> &[RegistryTweak] {
        &self.registry_tweaks
    }

    /// Friendly name → executable, ordered by name.
    #[must_use]
    pub fn game_processes(&self) -> &BTreeMap<String, String> {
        &self.game_processes
    }

    /// Tweaks with a fixed registry path -- excludes the per-adapter ones.
    pub fn direct_registry_tweaks(&self) -> impl Iterator<Item = &RegistryTweak> {
        self.registry_tweaks.iter().filter(|t| !t.per_adapter)
    }

    pub fn per_adapter_tweaks(&self) -> impl Iterator<Item = &RegistryTweak> {
        self.registry_tweaks.iter().filter(|t| t.per_adapter)
    }

    /// Tweaks without current official documentation (audit).
    pub fn undocumented_tweaks(&self) -> impl Iterator<Item = &RegistryTweak> {
        self.registry_tweaks.iter().filter(|t| !t.is_documented())
    }

    /// Tweaks verified as no-ops by Microsoft's documentation (audit).
    pub fn ineffective_tweaks(&self) -> impl Iterator<Item = &RegistryTweak> {
        self.registry_tweaks.iter().filter(|t| !t.is_effective())
    }
}
