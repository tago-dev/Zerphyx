//! The whole service loop over a real pipe, with fakes behind the host:
//! clients, the gate, the host thread, status while busy and events.

#![cfg(windows)]
// Thread plumbing sits outside `#[test]` bodies.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use zerphyx_core::{
    AdapterRegistry, MutationKind, PolicyEngine, PolicyTable, RegistryTweak, SafetyValidator,
    Transaction,
};
use zerphyx_ipc::{
    ClientError, Event, Frame, Message, ReadError, RejectReason, Request, Response, ServiceState,
    read_frame, write_frame,
};
use zerphyx_peer::signature::KeyPin;
use zerphyx_platform::{CLIENT_ACCESS, PipeListener, PipeSecurity};
use zerphyx_testkit::{
    FakeAdapter, FakeClock, FakeJournal, FakePrivilege, FakeProcessQuery, FakeSystem,
    RecordingLogSink,
};
use zerphyxd::connection::ClientTrust;
use zerphyxd::host::{Host, Ports};
use zerphyxd::server::{Command, Shared, run_host, serve};

/// As in the platform pipe tests: the service DACL plus the creator, so an
/// unelevated test can create the instances `accept` needs.
const TEST_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)";
const TIMEOUT: Duration = Duration::from_secs(10);

fn unique_name() -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    format!(
        r"\\.\pipe\zerphyxd-test-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// A running service on `name`, fakes behind it, accepting any client: the
/// test executable is not signed. The host lives on its own thread, as in
/// `main`; dropping the returned sender stops it.
fn start_service(name: &str) -> (mpsc::Sender<zerphyxd::server::Command>, Arc<Shared>) {
    start_service_trusting(name, ClientTrust::AnyClient)
}

fn start_service_trusting(
    name: &str,
    trust: ClientTrust,
) -> (mpsc::Sender<zerphyxd::server::Command>, Arc<Shared>) {
    let (commands, inbox) = mpsc::channel();
    let (ready, shared_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let system = FakeSystem::new();
        system.seed("active_scheme", "balanced-guid");
        system.seed("system", 156_250_u32);
        let power = FakeAdapter::new(MutationKind::PowerPlan, &system);
        let priority = FakeAdapter::new(MutationKind::ProcessPriority, &system);
        let timer = FakeAdapter::new(MutationKind::TimerResolution, &system);
        let log = RecordingLogSink::new();
        let clock = FakeClock::default();
        let engine = PolicyEngine::new(PolicyTable::new(
            "hp-guid",
            ["WinDefend"],
            ["SysMain"],
            Vec::<RegistryTweak>::new(),
            [("Counter-Strike 2", "cs2.exe")],
        ));
        let safety = SafetyValidator::new(["WinDefend"], ["SysMain"], Vec::new());
        let privilege = FakePrivilege::default();
        let processes = FakeProcessQuery::default();
        let mut adapters = AdapterRegistry::new();
        adapters.register(power.boxed());
        adapters.register(priority.boxed());
        adapters.register(timer.boxed());
        let journal = FakeJournal::new();
        let transaction = Transaction::new(adapters, journal.boxed(), &log, &clock);
        let mut host = Host::new(
            Ports {
                engine: &engine,
                safety: &safety,
                privilege: &privilege,
                processes: &processes,
                log: &log,
            },
            transaction,
        );
        let _ = host.start();
        let shared = Shared::new(host.status());
        ready.send(Arc::clone(&shared)).unwrap();
        run_host(&mut host, &inbox, &shared);
    });
    let shared = shared_rx.recv_timeout(TIMEOUT).unwrap();

    let mut listener = PipeListener::bind(name, PipeSecurity::from_sddl(TEST_SDDL)).unwrap();
    let server_commands = commands.clone();
    let server_shared = Arc::clone(&shared);
    let trust = Arc::new(trust);
    std::thread::spawn(move || serve(&mut listener, &server_commands, &server_shared, &trust));
    (commands, shared)
}

fn within<T: Send + 'static>(what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(f());
    });
    result
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|_| panic!("{what} did not finish within {TIMEOUT:?}"))
}

#[test]
fn a_client_activates_and_deactivates_through_the_service() {
    let name = unique_name();
    let _service = start_service(&name);

    within("the session", move || {
        let mut client = zerphyx_ipc::client::connect(&name, TIMEOUT).unwrap();
        let Response::Status(status) = client.call(Request::GetStatus).unwrap() else {
            panic!("no status");
        };
        assert_eq!(status.state, ServiceState::Idle);

        let Response::TransactionResult(on) = client
            .call(Request::ActivateProfile {
                name: "standard".to_owned(),
            })
            .unwrap()
        else {
            panic!("no transaction result");
        };
        assert!(on.success, "{:?}", on.results);

        let Response::Status(status) = client.call(Request::GetStatus).unwrap() else {
            panic!("no status");
        };
        assert_eq!(status.state, ServiceState::Active);
        // The change was announced to subscribed clients.
        assert!(client.take_events().iter().any(|event| matches!(
            event,
            Event::StateChanged(s) if s.state == ServiceState::Active
        )));

        let Response::TransactionResult(off) = client.call(Request::Deactivate).unwrap() else {
            panic!("no transaction result");
        };
        assert!(off.success, "{:?}", off.results);
    });
}

