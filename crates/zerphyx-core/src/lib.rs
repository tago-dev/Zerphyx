//! Zerphyx core: the domain and application layers.
//!
//! This crate has no dependencies and contains no `unsafe` code. It cannot
//! call Win32, touch the file system, read the clock or generate randomness:
//! all of that arrives through the traits in [`ports`], implemented by
//! `zerphyx-platform` in production and by `zerphyx-testkit` in tests.
//!
//! Every system change is a [`Mutation`], executed by [`Transaction`] in six
//! phases: plan, capture, persist, apply, verify, commit. See ARCHITECTURE.md.

#![forbid(unsafe_code)]

pub mod app;
pub mod domain;
pub mod ports;
pub mod services;

pub use app::recovery_manager::{RecoveryManager, RecoveryReport, TargetGuard};
pub use app::use_cases::{ActivateCompetitiveMode, AnalyzeEnvironment, RestoreSystem};
pub use domain::action_result::ActionResult;
pub use domain::game_profile::{BUILT_IN_PROFILES, GameProfile};
pub use domain::mutation::{Mutation, MutationKind, MutationStatus, MutationValue};
pub use domain::optimization_session::{OptimizationSession, SessionStatus};
pub use domain::policy_table::{
    Effect, PolicyTable, Provenance, RegistryTweak, RegistryValueType, TweakValue,
};
pub use ports::journal::Journal;
pub use ports::log_sink::{LogLevel, LogSink, NullLogSink};
pub use ports::mutation_adapter::MutationAdapter;
pub use ports::process_watcher::{ProcessEvent, ProcessWatcher};
pub use ports::system_query::{Clock, DetectedProcess, Privilege, ProcessQuery};
pub use services::journal_codec::{DecodedJournal, JournalCodec, JournalHeader, RecordType};
pub use services::policy_engine::PolicyEngine;
pub use services::safety_validator::SafetyValidator;
pub use services::transaction::{AdapterRegistry, RollbackScope, Transaction, TransactionOutcome};
