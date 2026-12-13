//! Argument parsing and every command, against a scripted service.
//! Portable: the real pipe and service are in `end_to_end.rs`.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::io::{self, Cursor, Read, Write};
use std::time::Duration;

use zerphyx_cli::{Command, Failure, Outcome, UsageError, execute, parse};
use zerphyx_ipc::{
    Client, ClientError, Event, Frame, Message, ProfileList, RejectReason, Request, Response,
    ResultLine, ServiceState, SessionState, SessionSummary, Status, TransactionReport, read_frame,
};
use zerphyx_peer::Expected;

fn args(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

#[test]
fn defaults_expect_the_installed_service_on_its_pipe() {
    let options = parse(args("status")).unwrap();
    assert_eq!(options.pipe, zerphyx_ipc::PIPE_NAME);
    assert_eq!(options.server, Expected::service());
    assert_eq!(options.timeout, Duration::from_secs(10));
    assert!(!options.verbose);
    assert_eq!(options.command, Command::Status);
}

#[test]
fn options_go_before_or_after_the_command() {
    let options = parse(args(
        r"activate ultra --pipe \\.\pipe\x --console-service -v --timeout 3",
    ))
    .unwrap();
    assert_eq!(options.pipe, r"\\.\pipe\x");
    assert_eq!(options.server, Expected::Console);
    assert_eq!(options.timeout, Duration::from_secs(3));
    assert!(options.verbose);
    assert_eq!(options.command, Command::Activate(Some("ultra".to_owned())));

    let options = parse(args("--service ZerphyxTest deactivate")).unwrap();
    assert_eq!(
        options.server,
        Expected::Service {
            name: "ZerphyxTest".to_owned()
        }
    );
}

#[test]
fn every_command_parses() {
    let cases = [
        ("status", Command::Status),
        ("profiles", Command::Profiles),
        ("select ultra", Command::Select("ultra".to_owned())),
        ("activate", Command::Activate(None)),
        (
            "activate standard",
            Command::Activate(Some("standard".to_owned())),
        ),
        ("deactivate", Command::Deactivate),
        ("history", Command::History(10)),
        ("history 3", Command::History(3)),
        ("rollback 1-2-3", Command::Rollback("1-2-3".to_owned())),
        ("help", Command::Help),
        ("--help", Command::Help),
    ];
    for (line, command) in cases {
        assert_eq!(parse(args(line)).unwrap().command, command, "{line}");
    }
}

#[test]
fn bad_command_lines_are_usage_errors() {
    for line in [
        "",
        "frobnicate",
        "status extra",
        "select",
        "select a b",
        "activate a b",
        "history 0",
        "history -1",
        "history lots",
        "rollback",
        "status --pipe",
        "status --timeout soon",
        "status --unknown",
        "status --service Zerphyx --console-service",
    ] {
        let error: UsageError = parse(args(line)).unwrap_err();
        assert!(!error.0.is_empty(), "{line}");
    }
}

/// A service whose answers are fixed up front. Each reply frame gets the
/// correlation id of the request it answers, counted as the client does.
struct Scripted {
    replies: Cursor<Vec<u8>>,
    sent: Vec<u8>,
}

impl Scripted {
    /// `Hello` is acknowledged first; then `responses` in order, each
    /// preceded by its events.
    fn new(responses: Vec<(Vec<Event>, Response)>) -> Self {
        let mut bytes = Frame::response(1, Response::Ack).encode().unwrap();
        for (id, (events, response)) in (2..).zip(responses) {
            for event in events {
                bytes.extend(Frame::event(event).encode().unwrap());
            }
            bytes.extend(Frame::response(id, response).encode().unwrap());
        }
        Self {
            replies: Cursor::new(bytes),
            sent: Vec::new(),
        }
    }
}

impl Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.replies.read(buf)
    }
}

