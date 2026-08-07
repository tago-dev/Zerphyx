// Platform tier: the adapters against real Win32.
//
// Constraint that shapes every test here: this suite must not leave the
// developer's machine changed.
//
//  * Registry tests write only under HKCU\Software\ZerphyxTest, which needs
//    no admin and is deleted afterwards. They never touch the HKLM keys the
//    real policy targets.
//  * The power test re-applies the scheme that is already active, so it
//    exercises the full path with zero net change. Switching the machine to
//    High Performance and back would leave it wrong if the test crashed
//    in between.
//  * The timer test releases what it takes.
#include <catch2/catch_test_macros.hpp>

#include "zerphyx/platform/power_adapter.hpp"
#include "zerphyx/platform/process_adapter.hpp"
#include "zerphyx/platform/registry_adapter.hpp"
#include "zerphyx/platform/timer_adapter.hpp"

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>

using namespace zerphyx::core;
using namespace zerphyx::platform;

namespace {

constexpr const char* kTestKey = "HKEY_CURRENT_USER\\Software\\ZerphyxTest";

// Removes the scratch key so a failed run cannot leak state into the next.
struct RegistryScratch {
    RegistryScratch() { clean(); }
    ~RegistryScratch() { clean(); }

    RegistryScratch(const RegistryScratch&) = delete;
    RegistryScratch& operator=(const RegistryScratch&) = delete;
    RegistryScratch(RegistryScratch&&) = delete;
    RegistryScratch& operator=(RegistryScratch&&) = delete;

    static void clean() {
        RegDeleteTreeW(HKEY_CURRENT_USER, L"Software\\ZerphyxTest");
    }
};

[[nodiscard]] Mutation registry_mutation(const std::string& value_name,
                                         MutationValue after) {
    Mutation mutation;
    mutation.kind = MutationKind::RegistryValue;
    mutation.target = std::string{kTestKey} + "|" + value_name;
    mutation.after = std::move(after);
    return mutation;
}

}  // namespace

//------------------------------------------------------------------------------
// Target parsing
//------------------------------------------------------------------------------
TEST_CASE("registry targets parse into hive, key and value", "[platform][registry]") {
    const RegistryTarget parsed = parse_registry_target(
        "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows|SomeValue");

    REQUIRE(parsed.valid);
    REQUIRE(parsed.hive == "HKEY_LOCAL_MACHINE");
    REQUIRE(parsed.sub_key == "SOFTWARE\\Microsoft\\Windows");
    REQUIRE(parsed.value_name == "SomeValue");
}

TEST_CASE("a value name containing a backslash survives parsing",
          "[platform][registry]") {
    // Splitting on the last backslash instead of the pipe would corrupt this
    // into a write against the wrong key.
    const RegistryTarget parsed =
        parse_registry_target("HKEY_CURRENT_USER\\Software\\App|Odd\\Name");

    REQUIRE(parsed.valid);
    REQUIRE(parsed.sub_key == "Software\\App");
    REQUIRE(parsed.value_name == "Odd\\Name");
}

TEST_CASE("malformed registry targets are rejected", "[platform][registry]") {
    REQUIRE_FALSE(parse_registry_target("no pipe here").valid);
    REQUIRE_FALSE(parse_registry_target("HKEY_LOCAL_MACHINE|OnlyValue").valid);
    REQUIRE_FALSE(parse_registry_target("BOGUS_HIVE\\Key|Value").valid);
    REQUIRE_FALSE(parse_registry_target("|Value").valid);
    REQUIRE_FALSE(parse_registry_target("HKLM\\Key|").valid);
}

//------------------------------------------------------------------------------
// Registry adapter -- the absent/present distinction
//------------------------------------------------------------------------------
TEST_CASE("reverting a value that did not exist deletes it",
          "[platform][registry][rollback]") {
    RegistryScratch scratch;
    RegistryAdapter adapter;

    Mutation mutation = registry_mutation("FreshValue", std::uint32_t{42});

    REQUIRE(adapter.capture(mutation).success());
    REQUIRE_FALSE(mutation.existed_before);
    REQUIRE(mutation.before == MutationValue{});

    REQUIRE(adapter.apply(mutation).success());
    REQUIRE(adapter.verify(mutation).success());

    REQUIRE(adapter.revert(mutation).success());

    // Must be gone, not present with a default. A leftover zero would look
    // like a successful rollback while leaving the machine modified.
    Mutation recheck = registry_mutation("FreshValue", std::uint32_t{0});
    REQUIRE(adapter.capture(recheck).success());
    REQUIRE_FALSE(recheck.existed_before);
}

