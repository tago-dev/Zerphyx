//! Optimization profile for a game, or the global default.
//! Port of v1's `domain/entities/game_profile.py`.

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
}

impl Default for GameProfile {
    fn default() -> Self {
        Self::standard()
    }
}
