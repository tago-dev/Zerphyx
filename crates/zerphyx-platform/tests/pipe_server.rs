//! The pipe, server and client together, over a real named pipe.
//!
//! Unelevated is the interesting case: it is what a hostile local user is.
//! The CI runner is elevated, where `Administrators` legitimately has full
//! control; the tests that depend on that say which side they are on.

#![cfg(windows)]
// Thread and fixture plumbing sits outside `#[test]` bodies.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE};
use windows::core::HSTRING;
use zerphyx_core::Privilege;
use zerphyx_ipc::{
    Event, Frame, Message, ReadError, Request, Response, ServiceState, Status, read_frame,
    write_frame,
};
use zerphyx_platform::pipe_server::SERVICE_PIPE_SDDL;
use zerphyx_platform::{CLIENT_ACCESS, PipeListener, PipeSecurity, PrivilegeAdapter};

/// The service DACL plus full control for whoever created the pipe (`OW`),
/// so an unelevated test can create the instances `accept` needs.
const TEST_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)";

const TIMEOUT: Duration = Duration::from_secs(10);

fn unique_name() -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    format!(
        r"\\.\pipe\zerphyx-test-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

fn status() -> Status {
    Status {
        state: ServiceState::Idle,
        selected_profile: "competitive".to_owned(),
        active_session: None,
    }
}

/// Opens the pipe as a raw client, with the access the real client asks.
fn open_raw(name: &str) -> File {
    std::fs::OpenOptions::new()
        .access_mode(CLIENT_ACCESS)
        .open(name)
        .unwrap()
}

/// Runs `f` on a thread and fails the test if it does not finish in time,
/// so a deadlock is a failure, not a hung CI job.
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
fn the_client_and_server_agree_on_the_access_mask() {
    assert_eq!(zerphyx_ipc::CLIENT_ACCESS, CLIENT_ACCESS);
}

#[test]
fn a_client_handshakes_calls_and_receives_events() {
    let name = unique_name();
    let mut listener = PipeListener::bind(&name, PipeSecurity::from_sddl(TEST_SDDL)).unwrap();

    let server = std::thread::spawn(move || {
        let connection = listener.accept().unwrap();
        // The kernel names the client process: this test.
        assert_eq!(connection.client_pid(), std::process::id());

        let hello = read_frame(&connection).unwrap();
        assert!(matches!(
            hello.message,
            Message::Request(Request::Hello { .. })
        ));
        write_frame(
            &connection,
            &Frame::response(hello.correlation_id, Response::Ack),
        )
        .unwrap();

        let request = read_frame(&connection).unwrap();
        assert_eq!(request.message, Message::Request(Request::GetStatus));
        // An event before the response: the client must set it aside.
        write_frame(
            &connection,
            &Frame::event(Event::LogLine {
                level: "Info".to_owned(),
                message: "busy".to_owned(),
            }),
        )
        .unwrap();
        write_frame(
            &connection,
            &Frame::response(request.correlation_id, Response::Status(status())),
        )
        .unwrap();

        // The client hangs up: a clean end of stream, not an error.
        let end = read_frame(&connection);
        assert!(matches!(end, Err(ReadError::Closed)), "{end:?}");
    });

    within("the client", move || {
        let mut client = zerphyx_ipc::client::connect(&name, TIMEOUT).unwrap();
        assert_eq!(
            client.call(Request::GetStatus).unwrap(),
            Response::Status(status())
        );
        assert_eq!(client.take_events().len(), 1);
    });
    server.join().unwrap();
}

#[test]
fn a_name_that_is_already_held_cannot_be_bound() {
    // FILE_FLAG_FIRST_PIPE_INSTANCE: whoever holds the name first -- here,
    // a "squatter" -- makes the service fail loudly, rather than become a
    // second instance of someone else's pipe.
    let name = unique_name();
    let _squatter = PipeListener::bind(&name, PipeSecurity::from_sddl(TEST_SDDL)).unwrap();
    let error = PipeListener::bind(&name, PipeSecurity::service()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse, "{error}");
}

#[test]
fn the_service_dacl_is_what_the_kernel_holds() {
    let listener = PipeListener::bind(&unique_name(), PipeSecurity::service()).unwrap();
    let sddl = listener.dacl_sddl().unwrap();
    // Generic rights are stored mapped to the pipe's specific rights, so
    // GA reads back as FA.
    assert_eq!(
        sddl,
        SERVICE_PIPE_SDDL.replace(";GA;", ";FA;"),
        "kernel holds {sddl}"
    );
}

#[test]
fn under_the_service_dacl_only_administrators_can_add_a_server_instance() {
    // The squatting the DACL exists to stop: a second CreateNamedPipe on the
    // service's name, so a user process answers clients in its place. It
    // needs FILE_CREATE_PIPE_INSTANCE, which the IU entry leaves out.
    let name = unique_name();
    let _service = PipeListener::bind(&name, PipeSecurity::service()).unwrap();

    // SAFETY: plain arguments; a returned handle is closed below.
    let handle = unsafe {
        CreateNamedPipeW(
            &HSTRING::from(name.as_str()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE,
            16,
            0,
            0,
            0,
            None,
        )
    };
    let created = handle != INVALID_HANDLE_VALUE;
    let error = std::io::Error::last_os_error();
    if created {
        // SAFETY: the handle just created.
        let _ = unsafe { CloseHandle(handle) };
    }

    if PrivilegeAdapter.is_elevated() {
        assert!(created, "an administrator has full control: {error}");
    } else {
        assert!(!created, "a standard user added a server instance");
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::PermissionDenied,
            "{error}"
        );
    }
}

#[test]
fn generic_write_is_refused_and_the_documented_mask_is_not() {
    // Asking for GENERIC_WRITE includes FILE_CREATE_PIPE_INSTANCE. Only an
    // unelevated, interactive caller tests the IU entry itself.
    if PrivilegeAdapter.is_elevated() {
        return;
    }
    let name = unique_name();
    let _service = PipeListener::bind(&name, PipeSecurity::service()).unwrap();

    let generic = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&name);
    assert_eq!(
        generic.unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );
    // Not asserted to succeed: a non-interactive logon is not in IU. When
    // it fails, it must be for access, not anything else.
    if let Err(error) = std::fs::OpenOptions::new()
        .access_mode(CLIENT_ACCESS)
        .open(&name)
    {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::PermissionDenied,
            "{error}"
        );
    }
}

