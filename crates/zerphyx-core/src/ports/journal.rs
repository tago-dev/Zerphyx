//! Write-ahead journal -- the fix for v1's defect #2.
//!
//! In v1 the pre-state lived in adapter instance fields
//! (`RegistryAdapter._original_values`). A crash left the session file on
//! disk but the recovery path empty.
//!
//! Here the contract is explicitly write-ahead: `begin` + `append_all` must be
//! durable (fsync'd) BEFORE the first mutation is applied. Everything needed
//! to undo the transaction is on disk before anything is done.

use crate::{ActionResult, Mutation, MutationStatus, OptimizationSession, SessionStatus};

/// Durable record of one transaction at a time.
pub trait Journal {
    /// Opens a journal for `session_id`. Must be durable before returning.
    fn begin(&mut self, session_id: &str, profile_name: &str) -> ActionResult;

    /// Records every mutation with its captured `before`. THIS is the point
    /// of no return: once it returns success, the transaction is recoverable
    /// even if the process dies on the next instruction.
    ///
    /// Implementations MUST flush to stable storage before returning success.
    fn append_all(&mut self, mutations: &[Mutation]) -> ActionResult;

    /// Updates the status of mutation `index`. Called after every single
    /// apply and every single revert, and must be durable each time --
    /// otherwise recovery cannot tell which mutations actually landed.
    fn mark(&mut self, index: usize, status: MutationStatus) -> ActionResult;

    /// Reopens a journal that [`load_incomplete`](Self::load_incomplete) or
    /// [`load_active`](Self::load_active) returned, so a rollback can append
    /// its own status marks and a closing commit record. A journal closed
    /// with any status but `Committed` is finished and must be refused.
    ///
    /// Reopening an active session is how it is turned off: the commit that
    /// ended its transaction also closed the journal, and a second commit
    /// record (`Restored`) supersedes the first -- the last one wins.
    ///
    /// Without this the recovery path cannot write at all: the session was
    /// written by a dead process, every `mark` and `commit` fails, the file
    /// never gets a commit record, and the same session is reverted again on
    /// every start -- stomping any value the user has since set by hand.
    ///
    /// Implementations must discard a torn tail before appending; continuing
    /// after unreadable bytes would hide the commit record behind them.
    fn resume(&mut self, session_id: &str) -> ActionResult;

    /// Closes the journal. A journal without a commit record is treated as
    /// crashed and replayed on next startup.
    fn commit(&mut self, final_status: SessionStatus) -> ActionResult;

    /// Sessions whose journal has no commit record.
    fn load_incomplete(&mut self) -> Vec<OptimizationSession>;

    /// Sessions whose last commit record is `Committed`: optimizations that
    /// were applied and never turned off. The service ends them at start
    /// (MIGRATION.md, R3 decision: an optimization never outlives the
    /// service). A rollback that died half-way also lands here, since its
    /// own commit record was never written.
    fn load_active(&mut self) -> Vec<OptimizationSession>;
}
