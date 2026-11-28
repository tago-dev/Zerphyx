//! Read-only queries about the running system.
//!
//! Kept separate from [`MutationAdapter`](crate::MutationAdapter) on purpose:
//! these never change anything, so they need no journaling, no rollback and
//! no privilege.

/// A running process whose executable is a known game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedProcess {
    pub pid: u32,
    /// For example `"cs2.exe"`.
    pub executable: String,
}

/// Process enumeration.
pub trait ProcessQuery {
    /// First running process whose executable is in `known_executables`
    /// (case-insensitive).
    fn find_game_process(&self, known_executables: &[String]) -> Option<DetectedProcess>;

    fn is_process_alive(&self, pid: u32) -> bool;
}

/// Privilege inspection of the current process.
pub trait Privilege {
    fn is_elevated(&self) -> bool;
}

/// Time and identity. Session ids come through here rather than being
/// generated in the domain, so tests get deterministic ids.
pub trait Clock {
    fn now_unix(&self) -> i64;
    fn new_session_id(&self) -> String;
}