#[test]
fn a_client_that_skips_hello_is_refused_and_disconnected() {
    let name = unique_name();
    let _service = start_service(&name);

    within("the raw client", move || {
        let mut pipe = std::fs::OpenOptions::new()
            .access_mode(CLIENT_ACCESS)
            .open(&name)
            .unwrap();
        write_frame(&mut pipe, &Frame::request(1, Request::Deactivate)).unwrap();
        let answer = read_frame(&mut pipe).unwrap();
        assert!(matches!(
            answer.message,
            Message::Response(Response::Reject {
                reason: RejectReason::HelloRequired,
                ..
            })
        ));
        // Then the service hangs up.
        assert!(matches!(
            read_frame(&mut pipe),
            Err(ReadError::Closed | ReadError::Io(_))
        ));
    });
}

/// Level 2: this test executable is not signed, so a service that trusts
/// only a signer refuses it before Hello, and hangs up.
#[test]
fn an_unsigned_client_is_refused_and_disconnected() {
    let name = unique_name();
    let _service = start_service_trusting(&name, ClientTrust::Signers(vec![KeyPin([7; 32])]));

    within("the unsigned client", move || {
        let mut pipe = std::fs::OpenOptions::new()
            .access_mode(CLIENT_ACCESS)
            .open(&name)
            .unwrap();
        let hello = Request::Hello {
            protocol_version: zerphyx_ipc::PROTOCOL_VERSION,
        };
        write_frame(&mut pipe, &Frame::request(1, hello)).unwrap();
        let answer = read_frame(&mut pipe).unwrap();
        let Message::Response(Response::Reject { reason, detail }) = answer.message else {
            panic!("expected a refusal, got {:?}", answer.message);
        };
        assert_eq!(reason, RejectReason::NotAuthorized);
        assert!(detail.contains("not signed"), "{detail}");
        assert!(matches!(
            read_frame(&mut pipe),
            Err(ReadError::Closed | ReadError::Io(_))
        ));
    });
}

#[test]
fn a_malformed_frame_ends_the_connection_but_not_the_service() {
    use std::io::Write;
    let name = unique_name();
    let _service = start_service(&name);

    let bad_name = name.clone();
    within("the bad client", move || {
        let mut pipe = std::fs::OpenOptions::new()
            .access_mode(CLIENT_ACCESS)
            .open(&bad_name)
            .unwrap();
        // A header claiming an unknown message type.
        pipe.write_all(&[2, 0, 0, 0, 9, 0, 0, 0, 1, 0, 0, 0, b'{', b'}'])
            .unwrap();
        assert!(read_frame(&mut pipe).is_err());
    });
    within("a good client afterwards", move || {
        let mut client = zerphyx_ipc::client::connect(&name, TIMEOUT).unwrap();
        assert!(matches!(
            client.call(Request::GetStatus),
            Ok(Response::Status(_))
        ));
    });
}

#[test]
fn several_clients_are_served_at_once() {
    let name = unique_name();
    let _service = start_service(&name);

    let clients: Vec<_> = (0..4)
        .map(|_| {
            let name = name.clone();
            std::thread::spawn(move || {
                let mut client = zerphyx_ipc::client::connect(&name, TIMEOUT).unwrap();
                for _ in 0..5 {
                    assert!(matches!(
                        client.call(Request::ListProfiles),
                        Ok(Response::ProfileList(_))
                    ));
                }
            })
        })
        .collect();
    within("four clients", move || {
        for client in clients {
            client.join().unwrap();
        }
    });
}

#[test]
fn status_is_answered_while_a_change_is_in_progress() {
    // Hold the busy flag the way an in-flight transaction does: a second
    // change is refused, a status read still answers -- as Busy.
    let name = unique_name();
    let (_commands, shared) = start_service(&name);
    let _held = shared.begin_change().unwrap();

    within("calls while busy", move || {
        let mut client = zerphyx_ipc::client::connect(&name, TIMEOUT).unwrap();
        let Response::Status(status) = client.call(Request::GetStatus).unwrap() else {
            panic!("no status");
        };
        assert_eq!(status.state, ServiceState::Busy);
        assert!(matches!(
            client.call(Request::Deactivate),
            Err(ClientError::Rejected {
                reason: RejectReason::Busy,
                ..
            })
        ));
    });
}

#[test]
fn stopping_the_host_ends_the_active_session() {
    // What the SCM's stop does: Command::Stop to the host. The session that
    // is active must be rolled back before the host loop returns.
    let name = unique_name();
    let (commands, shared) = start_service(&name);

    within("activate, then stop", move || {
        let mut client = zerphyx_ipc::client::connect(&name, TIMEOUT).unwrap();
        let Response::TransactionResult(on) = client
            .call(Request::ActivateProfile {
                name: "standard".to_owned(),
            })
            .unwrap()
        else {
            panic!("no transaction result");
        };
        assert!(on.success, "{:?}", on.results);
        assert_eq!(shared.status().state, ServiceState::Active);

        commands.send(Command::Stop).unwrap();
        let deadline = std::time::Instant::now() + TIMEOUT;
        while shared.status().state != ServiceState::Idle {
            assert!(std::time::Instant::now() < deadline, "still active");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(shared.status().active_session.is_none());

        // Nothing is answered after the stop: the host loop is gone.
        assert!(client.call(Request::Deactivate).is_err());
    });
}
