//! Platform tier: game detection against real processes.
//!
//! Each test watches its own uniquely named copy of `PING.EXE`, so nothing
//! else running on the machine can be mistaken for the "game", and tests
//! running in parallel never see each other's processes.
//!
//! ETW needs administrator rights. Unelevated (a developer shell), the ETW
//! tests check that ETW is refused and that `AutoWatcher` falls back to
//! polling. Elevated (the GitHub runner), they exercise ETW for real. CI
//! sets `ZERPHYX_EXPECT_ELEVATED=1`, which turns "not elevated" into a
//! failure, so the ETW path can never pass there by being skipped.

#![cfg(windows)]
// Helpers outside `#[test]` functions abort the test on a broken setup.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use zerphyx_core::{DetectedProcess, Privilege, ProcessEvent, ProcessWatcher};
use zerphyx_platform::process_watcher::stop_etw_session;
use zerphyx_platform::{AutoWatcher, EtwWatcher, PollingWatcher, PrivilegeAdapter};

const WAIT: Duration = Duration::from_secs(10);
const FAST: Duration = Duration::from_millis(100);

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn unique(prefix: &str) -> String {
    format!(
        "{prefix}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// A uniquely named executable that can be run as a fake game.
struct FakeGame {
    path: PathBuf,
    name: String,
}

impl FakeGame {
    fn new() -> Self {
        let name = format!("{}.exe", unique("zw"));
        let dir = std::env::temp_dir().join(unique("zerphyx-watch"));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(&name);
        std::fs::copy(r"C:\Windows\System32\PING.EXE", &path).unwrap();
        Self { path, name }
    }

    fn known(&self) -> Vec<String> {
        // Upper case on purpose: matching is case-insensitive, as in v1.
        vec![self.name.to_uppercase()]
    }

    fn launch(&self) -> Running {
        let child = Command::new(&self.path)
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Running(child)
    }
}

impl Drop for FakeGame {
    fn drop(&mut self) {
        if let Some(dir) = self.path.parent() {
            // The executable may still be releasing; a leftover temp file is
            // harmless.
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

struct Running(Child);

impl Running {
    fn pid(&self) -> u32 {
        self.0.id()
    }

    fn kill(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Waits for the first event matching `wanted`, skipping others.
fn wait_for(
    events: &Receiver<ProcessEvent>,
    what: &str,
    wanted: impl Fn(&ProcessEvent) -> bool,
) -> ProcessEvent {
    let deadline = Instant::now() + WAIT;
    let mut seen = Vec::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match events.recv_timeout(left) {
            Ok(event) if wanted(&event) => return event,
            Ok(other) => seen.push(other),
            Err(_) => break,
        }
    }
    panic!("no {what} within {WAIT:?}; saw {seen:?}");
}

fn started(pid: u32) -> impl Fn(&ProcessEvent) -> bool {
    move |event| matches!(event, ProcessEvent::Started(DetectedProcess { pid: p, .. }) if *p == pid)
}

fn stopped(pid: u32) -> impl Fn(&ProcessEvent) -> bool {
    move |event| matches!(event, ProcessEvent::Stopped(DetectedProcess { pid: p, .. }) if *p == pid)
}

/// Starts and stops one fake game under `watcher`, checking both events.
fn detects_start_and_stop(watcher: &mut dyn ProcessWatcher) {
    let game = FakeGame::new();
    let (tx, events) = mpsc::channel();
    let result = watcher.start(&game.known(), tx);
    assert!(result.success(), "{result}");
    assert!(watcher.is_running());

    let mut running = game.launch();
    let pid = running.pid();
    let event = wait_for(&events, "start", started(pid));
    assert_eq!(
        event,
        ProcessEvent::Started(DetectedProcess {
            pid,
            executable: game.name.clone()
        }),
        "the executable is reported by its real file name"
    );

    running.kill();
    wait_for(&events, "stop", stopped(pid));

    watcher.stop();
    assert!(!watcher.is_running());
}

fn elevated() -> bool {
    let elevated = PrivilegeAdapter.is_elevated();
    if std::env::var_os("ZERPHYX_EXPECT_ELEVATED").is_some() {
        assert!(
            elevated,
            "ZERPHYX_EXPECT_ELEVATED is set but the tests are not elevated"
        );
    }
    elevated
}

// ---------------------------------------------------------------------------
// Polling -- runs everywhere
// ---------------------------------------------------------------------------

#[test]
fn polling_detects_a_game_starting_and_stopping() {
    detects_start_and_stop(&mut PollingWatcher::with_interval(FAST));
}

#[test]
fn a_game_already_running_is_not_reported_started_but_its_exit_is() {
    let game = FakeGame::new();
    let mut running = game.launch();
    let pid = running.pid();

    let mut watcher = PollingWatcher::with_interval(FAST);
    let (tx, events) = mpsc::channel();
    assert!(watcher.start(&game.known(), tx).success());

    // A few ticks with the game running: no Started for it (v1 parity --
    // activation looks for running games itself).
    std::thread::sleep(FAST * 5);
    let early: Vec<_> = events.try_iter().collect();
    assert!(early.iter().all(|event| !started(pid)(event)), "{early:?}");

    running.kill();
    wait_for(&events, "stop of a pre-existing game", stopped(pid));
}

#[test]
fn other_processes_are_ignored() {
    let watched = FakeGame::new();
    let unwatched = FakeGame::new();
    let mut watcher = PollingWatcher::with_interval(FAST);
    let (tx, events) = mpsc::channel();
    assert!(watcher.start(&watched.known(), tx).success());

    let mut other = unwatched.launch();
    std::thread::sleep(FAST * 5);
    other.kill();
    std::thread::sleep(FAST * 5);
    let seen: Vec<_> = events.try_iter().collect();
    assert!(
        seen.is_empty(),
        "reported a process nobody watches: {seen:?}"
    );
}

#[test]
fn a_dropped_receiver_ends_the_polling_thread() {
    let game = FakeGame::new();
    let mut watcher = PollingWatcher::with_interval(FAST);
    let (tx, events) = mpsc::channel();
    assert!(watcher.start(&game.known(), tx).success());
    drop(events);

    // The thread notices on the next event it tries to deliver.
    let _running = game.launch();
    let deadline = Instant::now() + WAIT;
    while watcher.is_running() && Instant::now() < deadline {
        std::thread::sleep(FAST);
    }
    assert!(
        !watcher.is_running(),
        "the thread kept running with nobody listening"
    );
}

// ---------------------------------------------------------------------------
// ETW -- needs administrator rights
// ---------------------------------------------------------------------------

#[test]
fn etw_is_refused_without_administrator_rights() {
    if elevated() {
        return; // covered by the elevated tests below
    }
    let mut watcher = EtwWatcher::with_session_name(unique("Zerphyx-Test"));
    let (tx, _events) = mpsc::channel();
    let result = watcher.start(&["x.exe".to_owned()], tx);
    assert!(!result.success());
    // ERROR_ACCESS_DENIED -- not some other, unexplained failure.
    assert!(result.message().contains("(0x00000005)"), "{result}");
    assert!(!watcher.is_running());
}

#[test]
fn etw_detects_a_game_starting_and_stopping() {
    if !elevated() {
        return; // see etw_is_refused_without_administrator_rights
    }
    detects_start_and_stop(&mut EtwWatcher::with_session_name(unique("Zerphyx-Test")));
}

#[test]
fn etw_replaces_a_session_left_behind_under_the_same_name() {
    if !elevated() {
        return;
    }
    let name = unique("Zerphyx-Test");
    // The first watcher's session plays the part of one left behind by a
    // crashed service.
    let mut first = EtwWatcher::with_session_name(&name);
    let (first_tx, first_events) = mpsc::channel();
    assert!(first.start(&["x.exe".to_owned()], first_tx).success());

    let mut second = EtwWatcher::with_session_name(&name);
    detects_start_and_stop(&mut second);

    // The first one lost its session, and said so.
    wait_for(&first_events, "Lost from the replaced session", |event| {
        matches!(event, ProcessEvent::Lost { backend: "etw", .. })
    });
}

// ---------------------------------------------------------------------------
// AutoWatcher -- the fallback
// ---------------------------------------------------------------------------

fn auto(session: &str) -> AutoWatcher {
    AutoWatcher::new(
        EtwWatcher::with_session_name(session),
        PollingWatcher::with_interval(FAST),
    )
}

#[test]
fn auto_uses_etw_when_it_can_and_polling_when_it_cannot() {
    let elevated = elevated();
    let game = FakeGame::new();
    let mut watcher = auto(&unique("Zerphyx-Test"));
    let (tx, events) = mpsc::channel();
    let result = watcher.start(&game.known(), tx);
    assert!(result.success(), "{result}");

    if elevated {
        assert_eq!(watcher.active_backend(), Some("etw"));
    } else {
        assert_eq!(watcher.active_backend(), Some("toolhelp-polling"));
        wait_for(&events, "BackendChanged", |event| {
            matches!(
                event,
                ProcessEvent::BackendChanged {
                    from: "etw",
                    to: "toolhelp-polling",
                    ..
                }
            )
        });
    }

    let mut running = game.launch();
    let pid = running.pid();
    wait_for(&events, "start", started(pid));
    running.kill();
    wait_for(&events, "stop", stopped(pid));
    watcher.stop();
    assert!(!watcher.is_running());
}

#[test]
fn auto_keeps_detecting_after_etw_is_lost() {
    if !elevated() {
        return; // ETW never starts unelevated, so it cannot be lost
    }
    let session = unique("Zerphyx-Test");
    let game = FakeGame::new();
    let mut watcher = auto(&session);
    let (tx, events) = mpsc::channel();
    assert!(watcher.start(&game.known(), tx).success());
    assert_eq!(watcher.active_backend(), Some("etw"));

    // Another consumer stops the session: MIGRATION.md's provider
    // contention risk.
    stop_etw_session(&session).unwrap();
    wait_for(&events, "fallback after losing ETW", |event| {
        matches!(event, ProcessEvent::BackendChanged { from: "etw", .. })
    });
    assert_eq!(watcher.active_backend(), Some("toolhelp-polling"));

    let mut running = game.launch();
    let pid = running.pid();
    wait_for(&events, "start after the fallback", started(pid));
    running.kill();
    wait_for(&events, "stop after the fallback", stopped(pid));
}
