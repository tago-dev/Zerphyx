//! PolicyEngine -- profile to ordered mutation plan.
//! Port of `tests/unit/test_policy_engine.cpp`, plus `can_produce`.

use zerphyx_core::{
    Effect, GameProfile, Mutation, MutationKind, MutationStatus, MutationValue, PolicyEngine,
    PolicyTable, Provenance, RegistryTweak, TweakValue,
};

const PER_ADAPTER_SUB_KEY: &str =
    "SYSTEM\\CurrentControlSet\\Services\\Tcpip\\Parameters\\Interfaces\\{adapter_guid}";

fn make_policy() -> PolicyTable {
    let fixed = RegistryTweak {
        hive: "HKEY_LOCAL_MACHINE".to_owned(),
        sub_key: "SOFTWARE\\Test".to_owned(),
        value_name: "SystemResponsiveness".to_owned(),
        value: TweakValue::Dword(0),
        effect: Effect::NoOp,
        provenance: Provenance::Documented,
        ..RegistryTweak::default()
    };
    let per_adapter = RegistryTweak {
        hive: "HKEY_LOCAL_MACHINE".to_owned(),
        sub_key: PER_ADAPTER_SUB_KEY.to_owned(),
        value_name: "TCPNoDelay".to_owned(),
        value: TweakValue::Dword(1),
        per_adapter: true,
        provenance: Provenance::Undocumented,
        ..RegistryTweak::default()
    };
    PolicyTable::new(
        "hp-guid",
        ["WinDefend"],
        ["SysMain", "WSearch"],
        vec![fixed, per_adapter],
        [
            ("Counter-Strike 2", "cs2.exe"),
            ("Valorant", "valorant.exe"),
        ],
    )
}

fn kinds_of(plan: &[Mutation]) -> Vec<MutationKind> {
    plan.iter().map(|m| m.kind).collect()
}

#[test]
fn the_standard_profile_plans_power_priority_and_timer() {
    let engine = PolicyEngine::new(make_policy());
    let plan = engine.plan(&GameProfile::standard());

    assert_eq!(
        kinds_of(&plan),
        [
            MutationKind::PowerPlan,
            MutationKind::ProcessPriority,
            MutationKind::TimerResolution
        ]
    );
}

#[test]
fn mutation_order_is_services_registry_power_priority_timer() {
    let profile = GameProfile {
        registry_tweaks: true,
        disable_services: vec!["SysMain".to_owned(), "WSearch".to_owned()],
        ..GameProfile::standard()
    };
    let plan = PolicyEngine::new(make_policy()).plan(&profile);

    // Ordering is load-bearing: rollback walks this list backward, so the
    // most disruptive change is undone last. Each service contributes two
    // mutations -- stop, then disable.
    assert_eq!(
        kinds_of(&plan),
        [
            MutationKind::ServiceRunState,
            MutationKind::ServiceStartType,
            MutationKind::ServiceRunState,
            MutationKind::ServiceStartType,
            MutationKind::RegistryValue,
            MutationKind::PowerPlan,
            MutationKind::ProcessPriority,
            MutationKind::TimerResolution,
        ]
    );
}

#[test]
fn reverse_order_restores_a_service_in_the_only_workable_sequence() {
    let profile = GameProfile {
        power_plan: false,
        process_priority: false,
        high_resolution_timer: false,
        disable_services: vec!["SysMain".to_owned()],
        ..GameProfile::standard()
    };
    let plan = PolicyEngine::new(make_policy()).plan(&profile);

    assert_eq!(plan.len(), 2);
    assert_eq!(plan[0].kind, MutationKind::ServiceRunState);
    assert_eq!(plan[1].kind, MutationKind::ServiceStartType);

    // Reverting walks backward: [restore start type, restart service]. The
    // opposite order cannot work -- a disabled service refuses to start.
    assert_eq!(plan[0].after, "stopped".into());
    assert_eq!(plan[1].after, MutationValue::Dword(4)); // SERVICE_DISABLED
}

#[test]
fn per_adapter_tweaks_are_excluded_from_the_plan() {
    let profile = GameProfile {
        registry_tweaks: true,
        ..GameProfile::standard()
    };
    let plan = PolicyEngine::new(make_policy()).plan(&profile);

    let registry_count = plan
        .iter()
        .filter(|m| m.kind == MutationKind::RegistryValue)
        .count();
    assert_eq!(registry_count, 1);
    assert!(plan.iter().all(|m| !m.target.contains("{adapter_guid}")));
}

#[test]
fn a_disabled_profile_flag_removes_its_mutation() {
    let profile = GameProfile {
        power_plan: false,
        high_resolution_timer: false,
        ..GameProfile::standard()
    };
    let plan = PolicyEngine::new(make_policy()).plan(&profile);

    assert_eq!(kinds_of(&plan), [MutationKind::ProcessPriority]);
}

#[test]
fn plan_leaves_before_empty_for_capture_to_fill() {
    for mutation in PolicyEngine::new(make_policy()).plan(&GameProfile::standard()) {
        assert_eq!(mutation.before, MutationValue::Absent);
        assert_eq!(mutation.status, MutationStatus::Planned);
    }
}

