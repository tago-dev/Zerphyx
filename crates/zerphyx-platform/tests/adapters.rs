//! Platform tier: the adapters against real Win32.
//!
//! Port of the power and timer sections of `tests/platform/test_adapters.cpp`.
//! This suite must not leave the developer's machine changed:
//!
//! * The power test re-applies the scheme that is already active, so it
//!   exercises the full path with zero net change. Switching the machine to
//!   High Performance and back would leave it wrong if the test died between.
//! * The timer tests release what they take (and a timer period is
//!   process-scoped, so the OS reclaims it if the test process dies).

#![cfg(windows)]

use zerphyx_core::{Mutation, MutationAdapter, MutationKind, MutationValue};
use zerphyx_platform::{PowerAdapter, TimerAdapter};

// ---------------------------------------------------------------------------
// Power -- exercised with zero net change
// ---------------------------------------------------------------------------

fn power_mutation(after: MutationValue) -> Mutation {
    Mutation::new(MutationKind::PowerPlan, "active_scheme", after)
}

#[test]
fn the_active_power_scheme_can_be_read() {
    let active = PowerAdapter::active_scheme_guid().unwrap();

    assert_eq!(active.len(), 36);
    assert_eq!(active.as_bytes()[8], b'-');
    assert_eq!(active.as_bytes()[23], b'-');
    assert_eq!(active, active.to_ascii_lowercase());
}

#[test]
fn capture_apply_and_verify_against_the_already_active_scheme() {
    let mut adapter = PowerAdapter;
    let active = PowerAdapter::active_scheme_guid().unwrap();

    // Re-applying the current scheme exercises the full path and leaves the
    // machine exactly as it was found.
    let mut mutation = power_mutation(MutationValue::Str(active.clone()));

    assert!(adapter.capture(&mut mutation).success());
    assert!(mutation.existed_before);
    assert_eq!(mutation.before, MutationValue::Str(active.clone()));

    assert!(adapter.apply(&mutation).success());
    assert!(adapter.verify(&mutation).success());
    assert!(adapter.revert(&mutation).success());
    assert_eq!(PowerAdapter::active_scheme_guid().unwrap(), active);
}

#[test]
fn verify_accepts_an_uppercase_target() {
    let mut adapter = PowerAdapter;
    let active = PowerAdapter::active_scheme_guid().unwrap();
    let mutation = power_mutation(MutationValue::Str(active.to_ascii_uppercase()));

    assert!(adapter.verify(&mutation).success());
}

#[test]
fn verify_catches_a_different_scheme() {
    let mut adapter = PowerAdapter;
    let mutation = power_mutation(MutationValue::Str(
        "00000000-0000-0000-0000-000000000000".to_owned(),
    ));

    assert!(!adapter.verify(&mutation).success());
}

#[test]
fn a_malformed_guid_is_refused_before_reaching_windows() {
    for bad in [
        "not-a-guid",
        "",
        "8c5e7fda-e8bf-4a96-9a85",
        "zzzzzzzz-e8bf-4a96-9a85-a6e23a8c635c",
    ] {
        assert!(PowerAdapter::set_active_scheme(bad).is_err(), "{bad:?}");
    }

    let mut adapter = PowerAdapter;
    assert!(
        !adapter
            .apply(&power_mutation(MutationValue::Absent))
            .success()
    );
    assert!(
        !adapter
            .apply(&power_mutation(MutationValue::Dword(1)))
            .success()
    );
}

#[test]
fn revert_with_no_captured_scheme_fails_rather_than_lying() {
    let mut adapter = PowerAdapter;
    // `before` deliberately left absent. Reporting success here would hide
    // that the machine is still on the applied scheme.
    let mutation = power_mutation(MutationValue::Str(
        "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c".to_owned(),
    ));

    assert!(!adapter.revert(&mutation).success());
}

// ---------------------------------------------------------------------------
// Timer
// ---------------------------------------------------------------------------

fn timer_mutation(hundred_ns: u32) -> Mutation {
    Mutation::new(
        MutationKind::TimerResolution,
        "system",
        MutationValue::Dword(hundred_ns),
    )
}

#[test]
fn the_timer_period_is_taken_and_released() {
    let mut adapter = TimerAdapter::default();
    let mut mutation = timer_mutation(10_000); // 1 ms

    assert!(adapter.capture(&mut mutation).success());
    // Nothing held at start, so revert means release rather than restore.
    assert!(!mutation.existed_before);
    assert_eq!(mutation.before, MutationValue::Absent);

    assert!(adapter.apply(&mutation).success());
    assert!(adapter.verify(&mutation).success());
    assert_eq!(adapter.held_period_ms(), 1);
    assert!(adapter.revert(&mutation).success());
    assert_eq!(adapter.held_period_ms(), 0);

    // Releasing twice must not fail: after a crash the OS has already
    // reclaimed the period, and recovery calls revert anyway.
    assert!(adapter.revert(&mutation).success());
}

#[test]
fn a_period_held_before_the_transaction_is_restored_on_revert() {
    let mut adapter = TimerAdapter::default();

    let first = timer_mutation(20_000); // 2 ms
    assert!(adapter.apply(&first).success());

    let mut second = timer_mutation(10_000);
    assert!(adapter.capture(&mut second).success());
    assert!(second.existed_before);
    assert_eq!(second.before, MutationValue::Dword(20_000));

    assert!(adapter.apply(&second).success());
    assert_eq!(adapter.held_period_ms(), 1);
    assert!(adapter.revert(&second).success());
    assert_eq!(adapter.held_period_ms(), 2);

    assert!(adapter.revert(&first).success());
    assert_eq!(adapter.held_period_ms(), 0);
}

#[test]
fn verify_fails_when_the_period_is_not_held() {
    let mut adapter = TimerAdapter::default();
    assert!(!adapter.verify(&timer_mutation(10_000)).success());
}

#[test]
fn a_period_below_the_device_minimum_is_refused() {
    let mut adapter = TimerAdapter::default();
    let minimum = TimerAdapter::minimum_period_ms().unwrap();

    // 0 rounds up to 1 ms. On a device whose minimum is 1 ms that is
    // accepted; what matters is that an impossible period never silently
    // succeeds.
    let mutation = timer_mutation(0);
    let result = adapter.apply(&mutation);
    if minimum > 1 {
        assert!(!result.success());
    } else {
        assert!(result.success());
        assert!(adapter.revert(&mutation).success());
    }
}

#[test]
fn dropping_the_adapter_releases_its_period() {
    let mut adapter = TimerAdapter::default();
    assert!(adapter.apply(&timer_mutation(10_000)).success());
    // No observable read-back exists for the effective resolution; this
    // guards the Drop path against panicking or double-releasing.
    drop(adapter);
}
