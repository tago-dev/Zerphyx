//! System timer resolution.
//!
//! # Deliberate deviation from ARCHITECTURE.md (carried over from C++)
//!
//! The architecture names `NtSetTimerResolution`. That function is
//! **undocumented**: it lives in ntdll with no Microsoft contract, and its
//! behaviour has changed between Windows releases. Zerphyx's rule is "never
//! apply undocumented system modifications" (SECURITY.md), and
//! docs/POLICY_AUDIT.md already dropped a registry tweak for exactly that
//! reason. So this uses `timeBeginPeriod` / `timeEndPeriod` (winmm,
//! documented), as the C++ adapter did.
//!
//! Since Windows 10 2004 a timer period request is **process-scoped**, not
//! global. That is a feature here: if the service dies, Windows reclaims the
//! request, so this is the one mutation that self-heals on crash and needs no
//! journal replay. It is also why the policy audit lists it as a likely
//! no-op for games.

use windows::Win32::Media::{
    TIMECAPS, TIMERR_NOERROR, timeBeginPeriod, timeEndPeriod, timeGetDevCaps,
};
use zerphyx_core::{ActionResult, Mutation, MutationAdapter, MutationKind, MutationValue};

/// `after` is expressed in 100-nanosecond units (10 000 == 1 ms).
const HUNDRED_NS_PER_MS: u32 = 10_000;

/// Executes [`MutationKind::TimerResolution`].
#[derive(Debug, Default)]
pub struct TimerAdapter {
    /// The period currently held by this process, in ms. 0 means none.
    held_period_ms: u32,
}

/// The plan's 100 ns target in whole milliseconds, never 0.
fn requested_period_ms(mutation: &Mutation) -> u32 {
    match mutation.after {
        MutationValue::Dword(hundred_ns) => (hundred_ns / HUNDRED_NS_PER_MS).max(1),
        _ => 1,
    }
}

fn begin_period(ms: u32) -> bool {
    // SAFETY: plain value argument; no pointers involved.
    unsafe { timeBeginPeriod(ms) == TIMERR_NOERROR }
}

fn end_period(ms: u32) -> bool {
    // SAFETY: plain value argument; no pointers involved.
    unsafe { timeEndPeriod(ms) == TIMERR_NOERROR }
}

impl TimerAdapter {
    /// Smallest period the device supports, in milliseconds.
    #[must_use]
    pub fn minimum_period_ms() -> Option<u32> {
        let mut caps = TIMECAPS::default();
        let size = u32::try_from(size_of::<TIMECAPS>()).ok()?;
        // SAFETY: `caps` is a valid, writable TIMECAPS and `size` is its size.
        let status = unsafe { timeGetDevCaps(&raw mut caps, size) };
        // MMSYSERR_NOERROR is 0.
        (status == 0 && caps.wPeriodMin != 0).then_some(caps.wPeriodMin)
    }

    /// The period this adapter currently holds, in ms (0 when none).
    #[must_use]
    pub fn held_period_ms(&self) -> u32 {
        self.held_period_ms
    }
}

impl Drop for TimerAdapter {
    fn drop(&mut self) {
        // A period held by a process that exits is reclaimed by Windows
        // anyway, but a long-lived service that merely drops the adapter
        // would otherwise keep the system at high resolution for no reason.
        if self.held_period_ms != 0 {
            let _ = end_period(self.held_period_ms);
            self.held_period_ms = 0;
        }
    }
}

impl MutationAdapter for TimerAdapter {
    fn kind(&self) -> MutationKind {
        MutationKind::TimerResolution
    }

    fn capture(&mut self, mutation: &mut Mutation) -> ActionResult {
        // Windows exposes no documented way to read the current resolution.
        // None is needed: the period is per-process, so this process holds
        // exactly what it has requested -- which is known.
        //
        // `existed_before == false` when nothing is held, which makes revert
        // mean "release", not "restore some previous value" -- the same
        // distinction the registry adapter relies on.
        if self.held_period_ms == 0 {
            mutation.before = MutationValue::Absent;
            mutation.existed_before = false;
        } else {
            mutation.before =
                MutationValue::Dword(self.held_period_ms.saturating_mul(HUNDRED_NS_PER_MS));
            mutation.existed_before = true;
        }

        match Self::minimum_period_ms() {
            Some(minimum) => ActionResult::ok(
                "timer_capture",
                format!("device minimum period is {minimum} ms"),
            ),
            None => ActionResult::fail("timer_capture", "timeGetDevCaps failed"),
        }
    }

    fn apply(&mut self, mutation: &Mutation) -> ActionResult {
        let wanted = requested_period_ms(mutation);

        if let Some(minimum) = Self::minimum_period_ms()
            && wanted < minimum
        {
            return ActionResult::fail(
                "timer_apply",
                format!("requested {wanted} ms is below the device minimum of {minimum} ms"),
            );
        }

        if !begin_period(wanted) {
            return ActionResult::fail("timer_apply", format!("timeBeginPeriod({wanted}) failed"));
        }
        // Applying over a period this adapter already holds would otherwise
        // leak the older request until the process exits.
        if self.held_period_ms != 0 {
            let _ = end_period(self.held_period_ms);
        }
        self.held_period_ms = wanted;
        ActionResult::ok("timer_apply", format!("timer period set to {wanted} ms"))
            .with_new(wanted.to_string())
    }

    fn verify(&mut self, mutation: &Mutation) -> ActionResult {
        let wanted = requested_period_ms(mutation);

        // There is no documented read-back for the effective resolution, so
        // this verifies what can honestly be verified: that this process
        // holds the period it asked for.
        if self.held_period_ms == wanted {
            ActionResult::ok(
                "timer_verify",
                format!("holding a {wanted} ms timer period"),
            )
        } else {
            ActionResult::fail(
                "timer_verify",
                format!(
                    "expected to hold {wanted} ms but hold {}",
                    self.held_period_ms
                ),
            )
        }
    }

    fn revert(&mut self, mutation: &Mutation) -> ActionResult {
        if self.held_period_ms == 0 {
            // Nothing held. This is the normal path after a crash: the process
            // that held the period is gone and Windows already reclaimed it.
            return ActionResult::ok("timer_revert", "no timer period held; nothing to release")
                .with_new("noop");
        }

        let releasing = self.held_period_ms;
        if !end_period(releasing) {
            return ActionResult::fail(
                "timer_revert",
                format!("timeEndPeriod({releasing}) failed"),
            );
        }
        self.held_period_ms = 0;

        // If a period was held before this transaction, take it again.
        if mutation.existed_before
            && let MutationValue::Dword(previous) = mutation.before
        {
            let previous_ms = previous / HUNDRED_NS_PER_MS;
            if previous_ms != 0 && begin_period(previous_ms) {
                self.held_period_ms = previous_ms;
            }
        }

        ActionResult::ok(
            "timer_revert",
            format!("released {releasing} ms timer period"),
        )
    }
}
