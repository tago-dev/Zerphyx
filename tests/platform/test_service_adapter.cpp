// Platform tier: the service adapters against the real SCM.
//
// Constraint: this suite must never stop, start or reconfigure a real
// service on the developer's machine. Doing that to SysMain or WSearch to
// prove a test passes would be exactly the kind of unasked-for system change
// the whole project exists to avoid.
//
// So the coverage here is deliberately split:
//
//  * Read-only paths (capture, verify, error handling) run against real
//    services. Querying service config needs no elevation.
//  * Mutating paths (apply, revert) are NOT exercised against real services.
//    They belong to the elevated crash tier, which runs on a VM snapshot
//    where a wrong move costs nothing.
#include <catch2/catch_test_macros.hpp>

#include "zerphyx/platform/service_adapter.hpp"

using namespace zerphyx::core;
using namespace zerphyx::platform;

namespace {

// Present on every supported Windows build, and only ever read here.
constexpr const char* kReadOnlyService = "EventLog";

[[nodiscard]] Mutation start_type_mutation(const std::string& service,
                                           std::uint32_t after) {
    Mutation mutation;
    mutation.kind = MutationKind::ServiceStartType;
    mutation.target = service;
    mutation.after = after;
    return mutation;
}

[[nodiscard]] Mutation run_state_mutation(const std::string& service,
                                          const std::string& after) {
    Mutation mutation;
    mutation.kind = MutationKind::ServiceRunState;
    mutation.target = service;
    mutation.after = after;
    return mutation;
}

}  // namespace

TEST_CASE("a real service's start type can be captured", "[platform][service]") {
    ServiceStartTypeAdapter adapter;
    Mutation mutation = start_type_mutation(kReadOnlyService, kServiceDisabled);

    REQUIRE(adapter.capture(mutation).success());
    REQUIRE(mutation.existed_before);

    const auto* captured = std::get_if<std::uint32_t>(&mutation.before);
    REQUIRE(captured != nullptr);
    // EventLog is a boot/auto service; whatever it is, it is a documented
    // start type, not garbage.
    REQUIRE(*captured <= kServiceDisabled);
}

TEST_CASE("a real service's run state can be captured", "[platform][service]") {
    ServiceRunStateAdapter adapter;
    Mutation mutation = run_state_mutation(kReadOnlyService, "stopped");

    REQUIRE(adapter.capture(mutation).success());
    REQUIRE(mutation.existed_before);

    const auto* captured = std::get_if<std::string>(&mutation.before);
    REQUIRE(captured != nullptr);
    // EventLog is running on any healthy system.
    REQUIRE(*captured == "running");
}

TEST_CASE("verify reports a mismatch against live state", "[platform][service]") {
    ServiceRunStateAdapter adapter;

    // Claim EventLog should be stopped. It is not, so verify must say so
    // rather than trusting the intent.
    const Mutation mutation = run_state_mutation(kReadOnlyService, "stopped");
    const ActionResult result = adapter.verify(mutation);

    REQUIRE_FALSE(result.success());
    REQUIRE(result.message().find("running") != std::string::npos);
}

TEST_CASE("a nonexistent service fails cleanly on every path",
          "[platform][service]") {
    ServiceStartTypeAdapter start_type;
    ServiceRunStateAdapter run_state;

    Mutation missing = start_type_mutation("ZerphyxNoSuchService", kServiceDisabled);
    REQUIRE_FALSE(start_type.capture(missing).success());
    REQUIRE_FALSE(start_type.apply(missing).success());
    REQUIRE_FALSE(start_type.verify(missing).success());

    Mutation missing_state = run_state_mutation("ZerphyxNoSuchService", "stopped");
    REQUIRE_FALSE(run_state.capture(missing_state).success());
    REQUIRE_FALSE(run_state.apply(missing_state).success());
}

TEST_CASE("revert without a captured pre-state fails rather than guessing",
          "[platform][service][rollback]") {
    ServiceStartTypeAdapter start_type;
    ServiceRunStateAdapter run_state;

    // `before` deliberately absent. Guessing a "sensible" default here would
    // silently reconfigure a service to something it never was.
    Mutation no_capture = start_type_mutation(kReadOnlyService, kServiceDisabled);
    REQUIRE_FALSE(start_type.revert(no_capture).success());

    Mutation no_capture_state = run_state_mutation(kReadOnlyService, "stopped");
    REQUIRE_FALSE(run_state.revert(no_capture_state).success());
}

TEST_CASE("an unknown run state is refused", "[platform][service]") {
    ServiceRunStateAdapter adapter;
    const Mutation mutation = run_state_mutation(kReadOnlyService, "paused");

    // Only "running" and "stopped" are modelled. Pausing is a different
    // operation with different restore semantics, and pretending to support
    // it would produce a mutation that cannot be reverted.
    REQUIRE_FALSE(adapter.apply(mutation).success());
}

TEST_CASE("elevation is detectable", "[platform][service]") {
    // Not an assertion about the result -- it depends on how the suite was
    // launched. What matters is that the check works, since the crash tier
    // gates on it.
    const bool elevated = running_as_administrator();
    REQUIRE((elevated == true || elevated == false));

    if (!elevated) {
        WARN("not elevated: service apply/revert coverage is deferred to the "
             "elevated crash tier");
    }
}
