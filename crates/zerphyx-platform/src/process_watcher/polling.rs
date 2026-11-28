//! Toolhelp polling: the fallback that works without privileges.

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use zerphyx_core::{ActionResult, DetectedProcess, ProcessEvent, ProcessWatcher};

use super::running_games;

const BACKEND: &str = "toolhelp-polling";

/// A snapshot can fail transiently (low resources). This many failures in
/// a row means detection is down, which is reported as `Lost`.
const MAX_CONSECUTIVE_FAILURES: u32 = 5;

#[derive(Debug)]
struct Worker {
    stop: Sender<()>,
    thread: JoinHandle<()>,
}

/// Compares Toolhelp snapshots every `interval`.
///
/// A game that exits and is restarted with the same PID inside one interval
/// is not seen; Windows rarely reuses a PID that fast, and the ETW watcher
/// does not have this blind spot.
#[derive(Debug)]
pub struct PollingWatcher {
    interval: Duration,
    worker: Option<Worker>,
}

impl Default for PollingWatcher {
    /// One second: the latency of v1's `WITHIN 1` WMI query.
    fn default() -> Self {
        Self::with_interval(Duration::from_secs(1))
    }
}

impl PollingWatcher {
    #[must_use]
    pub fn with_interval(interval: Duration) -> Self {
        Self {
            interval,
            worker: None,
        }
    }
}

/// Reports the difference between two snapshots. `false` when the receiver
/// is gone and the watcher should end.
fn report(
    before: &HashMap<u32, String>,
    now: &HashMap<u32, String>,
    events: &Sender<ProcessEvent>,
) -> bool {
    let changed =
        |pid: &u32, exe: &String, other: &HashMap<u32, String>| other.get(pid) != Some(exe);
    let stopped = before
        .iter()
        .filter(|(pid, exe)| changed(pid, exe, now))
        .map(|(&pid, exe)| {
            ProcessEvent::Stopped(DetectedProcess {
                pid,
                executable: exe.clone(),
            })
        });
    let started = now
        .iter()
        .filter(|(pid, exe)| changed(pid, exe, before))
        .map(|(&pid, exe)| {
            ProcessEvent::Started(DetectedProcess {
                pid,
                executable: exe.clone(),
            })
        });
    // Stops first: if a PID was reused by another watched game, its old
    // owner is reported gone before the new one is reported started.
    stopped
        .chain(started)
        .all(|event| events.send(event).is_ok())
}

impl ProcessWatcher for PollingWatcher {
    fn backend(&self) -> &'static str {
        BACKEND
    }

    fn start(
        &mut self,
        known_executables: &[String],
        events: Sender<ProcessEvent>,
    ) -> ActionResult {
        self.stop();

        let known = known_executables.to_vec();
        let mut tracked = match running_games(&known) {
            Ok(tracked) => tracked,
            Err(reason) => return ActionResult::fail("watcher_start", reason),
        };
        let already_running = tracked.len();

        let (stop, stop_requested) = mpsc::channel::<()>();
        let interval = self.interval;
        let thread = std::thread::Builder::new()
            .name("zerphyx-polling-watcher".to_owned())
            .spawn(move || {
                let mut failures = 0;
                loop {
                    match stop_requested.recv_timeout(interval) {
                        Err(RecvTimeoutError::Timeout) => {}
                        // Asked to stop, or the watcher itself was dropped.
                        Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
                    }
                    match running_games(&known) {
                        Ok(now) => {
                            failures = 0;
                            if !report(&tracked, &now, &events) {
                                return; // nobody is listening any more
                            }
                            tracked = now;
                        }
                        Err(reason) => {
                            failures += 1;
                            if failures >= MAX_CONSECUTIVE_FAILURES {
                                let _ = events.send(ProcessEvent::Lost {
                                    backend: BACKEND,
                                    reason: format!(
                                        "{failures} snapshots in a row failed: {reason}"
                                    ),
                                });
                                return;
                            }
                        }
                    }
                }
            });
        match thread {
            Ok(thread) => {
                self.worker = Some(Worker { stop, thread });
                ActionResult::ok(
                    "watcher_start",
                    format!(
                        "polling every {} ms; {already_running} watched game(s) already running",
                        interval.as_millis()
                    ),
                )
                .with_new(BACKEND)
            }
            Err(error) => {
                ActionResult::fail("watcher_start", format!("cannot spawn thread: {error}"))
            }
        }
    }

    fn stop(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.stop.send(());
            let _ = worker.thread.join();
        }
    }

    fn is_running(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|worker| !worker.thread.is_finished())
    }
}

impl Drop for PollingWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn games(entries: &[(u32, &str)]) -> HashMap<u32, String> {
        entries
            .iter()
            .map(|&(pid, exe)| (pid, exe.to_owned()))
            .collect()
    }

    fn diff(before: &[(u32, &str)], now: &[(u32, &str)]) -> Vec<ProcessEvent> {
        let (tx, rx) = mpsc::channel();
        assert!(report(&games(before), &games(now), &tx));
        drop(tx);
        rx.iter().collect()
    }

    fn started(pid: u32, exe: &str) -> ProcessEvent {
        ProcessEvent::Started(DetectedProcess {
            pid,
            executable: exe.to_owned(),
        })
    }

    fn stopped(pid: u32, exe: &str) -> ProcessEvent {
        ProcessEvent::Stopped(DetectedProcess {
            pid,
            executable: exe.to_owned(),
        })
    }

    #[test]
    fn nothing_changed_reports_nothing() {
        assert!(diff(&[(1, "cs2.exe")], &[(1, "cs2.exe")]).is_empty());
    }

    #[test]
    fn starts_and_stops_are_reported() {
        assert_eq!(diff(&[], &[(7, "cs2.exe")]), vec![started(7, "cs2.exe")]);
        assert_eq!(diff(&[(7, "cs2.exe")], &[]), vec![stopped(7, "cs2.exe")]);
    }

    #[test]
    fn a_reused_pid_is_a_stop_then_a_start() {
        assert_eq!(
            diff(&[(7, "cs2.exe")], &[(7, "r5apex.exe")]),
            vec![stopped(7, "cs2.exe"), started(7, "r5apex.exe")]
        );
    }

    #[test]
    fn a_dropped_receiver_ends_the_watcher() {
        let (tx, rx) = mpsc::channel();
        drop(rx);
        assert!(!report(&games(&[]), &games(&[(1, "cs2.exe")]), &tx));
    }
}
