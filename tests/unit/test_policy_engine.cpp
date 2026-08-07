// PolicyEngine -- profile to ordered mutation plan.
#include <catch2/catch_test_macros.hpp>

#include <algorithm>

#include "zerphyx/core/services/policy_engine.hpp"

using namespace zerphyx::core;

namespace {

[[nodiscard]] PolicyTable make_policy() {
    std::vector<RegistryTweak> tweaks;

    RegistryTweak fixed;
    fixed.hive = "HKEY_LOCAL_MACHINE";
    fixed.sub_key = "SOFTWARE\\Test";
    fixed.value_name = "SystemResponsiveness";
    fixed.value = std::uint32_t{0};
    fixed.effect = Effect::NoOp;
    fixed.provenance = Provenance::Documented;
    tweaks.push_back(fixed);

    RegistryTweak per_adapter;
    per_adapter.hive = "HKEY_LOCAL_MACHINE";
    per_adapter.sub_key = "SYSTEM\\...\\Interfaces\\{adapter_guid}";
    per_adapter.value_name = "TCPNoDelay";
    per_adapter.value = std::uint32_t{1};
    per_adapter.per_adapter = true;
    per_adapter.provenance = Provenance::Undocumented;
    tweaks.push_back(per_adapter);

    return PolicyTable{"hp-guid",
                       {"WinDefend"},
                       {"SysMain"},
                       tweaks,
                       {{"Counter-Strike 2", "cs2.exe"}, {"Valorant", "valorant.exe"}}};
}

[[nodiscard]] std::vector<MutationKind> kinds_of(const std::vector<Mutation>& plan) {
    std::vector<MutationKind> kinds;
    kinds.reserve(plan.size());
    for (const auto& mutation : plan) {
        kinds.push_back(mutation.kind);
    }
    return kinds;
}

}  // namespace

TEST_CASE("the standard profile plans power, priority and timer", "[policy]") {
    const PolicyEngine engine{make_policy()};
    const std::vector<Mutation> plan = engine.plan(GameProfile::standard());

    REQUIRE(kinds_of(plan) == std::vector<MutationKind>{MutationKind::PowerPlan,
                                                        MutationKind::ProcessPriority,
                                                        MutationKind::TimerResolution});
}

TEST_CASE("mutation order is services, registry, power, priority, timer", "[policy]") {
    GameProfile profile;
    profile.registry_tweaks = true;
    profile.disable_services = {"SysMain", "WSearch"};

    const PolicyEngine engine{make_policy()};
    const std::vector<Mutation> plan = engine.plan(profile);

    // Ordering is load-bearing: rollback walks this list backward, so the
    // most disruptive change is undone last.
    //
    // Each service contributes two mutations -- stop, then disable. Changing
    // only the start type would leave a running service running, an
    // "optimization" with no effect until the next reboot.
    REQUIRE(kinds_of(plan) == std::vector<MutationKind>{MutationKind::ServiceRunState,
                                                        MutationKind::ServiceStartType,
                                                        MutationKind::ServiceRunState,
                                                        MutationKind::ServiceStartType,
                                                        MutationKind::RegistryValue,
                                                        MutationKind::PowerPlan,
                                                        MutationKind::ProcessPriority,
                                                        MutationKind::TimerResolution});
}

TEST_CASE("reverse order restores a service in the only workable sequence",
          "[policy][rollback]") {
    GameProfile profile;
    profile.power_plan = false;
    profile.process_priority = false;
    profile.high_resolution_timer = false;
    profile.disable_services = {"SysMain"};

    const PolicyEngine engine{make_policy()};
    const std::vector<Mutation> plan = engine.plan(profile);

    REQUIRE(plan.size() == 2);
    REQUIRE(plan[0].kind == MutationKind::ServiceRunState);
    REQUIRE(plan[1].kind == MutationKind::ServiceStartType);

    // Reverting walks backward, giving [restore start type, restart service].
    // The opposite order cannot work: a service still marked SERVICE_DISABLED
    // refuses to start.
    REQUIRE(plan[0].after == MutationValue{std::string{"stopped"}});
    REQUIRE(plan[1].after == MutationValue{std::uint32_t{4}});  // SERVICE_DISABLED
}

TEST_CASE("per-adapter tweaks are excluded from the plan", "[policy]") {
    GameProfile profile;
    profile.registry_tweaks = true;

    const PolicyEngine engine{make_policy()};
    const std::vector<Mutation> plan = engine.plan(profile);

    // Writing "{adapter_guid}" literally would create a bogus registry key.
    // Expansion is the platform layer's job, once it can enumerate adapters.
    const auto registry_count =
        std::count_if(plan.begin(), plan.end(), [](const Mutation& mutation) {
            return mutation.kind == MutationKind::RegistryValue;
        });
    REQUIRE(registry_count == 1);

    for (const auto& mutation : plan) {
        REQUIRE(mutation.target.find("{adapter_guid}") == std::string::npos);
    }
}

TEST_CASE("a disabled profile flag removes its mutation", "[policy]") {
    GameProfile profile;
    profile.power_plan = false;
    profile.high_resolution_timer = false;

    const PolicyEngine engine{make_policy()};
    const std::vector<Mutation> plan = engine.plan(profile);

    REQUIRE(kinds_of(plan) == std::vector<MutationKind>{MutationKind::ProcessPriority});
}

TEST_CASE("plan leaves before empty -- capture fills it", "[policy]") {
    const PolicyEngine engine{make_policy()};
    for (const auto& mutation : engine.plan(GameProfile::standard())) {
        REQUIRE(mutation.before == MutationValue{});
        REQUIRE(mutation.status == MutationStatus::Planned);
    }
}

TEST_CASE("known_game_executables is sorted and complete", "[policy]") {
    const PolicyEngine engine{make_policy()};
    REQUIRE(engine.known_game_executables() ==
            std::vector<std::string>{"cs2.exe", "valorant.exe"});
}

TEST_CASE("policy table audit accessors classify tweaks", "[policy][audit]") {
    const PolicyTable policy = make_policy();

    REQUIRE(policy.direct_registry_tweaks().size() == 1);
    REQUIRE(policy.per_adapter_tweaks().size() == 1);
    REQUIRE(policy.undocumented_tweaks().size() == 1);
    REQUIRE(policy.ineffective_tweaks().size() == 1);
    REQUIRE(policy.undocumented_tweaks()[0].value_name == "TCPNoDelay");
    REQUIRE(policy.ineffective_tweaks()[0].value_name == "SystemResponsiveness");
}
