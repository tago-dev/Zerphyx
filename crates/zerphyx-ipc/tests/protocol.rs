//! The wire protocol, decoded as a hostile peer would send it.

// Helpers sit outside `#[test]` functions; a broken fixture must abort.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zerphyx_ipc::{
    DecodeError, EncodeError, Event, Frame, HEADER_LEN, Header, MAX_PAYLOAD, Message, MessageType,
    PROTOCOL_VERSION, ProfileList, RejectReason, Request, Response, ResultLine, ServiceState,
    SessionState, SessionSummary, Status, TransactionReport,
};

fn session() -> SessionSummary {
    SessionSummary {
        id: "s-1".to_owned(),
        profile: "competitive".to_owned(),
        state: SessionState::Committed,
        started_unix: -5,
        mutations: 7,
    }
}

fn status() -> Status {
    Status {
        state: ServiceState::Active,
        selected_profile: "competitive".to_owned(),
        active_session: Some(session()),
    }
}

fn every_frame() -> Vec<Frame> {
    let requests = [
        Request::Hello {
            protocol_version: PROTOCOL_VERSION,
        },
        Request::GetStatus,
        Request::ListProfiles,
        Request::SetProfile {
            name: "balanced".to_owned(),
        },
        Request::ActivateProfile {
            name: "competitive".to_owned(),
        },
        Request::Deactivate,
        Request::GetJournalHistory { limit: 20 },
        Request::ForceRollback {
            session_id: "s-1".to_owned(),
        },
    ];
    let responses = [
        Response::Ack,
        Response::Reject {
            reason: RejectReason::VersionMismatch,
            detail: "service speaks 1".to_owned(),
        },
        Response::Status(status()),
        Response::TransactionResult(TransactionReport {
            success: false,
            session: session(),
            rolled_back: true,
            rollback_complete: false,
            results: vec![ResultLine {
                success: false,
                action: "service_apply".to_owned(),
                message: "Ação negada — 拒绝".to_owned(),
            }],
        }),
        Response::ProfileList(ProfileList {
            profiles: vec!["competitive".to_owned(), "balanced".to_owned()],
            selected: "competitive".to_owned(),
        }),
        Response::JournalHistory(vec![session(), session()]),
    ];
    let events = [
        Event::StateChanged(status()),
        Event::GameDetected {
            process_name: "game.exe".to_owned(),
            pid: 4242,
        },
        Event::GameExited {
            process_name: "game.exe".to_owned(),
            pid: 4242,
        },
        Event::MutationApplied {
            kind: "registry_value".to_owned(),
            target: r"HKEY_LOCAL_MACHINE\X|Y".to_owned(),
        },
        Event::TransactionFailed {
            session_id: "s-1".to_owned(),
            reason: "verify failed".to_owned(),
        },
        Event::RecoveryCompleted {
            found: 1,
            recovered: 1,
            failed: 0,
        },
        Event::LogLine {
            level: "Info".to_owned(),
            message: "ready".to_owned(),
        },
    ];

    let mut frames = Vec::new();
    for (id, request) in (1..).zip(requests) {
        frames.push(Frame::request(id, request));
    }
    for (id, response) in (100..).zip(responses) {
        frames.push(Frame::response(id, response));
    }
    frames.extend(events.into_iter().map(Frame::event));
    frames
}

