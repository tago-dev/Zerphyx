//! Power scheme mutations via the Power Management API.
//!
//! v1 shelled out to `powercfg /getactivescheme` and regex-scraped stdout for
//! a GUID: a process spawn per read, and a dependency on the tool being
//! present and on its output being localized the way the regex expected.
//! `PowerGetActiveScheme` returns the GUID as a GUID.

use std::ptr;
use std::sync::{Mutex, MutexGuard, PoisonError};

use windows::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree};
use windows::Win32::System::Power::{PowerGetActiveScheme, PowerSetActiveScheme};
use windows::core::GUID;
use zerphyx_core::{ActionResult, Mutation, MutationAdapter, MutationKind, MutationValue};

use crate::win32_util::win32_error_text;

/// Executes [`MutationKind::PowerPlan`]. `after` and `before` are scheme
/// GUIDs as lowercase `8-4-4-4-12` strings.
#[derive(Debug, Default)]
pub struct PowerAdapter;

/// Lowercase `8-4-4-4-12`, the form `powercfg` prints and the policy uses.
fn guid_to_string(guid: &GUID) -> String {
    let d4 = guid.data4;
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        guid.data1, guid.data2, guid.data3, d4[0], d4[1], d4[2], d4[3], d4[4], d4[5], d4[6], d4[7]
    )
}

/// Strict parse: exactly `8-4-4-4-12` hex digits with dashes, either case.
/// Anything else -- braces, a short GUID, a sign -- is rejected outright.
fn parse_guid(text: &str) -> Option<GUID> {
    let bytes = text.as_bytes();
    if bytes.len() != 36 {
        return None;
    }
    let mut hex = String::with_capacity(32);
    for (index, &byte) in bytes.iter().enumerate() {
        if matches!(index, 8 | 13 | 18 | 23) {
            if byte != b'-' {
                return None;
            }
        } else if byte.is_ascii_hexdigit() {
            hex.push(char::from(byte));
        } else {
            return None;
        }
    }
    u128::from_str_radix(&hex, 16).ok().map(GUID::from_u128)
}

/// Power scheme GUIDs are case-insensitive; comparing them as raw strings
/// would report a spurious mismatch during verify.
fn same_guid(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn target_guid(mutation: &Mutation) -> Option<&str> {
    match &mutation.after {
        MutationValue::Str(guid) if !guid.is_empty() => Some(guid),
        _ => None,
    }
}

/// Serializes every call into the Power Management API.
///
/// powrprof reaches the Power service over RPC and binds lazily. When two
/// threads make their first call at the same moment, one of them can fail
/// with `RPC_S_INVALID_BINDING` (0x6A6) -- reproduced by the platform tests,
/// which run in parallel threads, about one run in twenty. A service handling
/// concurrent requests would hit the same race, and a spurious capture failure
/// aborts an activation. The calls are rare and fast, so a lock costs nothing.
static POWER_API: Mutex<()> = Mutex::new(());

fn power_api() -> MutexGuard<'static, ()> {
    // The guarded data is `()`, so a poisoned lock holds no broken state.
    POWER_API.lock().unwrap_or_else(PoisonError::into_inner)
}

impl PowerAdapter {
    /// GUID of the active power scheme.
    pub fn active_scheme_guid() -> Result<String, String> {
        let _serialized = power_api();
        let mut active: *mut GUID = ptr::null_mut();
        // SAFETY: `active` is a valid out-pointer. On success Windows stores a
        // LocalAlloc'd GUID in it, which is read once and freed below.
        let status = unsafe { PowerGetActiveScheme(None, &raw mut active) };
        if status != ERROR_SUCCESS {
            return Err(format!(
                "PowerGetActiveScheme failed: {}",
                win32_error_text(status.0)
            ));
        }
        if active.is_null() {
            return Err("PowerGetActiveScheme returned no scheme".to_owned());
        }
        // SAFETY: non-null and pointing at the GUID Windows just allocated.
        let guid = unsafe { *active };
        // SAFETY: `active` came from LocalAlloc inside PowerGetActiveScheme
        // and is freed exactly once, after its last use.
        unsafe { LocalFree(Some(HLOCAL(active.cast()))) };
        Ok(guid_to_string(&guid))
    }

