//! In-memory implementations of every `zerphyx-core` port.
//!
//! These are not mocks. They are working implementations backed by a
//! `BTreeMap`, with explicit failure injection. A mock asserts on calls; a
//! fake lets the test assert on *state* -- which is what matters for a
//! transactional system, and why the unit tier needs no mocking framework.
//!
//! The fakes are cheap handles over shared state (`Rc<RefCell<..>>`): a test
//! keeps one handle to set failure knobs and inspect results, and gives a
//! clone to the [`Transaction`](zerphyx_core::Transaction), which owns its
//! adapters and journal.
//!
//! The failure knobs (`fail_at_write`, `fail_apply_for`, `fail_revert_for`,
//! ...) let crash and rollback semantics be tested exhaustively in
//! milliseconds, without a VM.

use std::cell::{Cell, Ref, RefCell, RefMut};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use zerphyx_core::{
    ActionResult, Clock, DetectedProcess, Journal, LogLevel, LogSink, Mutation, MutationAdapter,
    MutationKind, MutationStatus, MutationValue, OptimizationSession, Privilege, ProcessQuery,
    SessionStatus, TargetGuard,
};

// ---------------------------------------------------------------------------
// FakeSystem -- the "operating system" the adapters read and write.
// ---------------------------------------------------------------------------

/// Shared map of target → value standing in for the live machine.
#[derive(Debug, Clone, Default)]
pub struct FakeSystem {
    state: Rc<RefCell<BTreeMap<String, MutationValue>>>,
}

impl FakeSystem {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn seed(&self, target: &str, value: impl Into<MutationValue>) {
        self.state
            .borrow_mut()
            .insert(target.to_owned(), value.into());
    }

    #[must_use]
    pub fn has(&self, target: &str) -> bool {
        self.state.borrow().contains_key(target)
    }

    /// The value, or `Absent` when the target does not exist.
    #[must_use]
    pub fn get(&self, target: &str) -> MutationValue {
        self.state.borrow().get(target).cloned().unwrap_or_default()
    }

    /// For the assertion that matters most: after a rollback, is the system
    /// bit-identical to what it was before?
    #[must_use]
    pub fn snapshot(&self) -> BTreeMap<String, MutationValue> {
        self.state.borrow().clone()
    }

    fn set(&self, target: &str, value: MutationValue) {
        self.state.borrow_mut().insert(target.to_owned(), value);
    }

    fn remove(&self, target: &str) {
        self.state.borrow_mut().remove(target);
    }
}

// ---------------------------------------------------------------------------
// FakeAdapter -- a working adapter for one MutationKind.
// ---------------------------------------------------------------------------

/// Failure knobs and call log of a [`FakeAdapter`].
#[derive(Debug, Default)]
pub struct AdapterState {
    pub fail_capture_for: BTreeSet<String>,
    pub fail_apply_for: BTreeSet<String>,
    pub fail_verify_for: BTreeSet<String>,
    pub fail_revert_for: BTreeSet<String>,

    /// Simulates an adapter that reports success but does not actually write
    /// -- the bug class `verify()` exists to catch.
    pub silently_ignore_apply_for: BTreeSet<String>,

    pub captured: Vec<String>,
    pub applied: Vec<String>,
    pub reverted: Vec<String>,
}

/// Adapter for one kind, reading and writing a [`FakeSystem`].
#[derive(Debug, Clone)]
pub struct FakeAdapter {
    kind: MutationKind,
    system: FakeSystem,
    state: Rc<RefCell<AdapterState>>,
}

impl FakeAdapter {
    #[must_use]
    pub fn new(kind: MutationKind, system: &FakeSystem) -> Self {
        Self {
            kind,
            system: system.clone(),
            state: Rc::default(),
        }
    }

    /// A boxed clone sharing this handle's state, ready to register.
    #[must_use]
    pub fn boxed(&self) -> Box<dyn MutationAdapter> {
        Box::new(self.clone())
    }

    /// Mutable access to the failure knobs.
    pub fn knobs(&self) -> RefMut<'_, AdapterState> {
        self.state.borrow_mut()
    }

    #[must_use]
    pub fn captured(&self) -> Vec<String> {
        self.state.borrow().captured.clone()
    }

    #[must_use]
    pub fn applied(&self) -> Vec<String> {
        self.state.borrow().applied.clone()
    }

    #[must_use]
    pub fn reverted(&self) -> Vec<String> {
        self.state.borrow().reverted.clone()
    }
}

impl MutationAdapter for FakeAdapter {
    fn kind(&self) -> MutationKind {
        self.kind
    }

