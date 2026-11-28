//! Platform tier: the registry adapter against the real registry.
//!
//! Port of the registry section of `tests/platform/test_adapters.cpp`.
//!
//! Every test writes only under its own key,
//! `HKCU\Software\ZerphyxTest\<pid>-<n>`, which needs no elevation and is
//! deleted when the test ends. Nothing here touches the HKLM keys the real
//! policy targets. (The C++ suite shared one key and wiped it; Rust runs
//! tests in parallel, so a shared key would let one test delete another's
//! values mid-run.)

#![cfg(windows)]
// Setup helpers sit outside `#[test]` functions; a failed setup aborts.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_BINARY, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE,
    REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW, RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR};
use zerphyx_core::{
    AdapterRegistry, Mutation, MutationAdapter, MutationKind, MutationValue, Transaction,
};
use zerphyx_platform::RegistryAdapter;
use zerphyx_testkit::{FakeAdapter, FakeClock, FakeJournal, FakeSystem, RecordingLogSink};

const PARENT: &str = r"Software\ZerphyxTest";

/// A private scratch key under HKCU, deleted with everything in it on drop.
struct ScratchKey {
    sub_key: String,
}

impl ScratchKey {
    fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let sub_key = format!(
            r"{PARENT}\{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let scratch = Self { sub_key };
        scratch.wipe();
        scratch
    }

    /// `HKEY_CURRENT_USER\...|value_name`, the target form the policy uses.
    fn target(&self, value_name: &str) -> String {
        format!(r"HKEY_CURRENT_USER\{}|{value_name}", self.sub_key)
    }

    /// Writes raw bytes of any type, bypassing the adapter.
    fn seed_raw(&self, value_name: &str, kind: REG_VALUE_TYPE, data: &[u8]) {
        let sub_key = HSTRING::from(self.sub_key.as_str());
        let mut key = HKEY::default();
        // SAFETY: test setup; strings outlive the calls, the key is closed.
        unsafe {
            assert_eq!(
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    &sub_key,
                    None,
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &raw mut key,
                    None,
                ),
                ERROR_SUCCESS
            );
            let name = HSTRING::from(value_name);
            assert_eq!(
                RegSetValueExW(key, &name, None, kind, Some(data)),
                ERROR_SUCCESS
            );
            let _ = RegCloseKey(key);
        }
    }

    fn wipe(&self) {
        let sub_key = HSTRING::from(self.sub_key.as_str());
        // SAFETY: deletes only this test's private key. Failure means there
        // was nothing to delete.
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &sub_key);
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &sub_key);
        }
    }
}

impl Drop for ScratchKey {
    fn drop(&mut self) {
        self.wipe();
        // Remove the shared parent once the last test is done with it;
        // RegDeleteKeyW refuses while any sibling key still exists.
        let parent = HSTRING::from(PARENT);
        // SAFETY: as above.
        let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &parent) };
    }
}

fn registry(target: String, after: MutationValue) -> Mutation {
    Mutation::new(MutationKind::RegistryValue, target, after)
}

fn read(target: String) -> Option<MutationValue> {
    let mut probe = registry(target, MutationValue::Absent);
    assert!(RegistryAdapter.capture(&mut probe).success());
    probe.existed_before.then_some(probe.before)
}

#[test]
fn reverting_a_value_that_did_not_exist_deletes_it() {
    let scratch = ScratchKey::new();
    let mut adapter = RegistryAdapter;
    let mut mutation = registry(scratch.target("FreshValue"), MutationValue::Dword(42));

    assert!(adapter.capture(&mut mutation).success());
    assert!(!mutation.existed_before);
    assert_eq!(mutation.before, MutationValue::Absent);

    assert!(adapter.apply(&mutation).success());
    assert!(adapter.verify(&mutation).success());
    assert!(adapter.revert(&mutation).success());

    // Gone, not present with a default. A leftover zero would look like a
    // successful rollback while leaving the machine modified.
    assert_eq!(read(scratch.target("FreshValue")), None);

    // Reverting again is harmless: recovery may revert a value twice.
    assert!(adapter.revert(&mutation).success());
}

