//! Optimization profile for a game, or the global default.
//! Port of v1's `domain/entities/game_profile.py`.

use crate::PolicyTable;

/// Which optimizations a profile turns on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameProfile {
    /// `"standard"`, `"ultra"`, `"custom"`.
    pub name: String,
    pub process_priority: bool,
    pub high_resolution_timer: bool,
    pub power_plan: bool,
    pub registry_tweaks: bool,
    pub disable_services: Vec<String>,
}

/// The profiles that exist without user settings, in the order shown.
/// v1's third profile, `custom`, needs a settings store and is not here yet.
pub const BUILT_IN_PROFILES: [&str; 2] = ["standard", "ultra"];

impl GameProfile {
    /// The v1 default profile: power, priority and timer; no services, no
    /// registry.
    #[must_use]
    pub fn standard() -> Self {
        Self {
            name: "standard".to_owned(),
            process_priority: true,
            high_resolution_timer: true,
            power_plan: true,
            registry_tweaks: false,
            disable_services: Vec::new(),
        }
    }

    /// v1's `ultra`: everything `standard` does, plus every service the
    /// policy lists as competitive-tunable and the registry tweaks.
    #[must_use]
    pub fn ultra(policy: &PolicyTable) -> Self {
        Self {
            name: "ultra".to_owned(),
            registry_tweaks: true,
            disable_services: policy.competitive_tunable_services().to_vec(),
            ..Self::standard()
        }
    }

    /// A built-in profile by name, case-insensitive as in v1. `None` for
    /// anything else: an unknown name is an error, not a silent `standard`.
    #[must_use]
    pub fn built_in(name: &str, policy: &PolicyTable) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "standard" => Some(Self::standard()),
            "ultra" => Some(Self::ultra(policy)),
            _ => None,
        }
    }
}

impl Default for GameProfile {
    fn default() -> Self {
        Self::standard()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> PolicyTable {
        PolicyTable::new(
            "hp-guid",
            ["EventLog"],
            ["SysMain", "WSearch"],
            Vec::new(),
            Vec::<(String, String)>::new(),
        )
    }

    #[test]
    fn ultra_is_standard_plus_tunable_services_and_registry() {
        let ultra = GameProfile::ultra(&policy());
        assert_eq!(ultra.name, "ultra");
        assert!(ultra.registry_tweaks);
        assert_eq!(ultra.disable_services, ["SysMain", "WSearch"]);
        assert!(ultra.process_priority && ultra.high_resolution_timer && ultra.power_plan);
    }

    #[test]
    fn every_built_in_name_resolves_and_nothing_else_does() {
        for name in BUILT_IN_PROFILES {
            assert_eq!(
                GameProfile::built_in(name, &policy()).map(|p| p.name),
                Some(name.to_owned())
            );
        }
        assert_eq!(
            GameProfile::built_in("ULTRA", &policy()).map(|p| p.name),
            Some("ultra".to_owned())
        );
        for unknown in ["custom", "competitive", "", "ultra "] {
            assert!(
                GameProfile::built_in(unknown, &policy()).is_none(),
                "{unknown:?}"
            );
        }
    }
}
