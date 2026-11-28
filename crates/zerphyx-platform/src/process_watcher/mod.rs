//! Game start/stop detection: implementations of the core's
//! [`ProcessWatcher`](zerphyx_core::ProcessWatcher).
//!
//! * [`EtwWatcher`] -- a real-time ETW session on
//!   `Microsoft-Windows-Kernel-Process` (events 1 and 2). Sub-millisecond,
//!   near-zero cost, but needs administrator rights (the service has them)
//!   and can be lost if the session is stopped from outside.
//! * [`PollingWatcher`] -- Toolhelp snapshots on an interval (1 s by
//!   default, v1's WMI latency). Works anywhere, costs a snapshot per tick.
//! * [`AutoWatcher`] -- ETW, falling back to polling when ETW cannot start
//!   or is lost mid-run. This is what the service should use.
//!
//! All three share the same semantics: a game already running when the
//! watcher starts is tracked, so its exit is reported, but it is not
//! reported as started.

mod auto;
mod etw;
mod polling;

pub use auto::AutoWatcher;
pub use etw::{DEFAULT_SESSION_NAME, EtwWatcher, stop_etw_session};
pub use polling::PollingWatcher;

use std::collections::HashMap;

use crate::process_adapter::{is_known, running_processes};

/// PID → executable for every watched executable running right now.
fn running_games(known_executables: &[String]) -> Result<HashMap<u32, String>, String> {
    Ok(running_processes()?
        .into_iter()
        .filter(|process| is_known(&process.executable, known_executables))
        .map(|process| (process.pid, process.executable))
        .collect())
}
