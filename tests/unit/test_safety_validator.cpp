// SafetyValidator -- ported from tests/unit/domain/services/test_safety_validator.py
#include <catch2/catch_test_macros.hpp>

#include "zerphyx/core/services/safety_validator.hpp"

using namespace zerphyx::core;

namespace {

[[nodiscard]] RegistryTweak tweak(std::string sub_key, std::string value_name) {
    RegistryTweak t;
    t.hive = "HKEY_LOCAL_MACHINE";
    t.sub_key = std::move(sub_key);
    t.value_name = std::move(value_name);
    t.value = std::uint32_t{1};
    return t;
}

}  // namespace

TEST_CASE("a critical service marked tunable is rejected", "[safety]") {
    const SafetyValidator validator{{"WinDefend"}, {"WinDefend", "SysMain"}, {}};
    const ActionResult result = validator.validate();

    REQUIRE_FALSE(result.success());
    REQUIRE(result.message().find("WinDefend") != std::string::npos);
}

TEST_CASE("critical service matching is case-insensitive", "[safety]") {
    const SafetyValidator validator{{"windefend"}, {"WINDEFEND"}, {}};
    REQUIRE_FALSE(validator.validate().success());
}

TEST_CASE("non-critical services are accepted", "[safety]") {
    const SafetyValidator validator{{"WinDefend"}, {"SysMain", "WSearch"}, {}};
    REQUIRE(validator.validate().success());
}

TEST_CASE("registry tweaks targeting forbidden paths are rejected", "[safety]") {
    SECTION("boot configuration") {
        const SafetyValidator validator{
            {}, {}, {tweak("BCD00000000\\Objects", "AnyValue")}};
        REQUIRE_FALSE(validator.validate().success());
    }

    SECTION("Windows Defender") {
        const SafetyValidator validator{
            {}, {}, {tweak("SOFTWARE\\Policies\\Microsoft\\Windows Defender", "Disable")}};
        REQUIRE_FALSE(validator.validate().success());
    }

    SECTION("anti-cheat") {
        const SafetyValidator validator{
            {}, {}, {tweak("SYSTEM\\CurrentControlSet\\Services\\EasyAntiCheat", "Start")}};
        REQUIRE_FALSE(validator.validate().success());
    }
}

TEST_CASE("an empty policy is vacuously valid but validates nothing", "[safety]") {
    // Documents why SafetyValidator has no default constructor: this result
    // is exactly what a fail-open default would have produced in production.
    const SafetyValidator validator{{}, {}, {}};
    REQUIRE(validator.validate().success());
}

// ---------------------------------------------------------------------------
// validate_plan -- new in v2. Catches what the static table cannot show.
// ---------------------------------------------------------------------------
TEST_CASE("a planned mutation against a critical service is rejected",
          "[safety][plan]") {
    const SafetyValidator validator{{"WinDefend", "vgk"}, {}, {}};

    std::vector<Mutation> plan;
    Mutation mutation;
    mutation.kind = MutationKind::ServiceStartType;
    mutation.target = "vgk";  // Riot Vanguard, injected by a profile at runtime
    mutation.after = std::uint32_t{4};
    plan.push_back(mutation);

    const ActionResult result = validator.validate_plan(plan);

    REQUIRE_FALSE(result.success());
    REQUIRE(result.message().find("vgk") != std::string::npos);
}

TEST_CASE("stopping a critical service is rejected, not just disabling it",
          "[safety][plan]") {
    // Regression guard. When ServiceRunState was introduced, validate_plan
    // only checked ServiceStartType -- so a plan that stopped WinDefend
    // without touching its start type would have sailed through.
    const SafetyValidator validator{{"WinDefend", "vgk"}, {}, {}};

    std::vector<Mutation> plan;
    Mutation stop;
    stop.kind = MutationKind::ServiceRunState;
    stop.target = "WinDefend";
    stop.after = std::string{"stopped"};
    plan.push_back(stop);

    const ActionResult result = validator.validate_plan(plan);

    REQUIRE_FALSE(result.success());
    REQUIRE(result.message().find("WinDefend") != std::string::npos);
    REQUIRE(result.message().find("service_run_state") != std::string::npos);
}

TEST_CASE("a planned registry mutation against a forbidden path is rejected",
          "[safety][plan]") {
    const SafetyValidator validator{{}, {}, {}};

    std::vector<Mutation> plan;
    Mutation mutation;
    mutation.kind = MutationKind::RegistryValue;
    mutation.target = "HKEY_LOCAL_MACHINE\\BCD00000000\\Objects|Element";
    mutation.after = std::uint32_t{1};
    plan.push_back(mutation);

    REQUIRE_FALSE(validator.validate_plan(plan).success());
}

TEST_CASE("a benign plan passes", "[safety][plan]") {
    const SafetyValidator validator{{"WinDefend"}, {}, {}};

    std::vector<Mutation> plan;
    Mutation mutation;
    mutation.kind = MutationKind::ServiceStartType;
    mutation.target = "SysMain";
    mutation.after = std::uint32_t{4};
    plan.push_back(mutation);

    REQUIRE(validator.validate_plan(plan).success());
}

TEST_CASE("from_policy wires the table through", "[safety]") {
    const PolicyTable policy{
        "hp-guid", {"WinDefend"}, {"WinDefend"}, {}, {}};

    REQUIRE_FALSE(SafetyValidator::from_policy(policy).validate().success());
}
