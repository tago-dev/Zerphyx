//! Game start and stop notifications.
//!
//! Replaces v1's WMI watcher (`infrastructure/adapters/windows/process_watcher.py`),
//! which polled `__InstanceOperationEvent WITHIN 1`. The platform layer has
//! an ETW implementation, a Toolhelp polling one, and one that falls back
//! from the first to the second -- all behind this trait, so the service
//! that reacts to games never knows which is running.
//!
//! Events arrive on a background thread, through a channel. The core only
//! defines the shapes; it starts no thread itself.

use std::sync::mpsc::Sender;

use crate::{ActionResult, DetectedProcess};

/// What a watcher reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessEvent {
    /// A watched executable started after the watcher did. A game already
    /// running when the watcher starts is not reported here (v1 parity:
    /// activation looks for running games itself), but its stop is.
    Started(DetectedProcess),

    /// A watched executable that was running -- reported as started, or
    /// already running when the watcher began -- exited.
    Stopped(DetectedProcess),

    /// The backend stopped delivering events and will not resume on its
    /// own: game detection is down until someone restarts or replaces it.
    Lost {
        backend: &'static str,
        reason: String,
    },

    /// A fallback watcher replaced a backend that was lost or could not
    /// start. Detection continues; the reason is worth a log line.
    BackendChanged {
        from: &'static str,
        to: &'static str,
        reason: String,
    },
}

/// A source of [`ProcessEvent`]s.
pub trait ProcessWatcher {
    /// Short name for logs, for example `"etw"`.
    fn backend(&self) -> &'static str;

    /// Starts delivering events for `known_executables` (matched
    /// case-insensitively against the file name) to `events`. Returns a
    /// failure, and delivers nothing, if the backend cannot start.
    ///
    /// Starting a watcher that is already running restarts it.
    fn start(&mut self, known_executables: &[String], events: Sender<ProcessEvent>)
    -> ActionResult;

    /// Stops delivering events and waits for the background thread to end.
    /// Safe to call when not running.
    fn stop(&mut self);

    fn is_running(&self) -> bool;
}
