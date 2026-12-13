//! The check against a real pipe held by this test process: what a
//! squatter looks like from the client's side. Needs no elevation.

#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::Duration;

use zerphyx_peer::{Expected, Refusal, server_pid, verify_server};
use zerphyx_platform::{PipeListener, PipeSecurity};

/// Full control for whoever created the pipe, so an unelevated test can
/// hold it (as in zerphyx-platform's pipe tests).
const SQUATTER_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)";

fn squat(tag: &str) -> (PipeListener, String) {
    let name = format!(r"\\.\pipe\zerphyx-peer-{tag}-{}", std::process::id());
    let listener = PipeListener::bind(&name, PipeSecurity::from_sddl(SQUATTER_SDDL)).unwrap();
    (listener, name)
}

#[test]
fn the_kernel_names_this_process_as_the_server() {
    let (_listener, name) = squat("pid");
    let pipe = zerphyx_ipc::client::open(&name, Duration::from_secs(5)).unwrap();
    assert_eq!(server_pid(&pipe).unwrap(), std::process::id());
}

#[test]
fn a_squatter_is_not_the_service() {
    let (_listener, name) = squat("service");
    let pipe = zerphyx_ipc::client::open(&name, Duration::from_secs(5)).unwrap();
    match verify_server(&pipe, &Expected::service()) {
        // Not installed (a development machine, the CI runner), or
        // installed and running as some other process: refused either way.
        Err(
            Refusal::NotInstalled { .. }
            | Refusal::NotRunning { .. }
            | Refusal::OtherProcess { .. },
        ) => {}
        other => panic!("a squatter was judged {other:?}"),
    }
}

#[test]
fn a_squatter_is_not_a_console_service_either() {
    // This test binary is not zerphyxd.exe, elevated or not.
    let (_listener, name) = squat("console");
    let pipe = zerphyx_ipc::client::open(&name, Duration::from_secs(5)).unwrap();
    assert!(
        matches!(
            verify_server(&pipe, &Expected::Console),
            Err(Refusal::WrongExecutable { .. })
        ),
        "a squatter passed the console check"
    );
}

/// The test executable is not signed, so as a pipe client the service
/// would refuse it.
#[test]
fn this_unsigned_process_is_not_a_trusted_client() {
    use zerphyx_peer::signature::{KeyPin, SignatureRefusal};
    assert_eq!(
        zerphyx_peer::verify_client(std::process::id(), &[KeyPin([0; 32])]),
        Err(SignatureRefusal::Unsigned)
    );
}
