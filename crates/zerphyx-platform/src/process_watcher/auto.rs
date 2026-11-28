//! ETW with a polling fallback -- what the service runs.
//!
//! MIGRATION.md lists ETW provider contention as a risk: another consumer can
//! stop or hold the session, and game detection would silently end. This
//! watcher turns that into a log line instead: if ETW cannot start (no
//! administrator rights, session limit) or is lost while running, it
//! switches to Toolhelp polling and reports `BackendChanged`. Only if
//! polling is lost as well does the caller see `Lost`.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use zerphyx_core::{ActionResult, ProcessEvent, ProcessWatcher};

use super::{EtwWatcher, PollingWatcher};

#[derive(Debug)]
struct Inner {
    etw: EtwWatcher,
    polling: PollingWatcher,
    known: Vec<String>,
    /// The sender the active backend writes to. Dropped on stop, which
    /// ends the forwarding thread once the backends are stopped too.
    internal: Option<Sender<ProcessEvent>>,
    active: Option<&'static str>,
}

impl Inner {
    /// Starts polling after ETW failed or was lost.
    fn fall_back(&mut self, reason: String, outgoing: &Sender<ProcessEvent>) -> bool {
        self.etw.stop();
        let Some(internal) = self.internal.clone() else {
            return false;
        };
        let started = self.polling.start(&self.known, internal);
        if started.success() {
            self.active = Some(self.polling.backend());
            let _ = outgoing.send(ProcessEvent::BackendChanged {
                from: self.etw.backend(),
                to: self.polling.backend(),
                reason,
            });
            true
        } else {
            self.active = None;
            let _ = outgoing.send(ProcessEvent::Lost {
                backend: self.polling.backend(),
                reason: format!(
                    "{reason}; polling fallback failed too: {}",
                    started.message()
                ),
            });
            false
        }
    }
}

fn lock(inner: &Mutex<Inner>) -> std::sync::MutexGuard<'_, Inner> {
    // A panic while holding the lock leaves watchers that are still safe to
    // stop; recover the guard rather than propagate the poison.
    inner.lock().unwrap_or_else(PoisonError::into_inner)
}

/// ETW first, Toolhelp polling when ETW is unavailable or lost.
#[derive(Debug)]
pub struct AutoWatcher {
    inner: Arc<Mutex<Inner>>,
    forwarder: Option<JoinHandle<()>>,
}

impl Default for AutoWatcher {
    fn default() -> Self {
        Self::new(EtwWatcher::default(), PollingWatcher::default())
    }
}

impl AutoWatcher {
    #[must_use]
    pub fn new(etw: EtwWatcher, polling: PollingWatcher) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                etw,
                polling,
                known: Vec::new(),
                internal: None,
                active: None,
            })),
            forwarder: None,
        }
    }

    /// The backend delivering events right now, if any.
    #[must_use]
    pub fn active_backend(&self) -> Option<&'static str> {
        lock(&self.inner).active
    }
}

fn forward(
    inner: &Arc<Mutex<Inner>>,
    incoming: &Receiver<ProcessEvent>,
    outgoing: &Sender<ProcessEvent>,
) {
    for event in incoming {
        let event = match event {
            ProcessEvent::Lost {
                backend: "etw",
                reason,
            } => {
                let mut state = lock(inner);
                if state.internal.is_none() {
                    return; // stopping: the loss is our own doing
                }
                if !state.fall_back(format!("ETW lost: {reason}"), outgoing) {
                    return;
                }
                continue;
            }
            other => other,
        };
        if outgoing.send(event).is_err() {
            return; // nobody is listening
        }
    }
}

impl ProcessWatcher for AutoWatcher {
    fn backend(&self) -> &'static str {
        "auto"
    }

    fn start(
        &mut self,
        known_executables: &[String],
        events: Sender<ProcessEvent>,
    ) -> ActionResult {
        self.stop();

        let (internal, incoming) = mpsc::channel();
        let result = {
            let mut state = lock(&self.inner);
            state.known = known_executables.to_vec();
            state.internal = Some(internal.clone());

            let etw = state.etw.start(known_executables, internal);
            if etw.success() {
                state.active = Some(state.etw.backend());
                etw
            } else if state.fall_back(format!("ETW unavailable: {}", etw.message()), &events) {
                ActionResult::ok(
                    "watcher_start",
                    format!("ETW unavailable ({}); polling instead", etw.message()),
                )
                .with_new(state.polling.backend())
            } else {
                state.internal = None;
                return ActionResult::fail(
                    "watcher_start",
                    format!("neither ETW nor polling could start: {}", etw.message()),
                );
            }
        };

        let inner = Arc::clone(&self.inner);
        match std::thread::Builder::new()
            .name("zerphyx-watcher-forwarder".to_owned())
            .spawn(move || forward(&inner, &incoming, &events))
        {
            Ok(forwarder) => {
                self.forwarder = Some(forwarder);
                result
            }
            Err(error) => {
                self.stop();
                ActionResult::fail("watcher_start", format!("cannot spawn thread: {error}"))
            }
        }
    }

    fn stop(&mut self) {
        {
            let mut state = lock(&self.inner);
            // Dropping the internal sender first marks this as a deliberate
            // stop, so an ETW `Lost` produced by stopping is not "recovered".
            state.internal = None;
            state.etw.stop();
            state.polling.stop();
            state.active = None;
        }
        // Every sender into the forwarder is gone now, so it ends.
        if let Some(forwarder) = self.forwarder.take() {
            let _ = forwarder.join();
        }
    }

    fn is_running(&self) -> bool {
        lock(&self.inner).active.is_some()
            && self
                .forwarder
                .as_ref()
                .is_some_and(|forwarder| !forwarder.is_finished())
    }
}

impl Drop for AutoWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}
