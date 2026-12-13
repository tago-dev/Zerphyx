//! Domain values onto the protocol's own types. The only place the two
//! meet, so either can change without the other noticing until here.

use zerphyx_core::{ActionResult, OptimizationSession, SessionStatus, TransactionOutcome};
use zerphyx_ipc::{ResultLine, SessionState, SessionSummary, TransactionReport};

#[must_use]
pub const fn session_state(status: SessionStatus) -> SessionState {
    match status {
        SessionStatus::Active => SessionState::Active,
        SessionStatus::Committed => SessionState::Committed,
        SessionStatus::Restored => SessionState::Restored,
        SessionStatus::Failed => SessionState::Failed,
        SessionStatus::Crashed => SessionState::Crashed,
        SessionStatus::Recovered => SessionState::Recovered,
    }
}

#[must_use]
pub fn session_summary(session: &OptimizationSession) -> SessionSummary {
    SessionSummary {
        id: session.id.clone(),
        profile: session.profile_name.clone(),
        state: session_state(session.status),
        started_unix: session.started_unix,
        mutations: u32::try_from(session.mutations.len()).unwrap_or(u32::MAX),
    }
}

#[must_use]
pub fn result_line(result: &ActionResult) -> ResultLine {
    ResultLine {
        success: result.success(),
        action: result.action().to_owned(),
        message: result.message().to_owned(),
    }
}

#[must_use]
pub fn transaction_report(outcome: &TransactionOutcome) -> TransactionReport {
    TransactionReport {
        success: outcome.success,
        session: session_summary(&outcome.session),
        rolled_back: outcome.rolled_back,
        rollback_complete: outcome.rollback_complete,
        results: outcome.results.iter().map(result_line).collect(),
    }
}