TEST_CASE("reverting a value that existed restores the original",
          "[platform][registry][rollback]") {
    RegistryScratch scratch;
    RegistryAdapter adapter;

    // Seed a pre-existing value.
    Mutation seed = registry_mutation("Existing", std::uint32_t{20});
    REQUIRE(adapter.capture(seed).success());
    REQUIRE(adapter.apply(seed).success());

    Mutation mutation = registry_mutation("Existing", std::uint32_t{0});
    REQUIRE(adapter.capture(mutation).success());
    REQUIRE(mutation.existed_before);
    REQUIRE(mutation.before == MutationValue{std::uint32_t{20}});

    REQUIRE(adapter.apply(mutation).success());
    REQUIRE(adapter.verify(mutation).success());
    REQUIRE(adapter.revert(mutation).success());

    Mutation recheck = registry_mutation("Existing", std::uint32_t{0});
    REQUIRE(adapter.capture(recheck).success());
    REQUIRE(recheck.existed_before);
    REQUIRE(recheck.before == MutationValue{std::uint32_t{20}});
}

TEST_CASE("string values round-trip", "[platform][registry]") {
    RegistryScratch scratch;
    RegistryAdapter adapter;

    Mutation mutation = registry_mutation("Category", std::string{"High"});
    REQUIRE(adapter.capture(mutation).success());
    REQUIRE(adapter.apply(mutation).success());
    REQUIRE(adapter.verify(mutation).success());

    Mutation recheck = registry_mutation("Category", std::string{"High"});
    REQUIRE(adapter.capture(recheck).success());
    REQUIRE(recheck.before == MutationValue{std::string{"High"}});
}

TEST_CASE("verify catches a value changed behind our back",
          "[platform][registry][verify]") {
    RegistryScratch scratch;
    RegistryAdapter adapter;

    Mutation mutation = registry_mutation("Watched", std::uint32_t{1});
    REQUIRE(adapter.capture(mutation).success());
    REQUIRE(adapter.apply(mutation).success());

    // Something else overwrites it -- Group Policy, another tool, a user.
    Mutation interference = registry_mutation("Watched", std::uint32_t{999});
    REQUIRE(adapter.apply(interference).success());

    REQUIRE_FALSE(adapter.verify(mutation).success());
}

TEST_CASE("a malformed target fails instead of writing somewhere else",
          "[platform][registry][safety]") {
    RegistryAdapter adapter;

    Mutation mutation;
    mutation.kind = MutationKind::RegistryValue;
    mutation.target = "not a valid target";
    mutation.after = std::uint32_t{1};

    REQUIRE_FALSE(adapter.capture(mutation).success());
    REQUIRE_FALSE(adapter.apply(mutation).success());
    REQUIRE_FALSE(adapter.revert(mutation).success());
}

//------------------------------------------------------------------------------
// Power adapter -- exercised with zero net change
//------------------------------------------------------------------------------
TEST_CASE("the active power scheme can be read", "[platform][power]") {
    const std::string active = PowerAdapter::active_scheme_guid();

    REQUIRE_FALSE(active.empty());
    REQUIRE(active.size() == 36);
    REQUIRE(active[8] == '-');
    REQUIRE(active[23] == '-');
}

TEST_CASE("capture, apply and verify against the already-active scheme",
          "[platform][power]") {
    PowerAdapter adapter;
    const std::string active = PowerAdapter::active_scheme_guid();
    REQUIRE_FALSE(active.empty());

    // Re-applying the current scheme exercises the full path and leaves the
    // machine exactly as it was found.
    Mutation mutation;
    mutation.kind = MutationKind::PowerPlan;
    mutation.target = "active_scheme";
    mutation.after = active;

    REQUIRE(adapter.capture(mutation).success());
    REQUIRE(mutation.existed_before);
    REQUIRE(mutation.before == MutationValue{active});

    REQUIRE(adapter.apply(mutation).success());
    REQUIRE(adapter.verify(mutation).success());
    REQUIRE(PowerAdapter::active_scheme_guid() == active);
}

TEST_CASE("a malformed GUID is refused", "[platform][power]") {
    REQUIRE_FALSE(PowerAdapter::set_active_scheme("not-a-guid"));
    REQUIRE_FALSE(PowerAdapter::set_active_scheme(""));
    REQUIRE_FALSE(PowerAdapter::set_active_scheme("8c5e7fda-e8bf-4a96-9a85"));  // short
    REQUIRE_FALSE(
        PowerAdapter::set_active_scheme("zzzzzzzz-e8bf-4a96-9a85-a6e23a8c635c"));  // hex
}

