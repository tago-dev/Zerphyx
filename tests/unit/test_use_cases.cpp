// Application layer -- ported from tests/unit/application/test_use_cases.py
#include <catch2/catch_test_macros.hpp>

#include "fakes/fakes.hpp"
#include "zerphyx/core/app/use_cases.hpp"

using namespace zerphyx::core;
using namespace zerphyx::test;

namespace {

struct Fixture {
    FakeSystem system;
    FakeAdapter power{MutationKind::PowerPlan, system};
    FakeAdapter priority{MutationKind::ProcessPriority, system};
    FakeAdapter timer{MutationKind::TimerResolution, system};
    FakeJournal journal;
    RecordingLogSink log;
    FakeClock clock;
    FakePrivilege privilege;
    FakeProcessQuery processes;
    AdapterRegistry adapters;
    PolicyEngine engine{PolicyTable{"hp-guid",
                                    {"WinDefend"},
                                    {"SysMain"},
                                    {},
                                    {{"Counter-Strike 2", "cs2.exe"}}}};
    SafetyValidator safety{{"WinDefend"}, {"SysMain"}, {}};

    Fixture() {
        adapters.register_adapter(power);
        adapters.register_adapter(priority);
        adapters.register_adapter(timer);
        system.seed("active_scheme", std::string{"balanced-guid"});
        system.seed("system", std::uint32_t{156250});
    }
};

}  // namespace

TEST_CASE("environment validation requires elevation", "[use_case]") {
    Fixture fixture;
    AnalyzeEnvironment environment{fixture.privilege, fixture.processes, fixture.engine};

    SECTION("elevated") {
        fixture.privilege.elevated = true;
        REQUIRE(environment.validate().success());
    }

    SECTION("not elevated") {
        fixture.privilege.elevated = false;
        const ActionResult result = environment.validate();
        REQUIRE_FALSE(result.success());
        REQUIRE(result.message().find("Administrator") != std::string::npos);
    }
}

TEST_CASE("game detection resolves the friendly name", "[use_case]") {
    Fixture fixture;
    AnalyzeEnvironment environment{fixture.privilege, fixture.processes, fixture.engine};

    SECTION("no game running") {
        const ActionResult result = environment.detect_game();
        REQUIRE(result.success());
        REQUIRE(result.message().find("No supported game") != std::string::npos);
    }

    SECTION("game running") {
        fixture.processes.detected = DetectedProcess{4321, "cs2.exe"};
        const ActionResult result = environment.detect_game();

        REQUIRE(result.success());
        REQUIRE(result.new_value().has_value());
        REQUIRE(*result.new_value() == "Counter-Strike 2");
        REQUIRE(result.message().find("4321") != std::string::npos);
    }
}

TEST_CASE("activation aborts before the journal when not elevated", "[use_case]") {
    Fixture fixture;
    fixture.privilege.elevated = false;
    const auto before = fixture.system.snapshot();

    AnalyzeEnvironment environment{fixture.privilege, fixture.processes, fixture.engine};
    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    ActivateCompetitiveMode activate{fixture.engine,      fixture.safety,
                                     transaction,         environment,
                                     fixture.processes,   fixture.log};

    const TransactionOutcome outcome = activate.execute(GameProfile::standard());

    REQUIRE_FALSE(outcome.success);
    REQUIRE_FALSE(fixture.journal.begun);
    REQUIRE(fixture.system.snapshot() == before);
}

TEST_CASE("activation aborts when safety validation fails", "[use_case]") {
    Fixture fixture;
    // A policy that marks a critical service as tunable.
    const SafetyValidator unsafe{{"WinDefend"}, {"WinDefend"}, {}};
    const auto before = fixture.system.snapshot();

    AnalyzeEnvironment environment{fixture.privilege, fixture.processes, fixture.engine};
    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    ActivateCompetitiveMode activate{fixture.engine,    unsafe,      transaction,
                                     environment,       fixture.processes, fixture.log};

    const TransactionOutcome outcome = activate.execute(GameProfile::standard());

    REQUIRE_FALSE(outcome.success);
    REQUIRE_FALSE(fixture.journal.begun);
    REQUIRE(fixture.system.snapshot() == before);
}

TEST_CASE("activation binds the priority mutation to a live PID", "[use_case]") {
    Fixture fixture;
    fixture.processes.detected = DetectedProcess{4321, "cs2.exe"};

    AnalyzeEnvironment environment{fixture.privilege, fixture.processes, fixture.engine};
    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    ActivateCompetitiveMode activate{fixture.engine,      fixture.safety,
                                     transaction,         environment,
                                     fixture.processes,   fixture.log};

    const TransactionOutcome outcome = activate.execute(GameProfile::standard());

    REQUIRE(outcome.success);
    REQUIRE(fixture.priority.applied == std::vector<std::string>{"4321"});
}

TEST_CASE("activation with no game running skips priority but still succeeds",
          "[use_case]") {
    Fixture fixture;

    AnalyzeEnvironment environment{fixture.privilege, fixture.processes, fixture.engine};
    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    ActivateCompetitiveMode activate{fixture.engine,      fixture.safety,
                                     transaction,         environment,
                                     fixture.processes,   fixture.log};

    const TransactionOutcome outcome = activate.execute(GameProfile::standard());

    REQUIRE(outcome.success);
    REQUIRE(fixture.priority.applied.empty());
    REQUIRE(fixture.power.applied == std::vector<std::string>{"active_scheme"});
}

TEST_CASE("restoring a session with nothing applied is a no-op", "[use_case]") {
    Fixture fixture;
    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    RestoreSystem restore{transaction, fixture.log};

    OptimizationSession session;
    session.id = "empty";

    const TransactionOutcome outcome = restore.execute(session);

    REQUIRE(outcome.success);
    REQUIRE(outcome.results.back().new_value().has_value());
    REQUIRE(*outcome.results.back().new_value() == "noop");
}

TEST_CASE("activate then restore returns the system to its starting state",
          "[use_case][roundtrip]") {
    Fixture fixture;
    const auto before = fixture.system.snapshot();

    AnalyzeEnvironment environment{fixture.privilege, fixture.processes, fixture.engine};
    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    ActivateCompetitiveMode activate{fixture.engine,      fixture.safety,
                                     transaction,         environment,
                                     fixture.processes,   fixture.log};
    RestoreSystem restore{transaction, fixture.log};

    const TransactionOutcome activated = activate.execute(GameProfile::standard());
    REQUIRE(activated.success);
    REQUIRE(fixture.system.snapshot() != before);

    const TransactionOutcome restored = restore.execute(activated.session);

    REQUIRE(restored.success);
    REQUIRE(fixture.system.snapshot() == before);
}
