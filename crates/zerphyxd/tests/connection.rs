//! The per-connection gate: Hello first, and changes only from an
//! interactive session.

use zerphyx_ipc::{PROTOCOL_VERSION, RejectReason, Request, Response};
use zerphyxd::connection::{Admission, Authorization, Caller, Gate};

const DESKTOP: Caller = Caller {
    pid: 10,
    session_id: Some(1),
};
const SERVICE_SESSION: Caller = Caller {
    pid: 11,
    session_id: Some(0),
};
const UNKNOWN_SESSION: Caller = Caller {
    pid: 12,
    session_id: None,
};

fn hello(version: u32) -> Request {
    Request::Hello {
        protocol_version: version,
    }
}

fn reason(admission: &Admission) -> Option<RejectReason> {
    match admission {
        Admission::Answer(Response::Reject { reason, .. })
        | Admission::Close(Response::Reject { reason, .. }) => Some(*reason),
        _ => None,
    }
}

fn greeted() -> Gate {
    let mut gate = Gate::new(Authorization::Verified);
    assert_eq!(
        gate.admit(&hello(PROTOCOL_VERSION), &DESKTOP),
        Admission::Answer(Response::Ack)
    );
    gate
}

#[test]
fn only_session_zero_and_unknown_sessions_are_not_interactive() {
    assert!(DESKTOP.is_interactive());
    assert!(!SERVICE_SESSION.is_interactive());
    assert!(!UNKNOWN_SESSION.is_interactive());
}

#[test]
fn anything_before_hello_closes_the_connection() {
    for first in [Request::GetStatus, Request::Deactivate] {
        let mut gate = Gate::new(Authorization::Verified);
        let admission = gate.admit(&first, &DESKTOP);
        assert!(matches!(admission, Admission::Close(_)), "{first:?}");
        assert_eq!(reason(&admission), Some(RejectReason::HelloRequired));
        assert!(!gate.greeted());
    }
}

#[test]
fn another_protocol_version_closes_the_connection() {
    for version in [0, PROTOCOL_VERSION + 1, u32::MAX] {
        let mut gate = Gate::new(Authorization::Verified);
        let admission = gate.admit(&hello(version), &DESKTOP);
        assert!(matches!(admission, Admission::Close(_)));
        assert_eq!(reason(&admission), Some(RejectReason::VersionMismatch));
        assert!(!gate.greeted());
    }
}

#[test]
fn a_second_hello_is_refused_but_keeps_the_connection() {
    let mut gate = greeted();
    let admission = gate.admit(&hello(PROTOCOL_VERSION), &DESKTOP);
    assert!(matches!(admission, Admission::Answer(_)));
    assert_eq!(reason(&admission), Some(RejectReason::InvalidRequest));
}

#[test]
fn reads_pass_from_any_session_changes_only_from_an_interactive_one() {
    let reads = [
        Request::GetStatus,
        Request::ListProfiles,
        Request::GetJournalHistory { limit: 1 },
    ];
    let changes = [
        Request::SetProfile {
            name: "ultra".to_owned(),
        },
        Request::ActivateProfile {
            name: "standard".to_owned(),
        },
        Request::Deactivate,
        Request::ForceRollback {
            session_id: "s".to_owned(),
        },
    ];
    for caller in [DESKTOP, SERVICE_SESSION, UNKNOWN_SESSION] {
        let mut gate = greeted();
        for request in &reads {
            assert_eq!(gate.admit(request, &caller), Admission::Forward);
        }
        for request in &changes {
            let admission = gate.admit(request, &caller);
            if caller.is_interactive() {
                assert_eq!(admission, Admission::Forward, "{request:?}");
            } else {
                assert_eq!(
                    reason(&admission),
                    Some(RejectReason::NotInteractive),
                    "{request:?} from {caller:?}"
                );
                assert!(matches!(admission, Admission::Answer(_)));
            }
        }
    }
}

#[test]
fn a_refused_client_is_disconnected_before_hello() {
    let mut gate = Gate::new(Authorization::Refused(
        "the client is not signed".to_owned(),
    ));
    let admission = gate.admit(&hello(PROTOCOL_VERSION), &DESKTOP);
    assert_eq!(reason(&admission), Some(RejectReason::NotAuthorized));
    assert!(matches!(admission, Admission::Close(_)));
    assert!(!gate.greeted());
}

#[test]
fn an_unchecked_client_is_served_like_a_verified_one() {
    let mut gate = Gate::new(Authorization::Unchecked);
    assert_eq!(
        gate.admit(&hello(PROTOCOL_VERSION), &DESKTOP),
        Admission::Answer(Response::Ack)
    );
    assert_eq!(
        gate.admit(&Request::GetStatus, &DESKTOP),
        Admission::Forward
    );
}