/// A raw frame with an arbitrary header and payload, bypassing the encoder.
fn raw(kind: u16, flags: u16, id: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(&kind.to_le_bytes());
    bytes.extend_from_slice(&flags.to_le_bytes());
    bytes.extend_from_slice(&id.to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

#[test]
fn every_message_round_trips() {
    for frame in every_frame() {
        let bytes = frame.encode().unwrap();
        assert_eq!(Frame::decode_bytes(&bytes).unwrap(), frame);
    }
}

#[test]
fn the_wire_format_is_pinned() {
    // A change here breaks every deployed client: bump PROTOCOL_VERSION.
    let bytes = Frame::request(
        7,
        Request::Hello {
            protocol_version: 1,
        },
    )
    .encode()
    .unwrap();
    let payload = br#"{"Hello":{"protocol_version":1}}"#;
    let length = u8::try_from(payload.len()).unwrap();
    assert_eq!(
        &bytes[..HEADER_LEN],
        &[length, 0, 0, 0, 1, 0, 0, 0, 7, 0, 0, 0]
    );
    assert_eq!(&bytes[HEADER_LEN..], payload);

    let event = Frame::event(Event::RecoveryCompleted {
        found: 1,
        recovered: 1,
        failed: 0,
    })
    .encode()
    .unwrap();
    assert_eq!(
        &event[HEADER_LEN..],
        br#"{"RecoveryCompleted":{"found":1,"recovered":1,"failed":0}}"#
    );
    assert_eq!(
        Frame::response(3, Response::Ack).encode().unwrap()[HEADER_LEN..],
        *br#""Ack""#
    );
}

#[test]
fn unknown_variants_and_fields_are_refused_not_ignored() {
    for payload in [
        &br#""RunCleanup""#[..],                             // not in v1
        br#"{"ActivateProfile":{"name":"x","force":true}}"#, // extra field
        br#"{"ActivateProfile":{}}"#,                        // missing field
        br#"{"Hello":{"protocol_version":-1}}"#,             // wrong type
        br#""getstatus""#,                                   // case matters
        br#"{"GetStatus":null,"Deactivate":null}"#,          // two variants
        br#""GetStatus" "Deactivate""#,                      // trailing data
        b"",
    ] {
        let result = Frame::decode_bytes(&raw(1, 0, 1, payload));
        assert!(
            matches!(result, Err(DecodeError::Payload(_))),
            "{} decoded as {result:?}",
            String::from_utf8_lossy(payload)
        );
    }

    // A response with an unknown field inside a nested struct.
    let nested =
        br#"{"Status":{"state":"Idle","selected_profile":"c","active_session":null,"extra":1}}"#;
    assert!(matches!(
        Frame::decode_bytes(&raw(2, 0, 1, nested)),
        Err(DecodeError::Payload(_))
    ));
}

#[test]
fn a_payload_is_decoded_as_the_type_its_header_declares() {
    // A valid request payload under a response header is not a response.
    let bytes = raw(2, 0, 1, br#""GetStatus""#);
    assert!(matches!(
        Frame::decode_bytes(&bytes),
        Err(DecodeError::Payload(_))
    ));
}

#[test]
fn an_oversized_length_is_refused_from_the_header_alone() {
    let mut head = [0_u8; HEADER_LEN];
    head[..4].copy_from_slice(&(MAX_PAYLOAD + 1).to_le_bytes());
    head[4] = 1;
    head[8] = 1;
    assert_eq!(
        Header::parse(&head),
        Err(DecodeError::TooLarge(MAX_PAYLOAD + 1))
    );

    head[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(Header::parse(&head), Err(DecodeError::TooLarge(u32::MAX)));

    head[..4].copy_from_slice(&MAX_PAYLOAD.to_le_bytes());
    assert_eq!(Header::parse(&head).unwrap().length, MAX_PAYLOAD);
}

#[test]
fn malformed_headers_are_refused() {
    let ok = br#""GetStatus""#;
    assert_eq!(
        Frame::decode_bytes(&raw(0, 0, 1, ok)),
        Err(DecodeError::UnknownType(0))
    );
    assert_eq!(
        Frame::decode_bytes(&raw(4, 0, 1, ok)),
        Err(DecodeError::UnknownType(4))
    );
    assert_eq!(
        Frame::decode_bytes(&raw(1, 0x8000, 1, ok)),
        Err(DecodeError::ReservedFlags(0x8000))
    );
    // Requests and responses are correlated; events are not.
    assert_eq!(
        Frame::decode_bytes(&raw(1, 0, 0, ok)),
        Err(DecodeError::BadCorrelation(MessageType::Request, 0))
    );
    assert_eq!(
        Frame::decode_bytes(&raw(2, 0, 0, br#""Ack""#)),
        Err(DecodeError::BadCorrelation(MessageType::Response, 0))
    );
    let log = br#"{"LogLine":{"level":"Info","message":"x"}}"#;
    assert_eq!(
        Frame::decode_bytes(&raw(3, 0, 9, log)),
        Err(DecodeError::BadCorrelation(MessageType::Event, 9))
    );
    assert!(Frame::decode_bytes(&raw(3, 0, 0, log)).is_ok());
}

#[test]
fn the_payload_must_be_exactly_the_declared_length() {
    let mut bytes = raw(1, 0, 1, br#""GetStatus""#);
    bytes.push(b' ');
    assert!(matches!(
        Frame::decode_bytes(&bytes),
        Err(DecodeError::LengthMismatch { .. })
    ));
    bytes.truncate(bytes.len() - 3);
    assert!(matches!(
        Frame::decode_bytes(&bytes),
        Err(DecodeError::LengthMismatch { .. })
    ));
    assert_eq!(
        Frame::decode_bytes(&bytes[..5]),
        Err(DecodeError::Truncated(5))
    );
}

#[test]
fn the_encoder_refuses_what_the_decoder_would() {
    assert_eq!(
        Frame::request(0, Request::GetStatus).encode(),
        Err(EncodeError::BadCorrelation(MessageType::Request, 0))
    );
    let mut event = Frame::event(Event::LogLine {
        level: "Info".to_owned(),
        message: String::new(),
    });
    event.correlation_id = 3;
    assert!(matches!(
        event.encode(),
        Err(EncodeError::BadCorrelation(..))
    ));

    let huge = Frame::event(Event::LogLine {
        level: "Info".to_owned(),
        message: "x".repeat(MAX_PAYLOAD as usize),
    });
    assert!(matches!(huge.encode(), Err(EncodeError::TooLarge(_))));
}

#[test]
fn only_the_documented_requests_are_mutating() {
    let mutating: Vec<_> = every_frame()
        .into_iter()
        .filter_map(|frame| match frame.message {
            Message::Request(request) => Some((format!("{request:?}"), request.is_mutating())),
            _ => None,
        })
        .collect();
    for (request, is_mutating) in mutating {
        let expected = [
            "SetProfile",
            "ActivateProfile",
            "Deactivate",
            "ForceRollback",
        ]
        .iter()
        .any(|name| request.starts_with(name));
        assert_eq!(is_mutating, expected, "{request}");
    }
}

proptest! {
    /// Whatever arrives, decoding returns; it never panics or over-reads.
    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = Frame::decode_bytes(&bytes);
    }

    /// A valid header in front of garbage: the payload decoder must cope.
    #[test]
    fn arbitrary_payloads_never_panic(
        kind in 1_u16..=3,
        payload in proptest::collection::vec(any::<u8>(), 0..512),
    ) {
        let id = u32::from(kind != 3);
        let _ = Frame::decode_bytes(&raw(kind, 0, id, &payload));
    }

    /// Any text a user can name a profile survives the trip unchanged.
    #[test]
    fn any_profile_name_round_trips(name in any::<String>(), id in 1_u32..) {
        let frame = Frame::request(id, Request::ActivateProfile { name });
        prop_assert_eq!(Frame::decode_bytes(&frame.encode().unwrap()).unwrap(), frame);
    }
}