#[test]
fn reverting_a_value_that_existed_restores_the_original() {
    let scratch = ScratchKey::new();
    let mut adapter = RegistryAdapter;
    assert!(
        adapter
            .apply(&registry(
                scratch.target("Existing"),
                MutationValue::Dword(20)
            ))
            .success()
    );

    let mut mutation = registry(scratch.target("Existing"), MutationValue::Dword(0));
    assert!(adapter.capture(&mut mutation).success());
    assert!(mutation.existed_before);
    assert_eq!(mutation.before, MutationValue::Dword(20));

    assert!(adapter.apply(&mutation).success());
    assert!(adapter.verify(&mutation).success());
    assert_eq!(
        read(scratch.target("Existing")),
        Some(MutationValue::Dword(0))
    );

    assert!(adapter.revert(&mutation).success());
    assert_eq!(
        read(scratch.target("Existing")),
        Some(MutationValue::Dword(20))
    );
}

#[test]
fn string_values_round_trip() {
    let scratch = ScratchKey::new();
    let mut adapter = RegistryAdapter;

    for text in ["High", "", "Prioridade média ✓"] {
        let mutation = registry(scratch.target("Category"), MutationValue::from(text));
        assert!(adapter.apply(&mutation).success());
        assert!(adapter.verify(&mutation).success());
        assert_eq!(
            read(scratch.target("Category")),
            Some(MutationValue::from(text))
        );
    }
}

#[test]
fn an_empty_string_is_present_not_absent() {
    let scratch = ScratchKey::new();
    let mut adapter = RegistryAdapter;
    assert!(
        adapter
            .apply(&registry(scratch.target("Empty"), MutationValue::from("")))
            .success()
    );

    let mut mutation = registry(scratch.target("Empty"), MutationValue::from("x"));
    assert!(adapter.capture(&mut mutation).success());
    // Rollback must write "" back, not delete the value.
    assert!(mutation.existed_before);
    assert_eq!(mutation.before, MutationValue::from(""));
}

#[test]
fn a_value_under_a_missing_key_is_absent_and_its_revert_is_clean() {
    let scratch = ScratchKey::new();
    let mut adapter = RegistryAdapter;
    let deep = format!(
        r"HKEY_CURRENT_USER\{}\Not\Yet\There|Value",
        scratch_sub(&scratch)
    );
    let mut mutation = registry(deep.clone(), MutationValue::Dword(1));

    assert!(adapter.capture(&mut mutation).success());
    assert!(!mutation.existed_before);
    assert!(adapter.apply(&mutation).success()); // creates the key path
    assert!(adapter.verify(&mutation).success());
    assert!(adapter.revert(&mutation).success());
    assert_eq!(read(deep), None);
}

