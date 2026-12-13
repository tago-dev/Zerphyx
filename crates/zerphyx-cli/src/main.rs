//! `zerphyx-cli`: open the pipe, check that the service is the one serving
//! it, then hand it one command.
//!
//! The check comes before `Hello`: a process squatting on the pipe while the
//! service is stopped learns nothing but that a client opened it, and the
//! user is told the service is not running instead of being shown whatever
//! the squatter answers.

#![allow(clippy::print_stdout, clippy::print_stderr)] // a console program

use std::process::ExitCode;

use zerphyx_cli::{Command, USAGE, parse};

fn main() -> ExitCode {
    let options = match parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("zerphyx-cli: {error}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if options.command == Command::Help {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match run(&options) {
        Ok(outcome) => ExitCode::from(outcome.exit_code()),
        Err(reason) => {
            eprintln!("zerphyx-cli: {reason}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn run(_options: &zerphyx_cli::Options) -> Result<zerphyx_cli::Outcome, String> {
    Err("the service runs on Windows only".to_owned())
}

#[cfg(windows)]
fn run(options: &zerphyx_cli::Options) -> Result<zerphyx_cli::Outcome, String> {
    use std::io::Write;

    use zerphyx_ipc::{Client, client};

    let pipe = client::open(&options.pipe, options.timeout).map_err(|error| match error {
        zerphyx_ipc::ClientError::Connect(io) if io.kind() == std::io::ErrorKind::NotFound => {
            format!("the service is not running (no pipe {})", options.pipe)
        }
        other => other.to_string(),
    })?;
    zerphyx_peer::verify_server(&pipe, &options.server).map_err(|refusal| {
        format!(
            "{} is not served by the Zerphyx service: {refusal}",
            options.pipe
        )
    })?;

    let mut client = Client::handshake(pipe).map_err(|error| match error {
        zerphyx_ipc::ClientError::Rejected {
            reason: zerphyx_ipc::RejectReason::VersionMismatch,
            detail,
        } => format!(
            "this zerphyx-cli speaks protocol {} and the service does not ({detail}); \
             install matching versions",
            zerphyx_ipc::PROTOCOL_VERSION
        ),
        other => other.to_string(),
    })?;

    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let result = zerphyx_cli::execute(&mut client, &options.command, &mut out);
    let _ = out.flush();
    if options.verbose {
        for event in client.take_events() {
            eprintln!("{}", zerphyx_cli::event_line(&event));
        }
    }
    result.map_err(|failure| failure.to_string())
}