#[test]
fn the_server_can_write_while_a_read_is_pending() {
    // The reason for overlapped I/O: on a synchronous handle, a read waiting
    // for the next request would hold every event back.
    let name = unique_name();
    let mut listener = PipeListener::bind(&name, PipeSecurity::from_sddl(TEST_SDDL)).unwrap();
    let client_name = name.clone();
    let client = std::thread::spawn(move || open_raw(&client_name));
    let connection = Arc::new(listener.accept().unwrap());
    let mut client = client.join().unwrap();

    let reader = {
        let connection = Arc::clone(&connection);
        std::thread::spawn(move || read_frame(&*connection))
    };
    std::thread::sleep(Duration::from_millis(100)); // let the read go pending

    let event = Frame::event(Event::GameDetected {
        process_name: "game.exe".to_owned(),
        pid: 7,
    });
    let writer = Arc::clone(&connection);
    let sent = event.clone();
    within("a write beside a pending read", move || {
        write_frame(&*writer, &sent).unwrap();
    });
    let received = within("the client's read", move || {
        let frame = read_frame(&mut client).unwrap();
        write_frame(&mut client, &Frame::request(1, Request::GetStatus)).unwrap();
        frame
    });
    assert_eq!(received, event);
    assert_eq!(
        reader.join().unwrap().unwrap().message,
        Message::Request(Request::GetStatus)
    );
}

#[test]
fn cancel_ends_a_pending_read() {
    let name = unique_name();
    let mut listener = PipeListener::bind(&name, PipeSecurity::from_sddl(TEST_SDDL)).unwrap();
    let client_name = name.clone();
    let client = std::thread::spawn(move || open_raw(&client_name));
    let connection = Arc::new(listener.accept().unwrap());
    let _client = client.join().unwrap();

    let reader = {
        let connection = Arc::clone(&connection);
        std::thread::spawn(move || read_frame(&*connection))
    };
    std::thread::sleep(Duration::from_millis(100));
    connection.cancel();
    let result = within("the cancelled read", move || reader.join().unwrap());
    assert!(matches!(result, Err(ReadError::Io(_))), "{result:?}");
}

#[test]
fn stop_wakes_a_listener_waiting_for_a_client() {
    let mut listener =
        PipeListener::bind(&unique_name(), PipeSecurity::from_sddl(TEST_SDDL)).unwrap();
    let stop = listener.stopper();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        stop.stop();
    });
    let error = within("accept after stop", move || listener.accept().unwrap_err());
    assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
}

#[test]
fn connecting_to_a_missing_pipe_fails_at_once() {
    let started = std::time::Instant::now();
    let result = zerphyx_ipc::client::connect(&unique_name(), TIMEOUT);
    assert!(matches!(result, Err(zerphyx_ipc::ClientError::Connect(_))));
    assert!(started.elapsed() < Duration::from_secs(2));
}