fn scratch_sub(scratch: &ScratchKey) -> String {
    scratch
        .target("x")
        .trim_start_matches(r"HKEY_CURRENT_USER\")
        .trim_end_matches("|x")
        .to_owned()
}

#[test]
fn verify_catches_a_value_changed_behind_our_back() {
    let scratch = ScratchKey::new();
    let mut adapter = RegistryAdapter;
    let mutation = registry(scratch.target("Watched"), MutationValue::Dword(1));
    assert!(adapter.apply(&mutation).success());

    // Something else overwrites it -- Group Policy, another tool, a user.
    assert!(
        adapter
            .apply(&registry(
                scratch.target("Watched"),
                MutationValue::Dword(999)
            ))
            .success()
    );
    assert!(!adapter.verify(&mutation).success());

    // Same number, different type, is also a mismatch.
    assert!(
        adapter
            .apply(&registry(
                scratch.target("Watched"),
                MutationValue::from("1")
            ))
            .success()
    );
    assert!(!adapter.verify(&mutation).success());
}

#[test]
fn values_of_other_types_are_refused_and_left_alone() {
    let scratch = ScratchKey::new();
    let mut adapter = RegistryAdapter;

    // REG_EXPAND_SZ: C++ captured it as a plain string and restored it as
    // REG_SZ, silently changing the value's type on rollback.
    let expand: Vec<u8> = "%SystemRoot%\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    scratch.seed_raw("Expand", REG_EXPAND_SZ, &expand);
    scratch.seed_raw("Binary", REG_BINARY, &[1, 2, 3]);

    for name in ["Expand", "Binary"] {
        let mut mutation = registry(scratch.target(name), MutationValue::Dword(1));
        let captured = adapter.capture(&mut mutation);
        assert!(!captured.success(), "{name}: {captured}");
        assert!(captured.message().contains("does not modify"), "{captured}");
        // Capture failing aborts the transaction before anything is written.
        assert!(!adapter.verify(&mutation).success());
    }
}

#[test]
fn values_that_cannot_be_written_are_refused() {
    let scratch = ScratchKey::new();
    let mut adapter = RegistryAdapter;
    for after in [
        MutationValue::Absent,
        MutationValue::MultiStr(vec!["a".into()]),
        MutationValue::from("nul\0inside"),
    ] {
        let result = adapter.apply(&registry(scratch.target("Refused"), after.clone()));
        assert!(!result.success(), "{after:?} was written");
    }
    assert_eq!(read(scratch.target("Refused")), None);
}

#[test]
fn a_malformed_target_fails_instead_of_writing_somewhere_else() {
    let mut adapter = RegistryAdapter;
    for target in [
        "not a valid target",
        r"HKEY_CURRENT_USER\Software\ZerphyxTest\{adapter_guid}|Value",
        r"HKEY_USERS\.DEFAULT\Software|Value",
    ] {
        let mut mutation = registry(target.to_owned(), MutationValue::Dword(1));
        assert!(!adapter.capture(&mut mutation).success(), "{target}");
        assert!(!adapter.apply(&mutation).success(), "{target}");
        assert!(!adapter.verify(&mutation).success(), "{target}");
        assert!(!adapter.revert(&mutation).success(), "{target}");
    }
}

#[test]
fn a_failed_transaction_leaves_the_registry_bit_identical() {
    let scratch = ScratchKey::new();
    let mut adapter = RegistryAdapter;
    assert!(
        adapter
            .apply(&registry(
                scratch.target("Existing"),
                MutationValue::Dword(20)
            ))
            .success()
    );

    // A later mutation fails, so the transaction rolls back the two real
    // registry writes that preceded it.
    let system = FakeSystem::new();
    system.seed("active_scheme", "balanced");
    let power = FakeAdapter::new(MutationKind::PowerPlan, &system);
    power.knobs().fail_apply_for.insert("active_scheme".into());

    let mut adapters = AdapterRegistry::new();
    adapters.register(Box::new(RegistryAdapter));
    adapters.register(power.boxed());
    let (log, clock) = (RecordingLogSink::new(), FakeClock::default());
    let outcome = Transaction::new(adapters, FakeJournal::new().boxed(), &log, &clock).run(
        vec![
            registry(scratch.target("Existing"), MutationValue::Dword(0)),
            registry(scratch.target("Absent"), MutationValue::from("High")),
            Mutation::new(
                MutationKind::PowerPlan,
                "active_scheme",
                MutationValue::from("high"),
            ),
        ],
        "standard",
    );

    assert!(!outcome.success);
    assert!(outcome.rollback_complete, "{:?}", outcome.results);
    assert_eq!(
        read(scratch.target("Existing")),
        Some(MutationValue::Dword(20))
    );
    assert_eq!(read(scratch.target("Absent")), None);
}