impl Write for Scripted {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.sent.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Run {
    result: Result<Outcome, Failure>,
    output: String,
    requests: Vec<Request>,
    events: Vec<Event>,
}

fn run(command: Command, responses: Vec<(Vec<Event>, Response)>) -> Run {
    let mut stream = Scripted::new(responses);
    let mut output = Vec::new();
    let (result, events) = {
        let mut client = Client::handshake(&mut stream).unwrap();
        let result = execute(&mut client, &command, &mut output);
        (result, client.take_events())
    };
    let mut cursor = Cursor::new(stream.sent);
    let mut requests = Vec::new();
    while let Ok(frame) = read_frame(&mut cursor) {
        let Message::Request(request) = frame.message else {
            panic!("the client sent {:?}", frame.message);
        };
        requests.push(request);
    }
    Run {
        result,
        output: String::from_utf8(output).unwrap(),
        requests,
        events,
    }
}

fn hello() -> Request {
    Request::Hello {
        protocol_version: zerphyx_ipc::PROTOCOL_VERSION,
    }
}

fn session(profile: &str, state: SessionState) -> SessionSummary {
    SessionSummary {
        id: "1765584000-77-1".to_owned(),
        profile: profile.to_owned(),
        state,
        started_unix: 1_765_584_000,
        mutations: 3,
    }
}

fn report(success: bool, rolled_back: bool, rollback_complete: bool) -> TransactionReport {
    TransactionReport {
        success,
        session: session("standard", SessionState::Committed),
        rolled_back,
        rollback_complete,
        results: vec![
            ResultLine {
                success: true,
                action: "power_plan".to_owned(),
                message: "High performance active".to_owned(),
            },
            ResultLine {
                success,
                action: "timer".to_owned(),
                message: "1 ms".to_owned(),
            },
        ],
    }
}

fn profile_list() -> Response {
    Response::ProfileList(ProfileList {
        profiles: vec!["standard".to_owned(), "ultra".to_owned()],
        selected: "ultra".to_owned(),
    })
}

#[test]
fn activate_runs_one_transaction_for_the_named_profile() {
    let run = run(
        Command::Activate(Some("standard".to_owned())),
        vec![(
            vec![Event::MutationApplied {
                kind: "PowerPlan".to_owned(),
                target: "power".to_owned(),
            }],
            Response::TransactionResult(report(true, false, true)),
        )],
    );
    assert_eq!(run.result.unwrap(), Outcome::Done);
    assert_eq!(
        run.requests,
        [
            hello(),
            Request::ActivateProfile {
                name: "standard".to_owned()
            }
        ]
    );
    assert!(
        run.output
            .starts_with("activated standard (session 1765584000-77-1, 3 mutation(s))\n"),
        "{}",
        run.output
    );
    assert!(run.output.contains("  ok   timer: 1 ms"), "{}", run.output);
    assert_eq!(run.events.len(), 1, "events are kept for --verbose");
}

#[test]
fn activate_without_a_name_uses_the_selected_profile() {
    let run = run(
        Command::Activate(None),
        vec![
            (vec![], profile_list()),
            (
                vec![],
                Response::TransactionResult(report(true, false, true)),
            ),
        ],
    );
    assert_eq!(run.result.unwrap(), Outcome::Done);
    assert_eq!(
        run.requests,
        [
            hello(),
            Request::ListProfiles,
            Request::ActivateProfile {
                name: "ultra".to_owned()
            }
        ]
    );
}

#[test]
fn a_failed_activation_says_whether_anything_is_left_applied() {
    let undone = run(
        Command::Activate(Some("standard".to_owned())),
        vec![(
            vec![],
            Response::TransactionResult(report(false, true, true)),
        )],
    );
    assert_eq!(undone.result.unwrap(), Outcome::Failed);
    assert!(
        undone
            .output
            .contains("everything it changed was rolled back")
    );
    assert!(
        undone.output.contains("  FAIL timer: 1 ms"),
        "{}",
        undone.output
    );

    let left = run(
        Command::Activate(Some("standard".to_owned())),
        vec![(
            vec![],
            Response::TransactionResult(report(false, true, false)),
        )],
    );
    assert_eq!(left.result.unwrap(), Outcome::RollbackIncomplete);
    assert_eq!(Outcome::RollbackIncomplete.exit_code(), 3);
    assert!(left.output.contains("DID NOT COMPLETE"), "{}", left.output);
}

#[test]
fn an_unknown_profile_is_the_services_refusal_not_a_guess() {
    let run = run(
        Command::Activate(Some("competitive".to_owned())),
        vec![(
            vec![],
            Response::Reject {
                reason: RejectReason::UnknownProfile,
                detail: "no profile 'competitive'".to_owned(),
            },
        )],
    );
    let failure = run.result.unwrap_err();
    assert!(matches!(
        failure,
        Failure::Client(ClientError::Rejected {
            reason: RejectReason::UnknownProfile,
            ..
        })
    ));
    assert_eq!(
        failure.to_string(),
        "the service refused: no profile 'competitive' (UnknownProfile)"
    );
    assert!(run.output.is_empty());
}

#[test]
fn deactivate_and_rollback_report_the_restore() {
    let restored = TransactionReport {
        session: session("standard", SessionState::Restored),
        ..report(true, false, true)
    };
    let run_off = run(
        Command::Deactivate,
        vec![(vec![], Response::TransactionResult(restored.clone()))],
    );
    assert_eq!(run_off.result.unwrap(), Outcome::Done);
    assert_eq!(run_off.requests, [hello(), Request::Deactivate]);
    assert!(
        run_off
            .output
            .starts_with("deactivated standard (session 1765584000-77-1 restored)")
    );

    let forced = run(
        Command::Rollback("1765584000-77-1".to_owned()),
        vec![(vec![], Response::TransactionResult(restored))],
    );
    assert_eq!(forced.result.unwrap(), Outcome::Done);
    assert_eq!(
        forced.requests,
        [
            hello(),
            Request::ForceRollback {
                session_id: "1765584000-77-1".to_owned()
            }
        ]
    );

    let incomplete = run(
        Command::Deactivate,
        vec![(
            vec![],
            Response::TransactionResult(report(false, true, false)),
        )],
    );
    assert_eq!(incomplete.result.unwrap(), Outcome::RollbackIncomplete);
}

#[test]
fn status_profiles_select_and_history_print_what_the_service_says() {
    let status = run(
        Command::Status,
        vec![(
            vec![],
            Response::Status(Status {
                state: ServiceState::Active,
                selected_profile: "standard".to_owned(),
                active_session: Some(session("standard", SessionState::Committed)),
            }),
        )],
    );
    assert_eq!(status.result.unwrap(), Outcome::Done);
    assert_eq!(
        status.output,
        "service:  active\nselected: standard\n\
         active:   1765584000-77-1  standard  committed  3 mutation(s)  started 1765584000 (unix)\n"
    );

    let profiles = run(Command::Profiles, vec![(vec![], profile_list())]);
    assert_eq!(profiles.output, "  standard\n* ultra\n");

    let select = run(
        Command::Select("ultra".to_owned()),
        vec![(vec![], Response::Ack)],
    );
    assert_eq!(select.output, "selected ultra\n");
    assert_eq!(
        select.requests,
        [
            hello(),
            Request::SetProfile {
                name: "ultra".to_owned()
            }
        ]
    );

    let history = run(
        Command::History(5),
        vec![(vec![], Response::JournalHistory(Vec::new()))],
    );
    assert_eq!(history.output, "no sessions in the journal\n");
    assert_eq!(
        history.requests,
        [hello(), Request::GetJournalHistory { limit: 5 }]
    );
}

#[test]
fn an_answer_of_the_wrong_kind_is_a_protocol_violation() {
    let run = run(Command::Status, vec![(vec![], Response::Ack)]);
    assert!(matches!(
        run.result,
        Err(Failure::Client(ClientError::Protocol(_)))
    ));
}
