//! `zerphyxd`: under the Service Control Manager by default, or in the
//! foreground with `--console` for development and tests. The work done is
//! the same ([`daemon::run`]); only how it is told to stop differs.
//!
//! Start-up order matters: the data directory is secured and recovery runs
//! BEFORE the pipe exists, so no client can ask for anything while the
//! machine may still hold a crashed or left-over transaction. And however
//! the service stops, the active session is ended first: an optimization
//! never outlives the service.

#![allow(clippy::print_stderr)] // a console program reports on stderr

#[cfg(windows)]
mod daemon;
#[cfg(windows)]
mod service;

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("zerphyxd runs on Windows only");
    std::process::ExitCode::FAILURE
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let result = daemon::Options::parse(std::env::args().skip(1).collect()).and_then(|options| {
        if options.console {
            daemon::run_console(&options)
        } else {
            service::dispatch(options)
        }
    });
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("zerphyxd: {reason}");
            std::process::ExitCode::FAILURE
        }
    }
}
