//! The policy loader against the real `policy/policy.toml`, and every way a
//! policy file is refused.
//!
//! Not Windows-only: the loader needs no Win32, so this file also runs on the
//! Linux portability job.

use std::path::PathBuf;

use zerphyx_core::{
    Effect, GameProfile, MutationKind, PolicyEngine, Provenance, RegistryValueType,
    SafetyValidator, TweakValue,
};
use zerphyx_platform::{load_policy, parse_policy};

fn real_policy_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../policy/policy.toml")
}

// ---------------------------------------------------------------------------
// The canonical file
// ---------------------------------------------------------------------------

#[test]
fn the_canonical_policy_loads() {
    let policy = load_policy(&real_policy_path()).unwrap();

    assert_eq!(
        policy.power_plan_high_performance(),
        "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"
    );
    assert_eq!(policy.critical_services().len(), 15);
    assert!(policy.critical_services().contains("WinDefend"));
    assert_eq!(
        policy.competitive_tunable_services(),
        ["SysMain", "WSearch", "DiagTrack", "MapsBroker"]
    );
    assert_eq!(policy.game_processes().len(), 13);
    assert_eq!(
        policy
            .game_processes()
            .get("Counter-Strike 2")
            .map(String::as_str),
        Some("cs2.exe")
    );

    let tweaks = policy.registry_tweaks();
    assert_eq!(tweaks.len(), 9);
    assert_eq!(policy.per_adapter_tweaks().count(), 2);
    assert_eq!(policy.direct_registry_tweaks().count(), 7);
    // The audit's findings survive the load (docs/POLICY_AUDIT.md).
    assert_eq!(policy.ineffective_tweaks().count(), 4);
    assert_eq!(policy.undocumented_tweaks().count(), 1);
}

#[test]
fn tweak_fields_are_typed_exactly() {
    let policy = load_policy(&real_policy_path()).unwrap();
    let find = |name: &str| {
        policy
            .registry_tweaks()
            .iter()
            .find(|t| t.value_name == name)
            .unwrap()
            .clone()
    };

    // 0xFFFFFFFF in TOML is a positive i64; it must arrive as u32::MAX, not
    // be rejected or wrapped.
    let throttling = find("NetworkThrottlingIndex");
    assert_eq!(throttling.value, TweakValue::Dword(u32::MAX));
    assert_eq!(throttling.value_type, RegistryValueType::Dword);
    assert_eq!(throttling.effect, Effect::RequiresReboot);
    assert_eq!(throttling.provenance, Provenance::Documented);
    assert_eq!(throttling.hive, "HKEY_LOCAL_MACHINE");
    assert!(!throttling.note.starts_with('\n') && !throttling.note.ends_with('\n'));

    let category = find("Scheduling Category");
    assert_eq!(category.value, TweakValue::Str("High".to_owned()));
    assert_eq!(category.value_type, RegistryValueType::Sz);

    let separation = find("Win32PrioritySeparation");
    assert_eq!(separation.value, TweakValue::Dword(38));
    assert_eq!(separation.provenance, Provenance::LegacyDocumented);

    let nagle = find("TCPNoDelay");
    assert!(nagle.per_adapter);
    assert_eq!(nagle.provenance, Provenance::Undocumented);
}

#[test]
fn the_loaded_policy_drives_the_core() {
    let policy = load_policy(&real_policy_path()).unwrap();

    // The safety validator accepts the real table...
    let validated = SafetyValidator::from_policy(&policy).validate();
    assert!(validated.success(), "{validated}");

    // ...and a full plan from it is one the validator and the recovery guard
    // both accept: nothing activation applies is unrevertable.
    let engine = PolicyEngine::new(policy.clone());
    let profile = GameProfile {
        registry_tweaks: true,
        disable_services: policy.competitive_tunable_services().to_vec(),
        ..GameProfile::standard()
    };
    let plan = engine.plan(&profile);
    assert!(plan.iter().any(|m| m.kind == MutationKind::RegistryValue));
    assert!(plan.iter().any(|m| m.kind.targets_service()));
    let plan_check = SafetyValidator::from_policy(&policy).validate_plan(&plan);
    assert!(plan_check.success(), "{plan_check}");
    for mutation in &plan {
        assert!(engine.can_produce(mutation), "{}", mutation.target);
        // Per-adapter tweaks are never planned with the placeholder intact.
        assert!(
            !mutation.target.contains("{adapter_guid}"),
            "{}",
            mutation.target
        );
    }

    assert!(
        engine
            .known_game_executables()
            .iter()
            .any(|exe| exe == "cs2.exe")
    );
}

#[test]
fn a_missing_file_is_an_error_not_a_default() {
    let error = load_policy(&real_policy_path().with_file_name("nope.toml")).unwrap_err();
    assert!(error.message().contains("cannot read"), "{error}");
}

// ---------------------------------------------------------------------------
// Refusals -- each one a way a policy could silently do the wrong thing
// ---------------------------------------------------------------------------

const HEADER: &str = r#"
schema_version = 1
[power]
high_performance_guid = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"
"#;

fn with_tweak(body: &str) -> String {
    format!("{HEADER}\n[[registry_tweaks]]\n{body}")
}

const GOOD_TWEAK: &str = r#"
hive       = "HKEY_LOCAL_MACHINE"
sub_key    = 'SOFTWARE\Zerphyx\Test'
value_name = "Value"
value      = 1
value_type = "REG_DWORD"
provenance = "documented"
"#;

fn refused(text: &str, expected: &str) {
    let result = parse_policy(text);
    assert!(
        result.is_err(),
        "accepted a policy that should fail with {expected:?}:\n{text}"
    );
    if let Err(error) = result {
        assert!(
            error.message().contains(expected),
            "expected {expected:?}, got {error}"
        );
    }
}