TEST_CASE("revert with no captured scheme fails rather than lying",
          "[platform][power][rollback]") {
    PowerAdapter adapter;

    Mutation mutation;
    mutation.kind = MutationKind::PowerPlan;
    mutation.target = "active_scheme";
    // before deliberately left absent

    // Reporting success here would hide that the machine is still on the
    // applied scheme.
    REQUIRE_FALSE(adapter.revert(mutation).success());
}

//------------------------------------------------------------------------------
// Timer adapter
//------------------------------------------------------------------------------
TEST_CASE("the timer period is taken and released", "[platform][timer]") {
    TimerAdapter adapter;

    Mutation mutation;
    mutation.kind = MutationKind::TimerResolution;
    mutation.target = "system";
    mutation.after = std::uint32_t{10000};  // 1 ms in 100 ns units

    REQUIRE(adapter.capture(mutation).success());
    // Nothing held at start, so revert means release rather than restore.
    REQUIRE_FALSE(mutation.existed_before);

    REQUIRE(adapter.apply(mutation).success());
    REQUIRE(adapter.verify(mutation).success());
    REQUIRE(adapter.revert(mutation).success());

    // Releasing twice must not fail: after a crash the OS has already
    // reclaimed the period, and recovery will call revert anyway.
    REQUIRE(adapter.revert(mutation).success());
}

TEST_CASE("a period below the device minimum is refused", "[platform][timer]") {
    TimerAdapter adapter;
    const std::uint32_t minimum = TimerAdapter::minimum_period_ms();
    REQUIRE(minimum > 0);

    Mutation mutation;
    mutation.kind = MutationKind::TimerResolution;
    mutation.target = "system";
    mutation.after = std::uint32_t{0};  // rounds to 1 ms

    // On a device whose minimum is 1 ms this is accepted; the assertion that
    // matters is that it never silently succeeds with an impossible period.
    const ActionResult result = adapter.apply(mutation);
    if (minimum > 1) {
        REQUIRE_FALSE(result.success());
    } else {
        REQUIRE(result.success());
        REQUIRE(adapter.revert(mutation).success());
    }
}

//------------------------------------------------------------------------------
// Process query
//------------------------------------------------------------------------------
TEST_CASE("this process is detected as alive", "[platform][process]") {
    ProcessQuery query;

    REQUIRE(query.is_process_alive(GetCurrentProcessId()));

    // PID 0 is the System Idle Process and cannot be opened for query.
    REQUIRE_FALSE(query.is_process_alive(0xFFFFFFFCU));
}

TEST_CASE("the running test executable is found by name", "[platform][process]") {
    ProcessQuery query;

    const auto found = query.find_game_process({"zerphyx-platform-tests.exe"});
    REQUIRE(found.has_value());
    REQUIRE(found->pid == GetCurrentProcessId());
}

TEST_CASE("an unknown executable is not detected", "[platform][process]") {
    ProcessQuery query;
    REQUIRE_FALSE(query.find_game_process({"definitely-not-running-xyz.exe"}).has_value());
    REQUIRE_FALSE(query.find_game_process({}).has_value());
}

TEST_CASE("this process's priority can be captured and restored",
          "[platform][process][rollback]") {
    ProcessAdapter adapter;

    Mutation mutation;
    mutation.kind = MutationKind::ProcessPriority;
    mutation.target = std::to_string(GetCurrentProcessId());
    mutation.after = std::string{"above_normal"};

    REQUIRE(adapter.capture(mutation).success());
    REQUIRE(mutation.existed_before);

    REQUIRE(adapter.apply(mutation).success());
    REQUIRE(adapter.verify(mutation).success());

    REQUIRE(adapter.revert(mutation).success());
    REQUIRE(GetPriorityClass(GetCurrentProcess()) ==
            std::get<std::uint32_t>(mutation.before));
}

TEST_CASE("realtime priority is not reachable through the adapter",
          "[platform][process][safety]") {
    ProcessAdapter adapter;

    Mutation mutation;
    mutation.kind = MutationKind::ProcessPriority;
    mutation.target = std::to_string(GetCurrentProcessId());
    mutation.after = std::string{"realtime"};

    // A realtime game process can starve kernel threads and freeze the
    // machine. It must not be expressible.
    REQUIRE_FALSE(adapter.apply(mutation).success());
}

TEST_CASE("an invalid PID fails cleanly", "[platform][process]") {
    ProcessAdapter adapter;

    Mutation mutation;
    mutation.kind = MutationKind::ProcessPriority;
    mutation.target = "not-a-number";
    mutation.after = std::string{"high"};

    REQUIRE_FALSE(adapter.capture(mutation).success());
    REQUIRE_FALSE(adapter.apply(mutation).success());
}