    /// Makes `guid` the active power scheme.
    pub fn set_active_scheme(guid: &str) -> Result<(), String> {
        let parsed = parse_guid(guid).ok_or_else(|| format!("{guid:?} is not a scheme GUID"))?;
        let _serialized = power_api();
        // SAFETY: `parsed` lives on the stack for the duration of the call.
        let status = unsafe { PowerSetActiveScheme(None, Some(&raw const parsed)) };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!(
                "PowerSetActiveScheme failed for {guid}: {}",
                win32_error_text(status.0)
            ))
        }
    }
}

impl MutationAdapter for PowerAdapter {
    fn kind(&self) -> MutationKind {
        MutationKind::PowerPlan
    }

    fn capture(&mut self, mutation: &mut Mutation) -> ActionResult {
        match Self::active_scheme_guid() {
            Ok(active) => {
                // A power scheme always exists, so `before` is never absent.
                mutation.before = MutationValue::Str(active.clone());
                mutation.existed_before = true;
                ActionResult::ok("power_capture", format!("active scheme is {active}"))
                    .with_original(active)
            }
            Err(reason) => ActionResult::fail("power_capture", reason),
        }
    }

    fn apply(&mut self, mutation: &Mutation) -> ActionResult {
        let Some(wanted) = target_guid(mutation) else {
            return ActionResult::fail("power_apply", "mutation carries no target GUID");
        };
        match Self::set_active_scheme(wanted) {
            Ok(()) => ActionResult::ok("power_apply", format!("active scheme set to {wanted}"))
                .with_new(wanted),
            Err(reason) => ActionResult::fail("power_apply", reason),
        }
    }

    fn verify(&mut self, mutation: &Mutation) -> ActionResult {
        let wanted = target_guid(mutation).unwrap_or_default();
        match Self::active_scheme_guid() {
            Ok(actual) if same_guid(&actual, wanted) => {
                ActionResult::ok("power_verify", "active scheme confirmed")
            }
            Ok(actual) => ActionResult::fail(
                "power_verify",
                format!("expected {wanted} but active scheme is {actual}"),
            ),
            Err(reason) => ActionResult::fail("power_verify", reason),
        }
    }

    fn revert(&mut self, mutation: &Mutation) -> ActionResult {
        let previous = match &mutation.before {
            MutationValue::Str(guid) if !guid.is_empty() => guid,
            // Nothing captured means nothing to restore. Reporting success
            // here would hide that the machine is still on the applied scheme.
            _ => {
                return ActionResult::fail("power_revert", "no captured power scheme to restore");
            }
        };
        match Self::set_active_scheme(previous) {
            Ok(()) => ActionResult::ok(
                "power_revert",
                format!("active scheme restored to {previous}"),
            )
            .with_new(previous.as_str()),
            Err(reason) => ActionResult::fail("power_revert", reason),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HIGH_PERFORMANCE: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";

    #[test]
    fn a_guid_round_trips_through_text() {
        let guid = parse_guid(HIGH_PERFORMANCE).unwrap();
        assert_eq!(
            guid,
            GUID::from_u128(0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c)
        );
        assert_eq!(guid_to_string(&guid), HIGH_PERFORMANCE);
    }

    #[test]
    fn parsing_is_case_insensitive_and_output_is_lowercase() {
        let guid = parse_guid(&HIGH_PERFORMANCE.to_ascii_uppercase()).unwrap();
        assert_eq!(guid_to_string(&guid), HIGH_PERFORMANCE);
        assert!(same_guid(
            HIGH_PERFORMANCE,
            &HIGH_PERFORMANCE.to_ascii_uppercase()
        ));
    }

    #[test]
    fn malformed_guids_are_rejected() {
        for bad in [
            "",
            "not-a-guid",
            "8c5e7fda-e8bf-4a96-9a85",
            "zzzzzzzz-e8bf-4a96-9a85-a6e23a8c635c",
            "{8c5e7fda-e8bf-4a96-9a85-a6b23a8c635}",
            "8c5e7fdaee8bf-4a96-9a85-a6e23a8c635c",
            "+c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
        ] {
            assert!(parse_guid(bad).is_none(), "{bad:?} was accepted");
        }
    }
}