#[test]
fn known_game_executables_is_sorted_and_complete() {
    let engine = PolicyEngine::new(make_policy());
    assert_eq!(engine.known_game_executables(), ["cs2.exe", "valorant.exe"]);
}

#[test]
fn game_name_is_case_insensitive_with_executable_fallback() {
    let engine = PolicyEngine::new(make_policy());
    assert_eq!(engine.game_name("CS2.EXE"), "Counter-Strike 2");
    assert_eq!(engine.game_name("notepad.exe"), "notepad.exe");
}

#[test]
fn policy_table_audit_accessors_classify_tweaks() {
    let policy = make_policy();

    assert_eq!(policy.direct_registry_tweaks().count(), 1);
    assert_eq!(policy.per_adapter_tweaks().count(), 1);

    let undocumented: Vec<_> = policy.undocumented_tweaks().collect();
    let ineffective: Vec<_> = policy.ineffective_tweaks().collect();
    assert_eq!(undocumented.len(), 1);
    assert_eq!(ineffective.len(), 1);
    assert_eq!(undocumented[0].value_name, "TCPNoDelay");
    assert_eq!(ineffective[0].value_name, "SystemResponsiveness");
}

// ---------------------------------------------------------------------------
// can_produce -- the rule shared by activation and crash recovery.
// ---------------------------------------------------------------------------

fn mutation(kind: MutationKind, target: &str) -> Mutation {
    Mutation::new(kind, target, MutationValue::Absent)
}

#[test]
fn every_mutation_the_engine_plans_is_one_it_can_produce() {
    let engine = PolicyEngine::new(make_policy());
    let profile = GameProfile {
        registry_tweaks: true,
        disable_services: vec!["SysMain".to_owned(), "wsearch".to_owned()],
        ..GameProfile::standard()
    };
    for planned in engine.plan(&profile) {
        assert!(engine.can_produce(&planned), "{planned:?}");
    }
}

#[test]
fn registry_targets_outside_the_policy_are_not_producible() {
    let engine = PolicyEngine::new(make_policy());
    assert!(!engine.can_produce(&mutation(
        MutationKind::RegistryValue,
        "HKEY_LOCAL_MACHINE\\SOFTWARE\\Evil|Payload"
    )));
    // Same key, different value name.
    assert!(!engine.can_produce(&mutation(
        MutationKind::RegistryValue,
        "HKEY_LOCAL_MACHINE\\SOFTWARE\\Test|Other"
    )));
}

#[test]
fn per_adapter_targets_need_a_real_guid_in_the_placeholder() {
    let engine = PolicyEngine::new(make_policy());
    let expanded = format!(
        "HKEY_LOCAL_MACHINE\\{}|TCPNoDelay",
        PER_ADAPTER_SUB_KEY.replace("{adapter_guid}", "{4D36E972-E325-11CE-BFC1-08002BE10318}")
    );
    assert!(engine.can_produce(&mutation(MutationKind::RegistryValue, &expanded)));

    // The literal placeholder, or a path smuggled through its position, is
    // not a GUID.
    let literal = format!("HKEY_LOCAL_MACHINE\\{PER_ADAPTER_SUB_KEY}|TCPNoDelay");
    assert!(!engine.can_produce(&mutation(MutationKind::RegistryValue, &literal)));
    let smuggled = format!(
        "HKEY_LOCAL_MACHINE\\{}|TCPNoDelay",
        PER_ADAPTER_SUB_KEY.replace("{adapter_guid}", "..\\..\\..\\Control\\Session Manager")
    );
    assert!(!engine.can_produce(&mutation(MutationKind::RegistryValue, &smuggled)));
}

#[test]
fn only_tunable_non_critical_services_are_producible() {
    let engine = PolicyEngine::new(make_policy());
    assert!(engine.can_produce(&mutation(MutationKind::ServiceStartType, "SysMain")));
    assert!(engine.can_produce(&mutation(MutationKind::ServiceRunState, "sysmain")));
    assert!(!engine.can_produce(&mutation(MutationKind::ServiceStartType, "Spooler")));
    assert!(!engine.can_produce(&mutation(MutationKind::ServiceRunState, "WinDefend")));
}

#[test]
fn a_protected_service_is_never_producible_even_if_the_policy_lists_it() {
    // A tampered policy table that marks a protected service as tunable.
    let policy = PolicyTable::new(
        "hp-guid",
        Vec::<String>::new(),
        ["vgk"],
        Vec::new(),
        Vec::<(String, String)>::new(),
    );
    let engine = PolicyEngine::new(policy);
    assert!(!engine.can_produce(&mutation(MutationKind::ServiceStartType, "vgk")));
}

#[test]
fn power_and_timer_have_exactly_one_target() {
    let engine = PolicyEngine::new(make_policy());
    assert!(engine.can_produce(&mutation(MutationKind::PowerPlan, "active_scheme")));
    assert!(!engine.can_produce(&mutation(MutationKind::PowerPlan, "other")));
    assert!(engine.can_produce(&mutation(MutationKind::TimerResolution, "system")));
    assert!(!engine.can_produce(&mutation(MutationKind::TimerResolution, "other")));
}