#[test]
fn a_minimal_policy_is_accepted_with_defaults() {
    let policy = parse_policy(&with_tweak(GOOD_TWEAK)).unwrap();
    let tweak = &policy.registry_tweaks()[0];
    // `effect` defaults to active, as in v1.
    assert_eq!(tweak.effect, Effect::Active);
    assert!(!tweak.per_adapter);
    assert!(policy.game_processes().is_empty());
    assert!(policy.critical_services().is_empty());
}

#[test]
fn the_schema_version_is_checked() {
    refused(
        "[power]\nhigh_performance_guid = \"8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c\"",
        "schema_version is missing",
    );
    refused(
        &HEADER.replace("schema_version = 1", "schema_version = 2"),
        "not supported",
    );
}

#[test]
fn the_power_scheme_is_required_and_must_be_a_guid() {
    refused("schema_version = 1", "high_performance_guid is missing");
    refused(
        &HEADER.replace("a6e23a8c635c", "a6e23a8c635"),
        "is not a GUID",
    );
    refused(
        &HEADER
            .replace("\"8c5e7fda", "\"{8c5e7fda")
            .replace("635c\"", "635c}\""),
        "is not a GUID",
    );
}

#[test]
fn malformed_toml_is_refused() {
    refused("schema_version = = 1", "malformed TOML");
}

#[test]
fn unknown_fields_are_refused() {
    // A typo that silently drops `per_adapter` would write the placeholder
    // key literally.
    refused(
        &with_tweak(&format!("{GOOD_TWEAK}per_adaptor = true\n")),
        "unknown field",
    );
    refused(&format!("{HEADER}\nfuture_section = 1\n"), "unknown field");
    refused(
        &format!("{HEADER}\n[services]\ncritcal = [\"BFE\"]\n"),
        "unknown field",
    );
}

#[test]
fn required_tweak_fields_are_enforced() {
    for field in [
        "hive",
        "sub_key",
        "value_name",
        "value",
        "value_type",
        "provenance",
    ] {
        // Drop exactly the line whose key is `field`.
        let body: String = GOOD_TWEAK
            .lines()
            .filter(|line| line.split('=').next().map(str::trim) != Some(field))
            .map(|line| format!("{line}\n"))
            .collect();
        assert_eq!(
            body.lines().count(),
            GOOD_TWEAK.lines().count() - 1,
            "{field}"
        );
        refused(&with_tweak(&body), "missing field");
    }
}

#[test]
fn a_value_must_match_its_type_and_fit() {
    refused(
        &with_tweak(&GOOD_TWEAK.replace("value      = 1", "value      = \"1\"")),
        "does not match value_type",
    );
    refused(
        &with_tweak(&GOOD_TWEAK.replace("REG_DWORD", "REG_SZ")),
        "does not match value_type",
    );
    refused(
        &with_tweak(&GOOD_TWEAK.replace("value      = 1", "value      = 0x1FFFFFFFF")),
        "does not fit a REG_DWORD",
    );
    refused(
        &with_tweak(&GOOD_TWEAK.replace("value      = 1", "value      = -1")),
        "does not fit a REG_DWORD",
    );
    refused(
        &with_tweak(&GOOD_TWEAK.replace("REG_DWORD", "REG_BINARY")),
        "unsupported value_type",
    );
    refused(
        &with_tweak(&GOOD_TWEAK.replace("value      = 1", "value      = 1.5")),
        "",
    );
}

#[test]
fn enumerations_are_closed() {
    refused(
        &with_tweak(&GOOD_TWEAK.replace("\"documented\"", "\"probably-fine\"")),
        "invalid provenance",
    );
    refused(
        &with_tweak(&format!("{GOOD_TWEAK}effect = \"turbo\"\n")),
        "invalid effect",
    );
}

#[test]
fn targets_must_be_ones_the_registry_adapter_accepts() {
    refused(
        &with_tweak(&GOOD_TWEAK.replace("HKEY_LOCAL_MACHINE", "HKEY_CLASSES_ROOT")),
        "unknown hive",
    );
    refused(
        &with_tweak(&GOOD_TWEAK.replace("\"Value\"", "\"Va|lue\"")),
        "'|'",
    );
    refused(
        &with_tweak(&GOOD_TWEAK.replace("\"Value\"", "\"\"")),
        "must not be empty",
    );
}

#[test]
fn per_adapter_must_agree_with_the_placeholder() {
    let placeholder = GOOD_TWEAK.replace(
        r"SOFTWARE\Zerphyx\Test",
        r"SYSTEM\Interfaces\{adapter_guid}",
    );
    refused(
        &with_tweak(&placeholder),
        "per_adapter = false but sub_key contains",
    );
    refused(
        &with_tweak(&format!("{GOOD_TWEAK}per_adapter = true\n")),
        "per_adapter = true but sub_key lacks",
    );
    assert!(parse_policy(&with_tweak(&format!("{placeholder}per_adapter = true\n"))).is_ok());
}

#[test]
fn services_must_not_contradict_each_other() {
    refused(
        &format!(
            "{HEADER}\n[services]\ncritical = [\"SysMain\"]\ncompetitive_tunable = [\"sysmain\"]\n"
        ),
        "both critical and competitive_tunable",
    );
    refused(
        &format!("{HEADER}\n[services]\ncritical = [\" \"]\n"),
        "empty service name",
    );
}

#[test]
fn game_entries_must_not_be_empty() {
    refused(
        &format!("{HEADER}\n[games]\n\"Game\" = \"\"\n"),
        "[games] has an empty entry",
    );
}