    fn capture(&mut self, mutation: &mut Mutation) -> ActionResult {
        let mut state = self.state.borrow_mut();
        if state.fail_capture_for.contains(&mutation.target) {
            return ActionResult::fail("capture", "injected capture failure");
        }
        state.captured.push(mutation.target.clone());
        mutation.existed_before = self.system.has(&mutation.target);
        mutation.before = self.system.get(&mutation.target);
        ActionResult::ok("capture", format!("captured {}", mutation.target))
    }

    fn apply(&mut self, mutation: &Mutation) -> ActionResult {
        let mut state = self.state.borrow_mut();
        if state.fail_apply_for.contains(&mutation.target) {
            return ActionResult::fail("apply", "injected apply failure");
        }
        state.applied.push(mutation.target.clone());
        if !state.silently_ignore_apply_for.contains(&mutation.target) {
            self.system.set(&mutation.target, mutation.after.clone());
        }
        ActionResult::ok("apply", format!("applied {}", mutation.target))
    }

    fn verify(&mut self, mutation: &Mutation) -> ActionResult {
        if self
            .state
            .borrow()
            .fail_verify_for
            .contains(&mutation.target)
        {
            return ActionResult::fail("verify", "injected verify failure");
        }
        if self.system.get(&mutation.target) != mutation.after {
            return ActionResult::fail(
                "verify",
                format!("live state does not match intent for {}", mutation.target),
            );
        }
        ActionResult::ok("verify", format!("verified {}", mutation.target))
    }

    fn revert(&mut self, mutation: &Mutation) -> ActionResult {
        let mut state = self.state.borrow_mut();
        if state.fail_revert_for.contains(&mutation.target) {
            return ActionResult::fail("revert", "injected revert failure");
        }
        state.reverted.push(mutation.target.clone());

        // Reverting a value that did not exist means removing it, not
        // writing a default.
        if mutation.existed_before {
            self.system.set(&mutation.target, mutation.before.clone());
        } else {
            self.system.remove(&mutation.target);
        }
        ActionResult::ok("revert", format!("reverted {}", mutation.target))
    }
}

// ---------------------------------------------------------------------------
// FakeJournal -- durable-by-pretend, with precise failure injection.
// ---------------------------------------------------------------------------

/// Contents, failure knobs and call log of a [`FakeJournal`].
#[derive(Debug, Default)]
pub struct JournalState {
    /// When set, the Nth journal write fails (0-based), counting
    /// `begin`/`append_all`/`mark`/`commit` calls. This is how "the machine
    /// lost power at exactly this instruction" gets tested.
    pub fail_at_write: Option<usize>,

    pub begun: bool,
    pub committed: bool,
    pub final_status: SessionStatus,
    pub session_id: String,
    pub profile_name: String,
    pub records: Vec<Mutation>,
    pub marks: Vec<(usize, MutationStatus)>,
    pub incomplete: Vec<OptimizationSession>,
    /// What `load_active` returns: committed sessions never turned off.
    pub active: Vec<OptimizationSession>,

    /// Session ids whose reopen fails -- the "crashed journal is gone or
    /// unreadable" case recovery must survive without pretending.
    pub fail_resume_for: BTreeSet<String>,
    pub resumed: Vec<String>,

    pub writes: usize,
}

impl JournalState {
    fn should_fail(&mut self) -> bool {
        let fail = self.fail_at_write == Some(self.writes);
        self.writes += 1;
        fail
    }
}

/// In-memory [`Journal`].
#[derive(Debug, Clone, Default)]
pub struct FakeJournal {
    state: Rc<RefCell<JournalState>>,
}

impl FakeJournal {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A boxed clone sharing this handle's state, ready for a transaction.
    #[must_use]
    pub fn boxed(&self) -> Box<dyn Journal> {
        Box::new(self.clone())
    }

    pub fn state(&self) -> RefMut<'_, JournalState> {
        self.state.borrow_mut()
    }

    #[must_use]
    pub fn view(&self) -> Ref<'_, JournalState> {
        self.state.borrow()
    }
}

impl Journal for FakeJournal {
    fn begin(&mut self, session_id: &str, profile_name: &str) -> ActionResult {
        let mut state = self.state.borrow_mut();
        if state.should_fail() {
            return ActionResult::fail("journal_begin", "injected journal failure");
        }
        state.begun = true;
        state.session_id = session_id.to_owned();
        state.profile_name = profile_name.to_owned();
        ActionResult::ok("journal_begin", "journal opened")
    }

