//! The real `zerphyx-cli` against a process squatting on its pipe: it
//! refuses before sending anything. Needs no elevation.

#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use zerphyx_ipc::{ReadError, read_frame};
use zerphyx_platform::{PipeListener, PipeSecurity};

const CLI: &str = env!("CARGO_BIN_EXE_zerphyx-cli");

/// Full control for whoever created the pipe, so an unelevated test can
/// hold it.
const SQUATTER_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)";

fn squat_and_run(tag: &str, args: &[&str]) {
    let pipe = format!(r"\\.\pipe\zerphyx-cli-squat-{tag}-{}", std::process::id());
    let mut listener = PipeListener::bind(&pipe, PipeSecurity::from_sddl(SQUATTER_SDDL)).unwrap();

    // What the squatter receives from the client, read on its own thread.
    let (sent, received) = mpsc::channel();
    std::thread::spawn(move || {
        let connection = listener.accept().unwrap();
        let _ = sent.send(read_frame(&mut &connection));
    });

    let output = Command::new(CLI)
        .args(["--pipe", &pipe])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("is not served by the Zerphyx service"),
        "{stderr}"
    );
    assert!(output.stdout.is_empty());

    match received.recv_timeout(Duration::from_secs(10)).unwrap() {
        Err(ReadError::Closed) => {}
        other => panic!("the squatter received {other:?}, not a closed pipe"),
    }
}

#[test]
fn a_squatter_is_refused_and_sent_nothing() {
    squat_and_run("service", &["status"]);
}

#[test]
fn a_squatter_does_not_pass_as_a_console_service() {
    squat_and_run("console", &["--console-service", "activate", "standard"]);
}
