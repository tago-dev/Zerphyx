//! The uniform contract for changing the system.
//!
//! In v1 each port had ad-hoc methods (`set_high_performance`,
//! `apply_competitive_tweaks`, `set_high_priority`) and every caller
//! re-implemented its own capture/apply/rollback sequence. Here one trait
//! covers every [`MutationKind`], so [`Transaction`](crate::Transaction)
//! drives all of them through the same six phases and the rollback logic
//! exists once.

use crate::{ActionResult, Mutation, MutationKind};

/// Executes one [`MutationKind`] against the live system.
pub trait MutationAdapter {
    /// The kind this adapter executes.
    fn kind(&self) -> MutationKind;

    /// Reads the current state into `mutation.before` and sets
    /// `existed_before`. MUST NOT change anything: capture runs before the
    /// journal is durable, so a write here would be unrecoverable.
    fn capture(&mut self, mutation: &mut Mutation) -> ActionResult;

    /// Writes `mutation.after` to the system.
    fn apply(&mut self, mutation: &Mutation) -> ActionResult;

    /// Reads back and confirms the live state matches `mutation.after`.
    fn verify(&mut self, mutation: &Mutation) -> ActionResult;

    /// Restores `mutation.before`. When `existed_before` is false this means
    /// *deleting* the value, not writing a default.
    fn revert(&mut self, mutation: &Mutation) -> ActionResult;
}
