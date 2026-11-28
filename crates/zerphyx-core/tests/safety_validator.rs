//! SafetyValidator. Port of `tests/unit/test_safety_validator.cpp`, plus the
//! compiled-in protected set and its agreement with `policy/policy.toml`.

use std::collections::BTreeSet;

use zerphyx_core::services::safety_validator::{PROTECTED_SERVICES, is_protected_service};
use zerphyx_core::{
    Mutation, MutationKind, PolicyTable, RegistryTweak, SafetyValidator, TweakValue,
};

fn tweak(sub_key: &str, value_name: &str) -> RegistryTweak {
    RegistryTweak {
        hive: "HKEY_LOCAL_MACHINE".to_owned(),
        sub_key: sub_key.to_owned(),
        value_name: value_name.to_owned(),
        value: TweakValue::Dword(1),
        ..RegistryTweak::default()
    }
}

fn none() -> Vec<String> {
    Vec::new()
}

#[test]
fn a_critical_service_marked_tunable_is_rejected() {
    let validator = SafetyValidator::new(["WinDefend"], ["WinDefend", "SysMain"], Vec::new());
    let result = validator.validate();

    assert!(!result.success());
    assert!(result.message().contains("WinDefend"));
}

#[test]
fn critical_service_matching_is_case_insensitive() {
    let validator = SafetyValidator::new(["windefend"], ["WINDEFEND"], Vec::new());
    assert!(!validator.validate().success());
}

#[test]
fn non_critical_services_are_accepted() {
    let validator = SafetyValidator::new(["WinDefend"], ["SysMain", "WSearch"], Vec::new());
    assert!(validator.validate().success());
}

#[test]
fn registry_tweaks_targeting_forbidden_paths_are_rejected() {
    for bad in [
        tweak("BCD00000000\\Objects", "AnyValue"),
        tweak("SOFTWARE\\Policies\\Microsoft\\Windows Defender", "Disable"),
        tweak(
            "SYSTEM\\CurrentControlSet\\Services\\EasyAntiCheat",
            "Start",
        ),
    ] {
        let validator = SafetyValidator::new(none(), none(), vec![bad.clone()]);
        assert!(!validator.validate().success(), "{bad:?}");
    }
}

#[test]
fn an_empty_policy_is_vacuously_valid() {
    // Why there is no Default: this result is exactly what a fail-open
    // default would have produced in production.
    let validator = SafetyValidator::new(none(), none(), Vec::new());
    assert!(validator.validate().success());
}

#[test]
fn the_compiled_in_set_applies_even_when_the_policy_omits_it() {
    // A tampered policy with no critical services that tunes Defender.
    let validator = SafetyValidator::new(none(), ["WinDefend"], Vec::new());
    assert!(!validator.validate().success());
    assert!(is_protected_service("windefend"));
}

// ---------------------------------------------------------------------------
// validate_plan -- catches what the static table cannot show.
// ---------------------------------------------------------------------------

#[test]
fn a_planned_mutation_against_a_critical_service_is_rejected() {
    let validator = SafetyValidator::new(["WinDefend", "vgk"], none(), Vec::new());
    // Riot Vanguard, injected by a profile at runtime.
    let plan = [Mutation::new(
        MutationKind::ServiceStartType,
        "vgk",
        4_u32.into(),
    )];

    let result = validator.validate_plan(&plan);

    assert!(!result.success());
    assert!(result.message().contains("vgk"));
}

#[test]
fn stopping_a_critical_service_is_rejected_not_just_disabling_it() {
    // Regression guard from the C++ port: when ServiceRunState was
    // introduced, validate_plan only checked ServiceStartType.
    let validator = SafetyValidator::new(["WinDefend", "vgk"], none(), Vec::new());
    let plan = [Mutation::new(
        MutationKind::ServiceRunState,
        "WinDefend",
        "stopped".into(),
    )];

    let result = validator.validate_plan(&plan);

    assert!(!result.success());
    assert!(result.message().contains("WinDefend"));
    assert!(result.message().contains("service_run_state"));
}

#[test]
fn a_planned_registry_mutation_against_a_forbidden_path_is_rejected() {
    let validator = SafetyValidator::new(none(), none(), Vec::new());
    let plan = [Mutation::new(
        MutationKind::RegistryValue,
        "HKEY_LOCAL_MACHINE\\BCD00000000\\Objects|Element",
        1_u32.into(),
    )];

    assert!(!validator.validate_plan(&plan).success());
}

#[test]
fn a_benign_plan_passes() {
    let validator = SafetyValidator::new(["WinDefend"], none(), Vec::new());
    let plan = [Mutation::new(
        MutationKind::ServiceStartType,
        "SysMain",
        4_u32.into(),
    )];

    assert!(validator.validate_plan(&plan).success());
}

#[test]
fn from_policy_wires_the_table_through() {
    let policy = PolicyTable::new(
        "hp-guid",
        ["WinDefend"],
        ["WinDefend"],
        Vec::new(),
        Vec::<(String, String)>::new(),
    );
    assert!(!SafetyValidator::from_policy(&policy).validate().success());
}

// ---------------------------------------------------------------------------
// The compiled-in set and policy.toml must agree.
// ---------------------------------------------------------------------------

#[test]
fn the_protected_set_matches_policy_toml() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../policy/policy.toml");
    let text = std::fs::read_to_string(path).expect("policy/policy.toml is readable");
    let table: toml::Table = text.parse().expect("policy.toml is valid TOML");

    let critical: BTreeSet<String> = table["services"]["critical"]
        .as_array()
        .expect("[services].critical is an array")
        .iter()
        .map(|v| v.as_str().expect("service names are strings").to_owned())
        .collect();
    let compiled: BTreeSet<String> = PROTECTED_SERVICES.iter().map(|s| (*s).to_owned()).collect();

    assert_eq!(
        critical, compiled,
        "policy.toml [services].critical and PROTECTED_SERVICES diverged"
    );
}
