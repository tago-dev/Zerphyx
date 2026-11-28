//! The message set (ARCHITECTURE.md, "Message set").
//!
//! Every type rejects unknown fields, and an unknown variant is an error by
//! construction. A field a newer client adds is therefore refused, not
//! dropped: dropping it would let a client believe the service honoured
//! something it never saw. New fields and variants bump
//! [`PROTOCOL_VERSION`](crate::PROTOCOL_VERSION).
//!
//! Not in version 1: `RunCleanup` / `CleanupReport`. Cleanup is not a
//! `Mutation` and its future is an open decision (MIGRATION.md, R4); adding
//! it is a version bump, not a silent extension.

use serde::{Deserialize, Serialize};

/// Client to service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Request {
    /// First message on every connection; anything else first is refused.
    Hello {
        protocol_version: u32,
    },
    GetStatus,
    /// Read-only: the profiles the service knows and which one is selected.
    ListProfiles,
    /// Mutating: chooses the profile the next activation uses.
    SetProfile {
        name: String,
    },
    /// Mutating: runs a full transaction for `name`.
    ActivateProfile {
        name: String,
    },
    /// Mutating: rolls back the active session.
    Deactivate,
    /// Read-only: the most recent sessions in the journal, newest first.
    GetJournalHistory {
        limit: u32,
    },
    /// Mutating: rolls back a session the journal still holds as live.
    ForceRollback {
        session_id: String,
    },
}

impl Request {
    /// Whether this request changes the machine or the service's state.
    /// Mutating requests additionally need an interactive caller
    /// (ARCHITECTURE.md, "Security", level 3); the list is closed here so a
    /// new variant cannot be added without deciding which side it is on.
    #[must_use]
    pub const fn is_mutating(&self) -> bool {
        match self {
            Self::Hello { .. }
            | Self::GetStatus
            | Self::ListProfiles
            | Self::GetJournalHistory { .. } => false,
            Self::SetProfile { .. }
            | Self::ActivateProfile { .. }
            | Self::Deactivate
            | Self::ForceRollback { .. } => true,
        }
    }
}

/// Service to client, answering exactly one request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Response {
    Ack,
    Reject {
        reason: RejectReason,
        detail: String,
    },
    Status(Status),
    TransactionResult(TransactionReport),
    ProfileList(ProfileList),
    JournalHistory(Vec<SessionSummary>),
}

/// Why a request was refused. Machine-readable, so the client can react
/// (tell the user to update, to retry) without parsing `detail`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum RejectReason {
    /// `Hello` carried another protocol version; `detail` names the
    /// service's.
    VersionMismatch,
    /// A request arrived before a successful `Hello`.
    HelloRequired,
    /// The client failed identity verification.
    NotAuthorized,
    /// A mutating request from a non-interactive session.
    NotInteractive,
    /// Another transaction is running.
    Busy,
    UnknownProfile,
    UnknownSession,
    /// Well-formed but not valid now (e.g. `Deactivate` with nothing active).
    InvalidRequest,
    /// The service failed; `detail` says how.
    Internal,
}

/// Unsolicited, service to client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Event {
    StateChanged(Status),
    GameDetected {
        process_name: String,
        pid: u32,
    },
    GameExited {
        process_name: String,
        pid: u32,
    },
    MutationApplied {
        kind: String,
        target: String,
    },
    TransactionFailed {
        session_id: String,
        reason: String,
    },
    RecoveryCompleted {
        found: u32,
        recovered: u32,
        failed: u32,
    },
    LogLine {
        level: String,
        message: String,
    },
}

/// What the service is doing right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub state: ServiceState,
    pub selected_profile: String,
    /// The live session, if an optimization is applied.
    pub active_session: Option<SessionSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ServiceState {
    /// Nothing applied.
    Idle,
    /// A transaction is applying or rolling back.
    Busy,
    /// An optimization is applied and committed.
    Active,
    /// Recovering a journal left open by a crash.
    Recovering,
}

/// One session as the journal holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionSummary {
    pub id: String,
    pub profile: String,
    pub state: SessionState,
    pub started_unix: i64,
    pub mutations: u32,
}

/// Wire mirror of the core's `SessionStatus`. Its own type so the domain
/// enum can change without changing the protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SessionState {
    Active,
    Committed,
    Restored,
    Failed,
    Crashed,
    Recovered,
}

/// The result of `ActivateProfile`, `Deactivate` or `ForceRollback`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransactionReport {
    pub success: bool,
    pub session: SessionSummary,
    pub rolled_back: bool,
    /// False when a rollback left something unrestored -- the one case the
    /// user must be told about loudly.
    pub rollback_complete: bool,
    pub results: Vec<ResultLine>,
}

/// One adapter step, as the user may see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResultLine {
    pub success: bool,
    pub action: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileList {
    pub profiles: Vec<String>,
    pub selected: String,
}

/// Any decoded payload, tagged by the envelope's message type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Request(Request),
    Response(Response),
    Event(Event),
}