    fn append_all(&mut self, mutations: &[Mutation]) -> ActionResult {
        let mut state = self.state.borrow_mut();
        if state.should_fail() {
            return ActionResult::fail("journal_append", "injected journal failure");
        }
        state.records = mutations.to_vec();
        ActionResult::ok("journal_append", "pre-state durable")
    }

    fn mark(&mut self, index: usize, status: MutationStatus) -> ActionResult {
        let mut state = self.state.borrow_mut();
        if state.should_fail() {
            return ActionResult::fail("journal_mark", "injected journal failure");
        }
        state.marks.push((index, status));
        if let Some(record) = state.records.get_mut(index) {
            record.status = status;
        }
        ActionResult::ok("journal_mark", "marked")
    }

    fn resume(&mut self, session_id: &str) -> ActionResult {
        let mut state = self.state.borrow_mut();
        if state.fail_resume_for.contains(session_id) {
            return ActionResult::fail("journal_resume", "injected resume failure");
        }
        state.resumed.push(session_id.to_owned());
        state.session_id = session_id.to_owned();
        state.begun = true;
        state.committed = false;
        ActionResult::ok("journal_resume", format!("resumed {session_id}"))
    }

    fn commit(&mut self, final_status: SessionStatus) -> ActionResult {
        let mut state = self.state.borrow_mut();
        if state.should_fail() {
            return ActionResult::fail("journal_commit", "injected journal failure");
        }
        state.committed = true;
        state.final_status = final_status;
        ActionResult::ok("journal_commit", "committed")
    }

    fn load_incomplete(&mut self) -> Vec<OptimizationSession> {
        self.state.borrow().incomplete.clone()
    }

    fn load_active(&mut self) -> Vec<OptimizationSession> {
        self.state.borrow().active.clone()
    }
}

// ---------------------------------------------------------------------------
// Remaining ports
// ---------------------------------------------------------------------------

/// Process query returning a fixed answer.
#[derive(Debug, Clone, Default)]
pub struct FakeProcessQuery {
    pub detected: Option<DetectedProcess>,
    pub alive: BTreeSet<u32>,
}

impl ProcessQuery for FakeProcessQuery {
    fn find_game_process(&self, _known_executables: &[String]) -> Option<DetectedProcess> {
        self.detected.clone()
    }

    fn is_process_alive(&self, pid: u32) -> bool {
        self.alive.contains(&pid)
    }
}

/// Privilege check returning a fixed answer.
#[derive(Debug, Clone, Copy)]
pub struct FakePrivilege {
    pub elevated: bool,
}

impl Default for FakePrivilege {
    fn default() -> Self {
        Self { elevated: true }
    }
}

impl Privilege for FakePrivilege {
    fn is_elevated(&self) -> bool {
        self.elevated
    }
}

/// Fixed time and sequential session ids (`session-1`, `session-2`, ...).
#[derive(Debug)]
pub struct FakeClock {
    pub time: i64,
    counter: Cell<u32>,
}

impl Default for FakeClock {
    fn default() -> Self {
        Self {
            time: 1_700_000_000,
            counter: Cell::new(0),
        }
    }
}

impl Clock for FakeClock {
    fn now_unix(&self) -> i64 {
        self.time
    }

    fn new_session_id(&self) -> String {
        let next = self.counter.get() + 1;
        self.counter.set(next);
        format!("session-{next}")
    }
}

/// Log sink that keeps every line for assertions.
#[derive(Debug, Default)]
pub struct RecordingLogSink {
    entries: RefCell<Vec<(LogLevel, String)>>,
}

impl RecordingLogSink {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// True when any logged message contains `needle`.
    #[must_use]
    pub fn contains(&self, needle: &str) -> bool {
        self.entries
            .borrow()
            .iter()
            .any(|(_, message)| message.contains(needle))
    }

    #[must_use]
    pub fn entries(&self) -> Vec<(LogLevel, String)> {
        self.entries.borrow().clone()
    }
}

impl LogSink for RecordingLogSink {
    fn log(&self, level: LogLevel, message: &str) {
        self.entries.borrow_mut().push((level, message.to_owned()));
    }
}

/// Recovery guard that permits every target. For tests whose fixtures use
/// synthetic targets (`reg:absent`) no real policy could produce; recovery's
/// policy check itself is tested against a real [`PolicyEngine`](zerphyx_core::PolicyEngine).
#[derive(Debug, Clone, Copy, Default)]
pub struct PermitAll;

impl TargetGuard for PermitAll {
    fn permits(&self, _mutation: &Mutation) -> bool {
        true
    }
}
