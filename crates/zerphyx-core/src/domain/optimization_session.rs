//! A single optimization transaction and its lifecycle.

use std::fmt;

use super::mutation::Mutation;

/// Final or current state of a session. Discriminants are part of the
/// journal format.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SessionStatus {
    /// Journal open, mutations may be in flight.
    #[default]
    Active = 0,
    /// Applied and verified.
    Committed = 1,
    /// Deliberately rolled back by the user.
    Restored = 2,
    /// Rolled back after a failure, or a rollback that did not complete.
    Failed = 3,
    /// Journal found open at startup; recovery pending.
    Crashed = 4,
    /// A crashed session was successfully rolled back.
    Recovered = 5,
}

impl SessionStatus {
    #[must_use]
    pub const fn as_u16(self) -> u16 {
        self as u16
    }

    #[must_use]
    pub const fn from_u16(raw: u16) -> Option<Self> {
        match raw {
            0 => Some(Self::Active),
            1 => Some(Self::Committed),
            2 => Some(Self::Restored),
            3 => Some(Self::Failed),
            4 => Some(Self::Crashed),
            5 => Some(Self::Recovered),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Committed => "committed",
            Self::Restored => "restored",
            Self::Failed => "failed",
            Self::Crashed => "crashed",
            Self::Recovered => "recovered",
        }
    }
}

impl fmt::Display for SessionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A transaction as the journal records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptimizationSession {
    pub id: String,
    pub profile_name: String,
    pub status: SessionStatus,
    pub started_unix: i64,
    pub mutations: Vec<Mutation>,
}

impl Default for OptimizationSession {
    fn default() -> Self {
        Self {
            id: String::new(),
            profile_name: "standard".to_owned(),
            status: SessionStatus::Active,
            started_unix: 0,
            mutations: Vec::new(),
        }
    }
}

impl OptimizationSession {
    /// Mutations recorded as applied or verified.
    #[must_use]
    pub fn applied_count(&self) -> usize {
        self.mutations.iter().filter(|m| m.is_applied()).count()
    }
}
