// RecoveryManager -- what the write-ahead journal was built for.
#include <catch2/catch_test_macros.hpp>

#include "fakes/fakes.hpp"
#include "zerphyx/core/app/recovery_manager.hpp"

using namespace zerphyx::core;
using namespace zerphyx::test;

namespace {

struct Fixture {
    FakeSystem system;
    FakeAdapter power{MutationKind::PowerPlan, system};
    FakeAdapter registry{MutationKind::RegistryValue, system};
    FakeJournal journal;
    RecordingLogSink log;
    FakeClock clock;
    AdapterRegistry adapters;

    Fixture() {
        adapters.register_adapter(power);
        adapters.register_adapter(registry);
    }

    // A session as recovery would find it: mutations recorded with their
    // captured pre-state, some marked Applied, no commit record.
    [[nodiscard]] static OptimizationSession crashed_session() {
        OptimizationSession session;
        session.id = "crashed-1";
        session.status = SessionStatus::Crashed;

        Mutation power_plan;
        power_plan.kind = MutationKind::PowerPlan;
        power_plan.target = "active_scheme";
        power_plan.before = std::string{"balanced-guid"};
        power_plan.after = std::string{"high-performance-guid"};
        power_plan.existed_before = true;
        power_plan.status = MutationStatus::Applied;
        session.mutations.push_back(power_plan);

        Mutation reg;
        reg.kind = MutationKind::RegistryValue;
        reg.target = "reg:absent";
        reg.before = MutationValue{};
        reg.after = std::uint32_t{1};
        reg.existed_before = false;
        reg.status = MutationStatus::Applied;
        session.mutations.push_back(reg);

        return session;
    }
};

}  // namespace

TEST_CASE("no incomplete sessions is a clean no-op", "[recovery]") {
    Fixture fixture;
    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    RecoveryManager manager{fixture.journal, transaction, fixture.log};

    const RecoveryReport report = manager.recover_if_needed();

    REQUIRE(report.clean());
    REQUIRE_FALSE(report.anything_to_do());
    REQUIRE(report.sessions_recovered == 0);
}

TEST_CASE("a crashed session is rolled back from the journal alone", "[recovery]") {
    Fixture fixture;

    // The state the crashed process left behind.
    fixture.system.seed("active_scheme", std::string{"high-performance-guid"});
    fixture.system.seed("reg:absent", std::uint32_t{1});

    fixture.journal.incomplete.push_back(Fixture::crashed_session());

    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    RecoveryManager manager{fixture.journal, transaction, fixture.log};

    const RecoveryReport report = manager.recover_if_needed();

    REQUIRE(report.clean());
    REQUIRE(report.sessions_found == 1);
    REQUIRE(report.sessions_recovered == 1);

    // Restored purely from journal contents -- no adapter held any in-memory
    // state, because a fresh process would not have any. This is the exact
    // scenario v1 could not handle.
    REQUIRE(fixture.system.get("active_scheme") ==
            MutationValue{std::string{"balanced-guid"}});
    REQUIRE_FALSE(fixture.system.has("reg:absent"));
}

// Recovery reverts a Captured mutation too, and that is not wasted work --
// it is the only correct thing to do. The journal records a status AFTER the
// change it describes, so "Captured" means "not applied, OR applied and the
// mark never reached the disk". Those two are indistinguishable from the
// journal alone.
//
// Reverting the first costs nothing: `before` was read from the live system
// and nothing has touched it since, so writing it back is a no-op. Skipping
// the second leaves the machine permanently modified with no record of it.
TEST_CASE("a session that crashed before applying anything is reverted harmlessly",
          "[recovery]") {
    Fixture fixture;

    // The live machine still holds the pre-state, because nothing was applied.
    fixture.system.seed("active_scheme", std::string{"balanced-guid"});
    const auto before = fixture.system.snapshot();

    OptimizationSession session = Fixture::crashed_session();
    for (auto& mutation : session.mutations) {
        mutation.status = MutationStatus::Captured;  // journaled, never applied
    }
    fixture.journal.incomplete.push_back(session);

    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    RecoveryManager manager{fixture.journal, transaction, fixture.log};

    const RecoveryReport report = manager.recover_if_needed();

    REQUIRE(report.clean());
    REQUIRE(report.sessions_recovered == 1);

    // It did revert them -- pessimism is the point.
    REQUIRE(fixture.power.reverted == std::vector<std::string>{"active_scheme"});

    // And it changed nothing, which is why the pessimism is free.
    REQUIRE(fixture.system.snapshot() == before);
}

TEST_CASE("a partially applied session reverts everything that could be live",
          "[recovery]") {
    Fixture fixture;
    fixture.system.seed("active_scheme", std::string{"high-performance-guid"});

    OptimizationSession session = Fixture::crashed_session();
    session.mutations[1].status = MutationStatus::Captured;  // not marked applied
    fixture.journal.incomplete.push_back(session);

    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    RecoveryManager manager{fixture.journal, transaction, fixture.log};

    const RecoveryReport report = manager.recover_if_needed();

    REQUIRE(report.clean());

    // Reverse order, and the Captured one is included: it may have landed on
    // the machine with its mark lost to the crash.
    REQUIRE(fixture.registry.reverted == std::vector<std::string>{"reg:absent"});
    REQUIRE(fixture.power.reverted == std::vector<std::string>{"active_scheme"});

    REQUIRE(fixture.system.get("active_scheme") ==
            MutationValue{std::string{"balanced-guid"}});
    REQUIRE_FALSE(fixture.system.has("reg:absent"));
}

TEST_CASE("a failed recovery is reported, not hidden", "[recovery]") {
    Fixture fixture;
    fixture.system.seed("active_scheme", std::string{"high-performance-guid"});
    fixture.power.fail_revert_for.insert("active_scheme");
    fixture.journal.incomplete.push_back(Fixture::crashed_session());

    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    RecoveryManager manager{fixture.journal, transaction, fixture.log};

    const RecoveryReport report = manager.recover_if_needed();

    REQUIRE_FALSE(report.clean());
    REQUIRE(report.sessions_failed == 1);

    bool manual_verification_requested = false;
    for (const auto& result : report.results) {
        if (result.message().find("Manual verification") != std::string::npos) {
            manual_verification_requested = true;
        }
    }
    REQUIRE(manual_verification_requested);
}

// The journal a crashed session left behind was written by a process that no
// longer exists, so the journal object doing the recovery holds no handle for
// it. If recovery does not reopen the file first, every write it makes fails:
// the session never gets a commit record, the next start finds it incomplete
// again, and it is reverted once more on every boot -- overwriting whatever
// the user has set by hand since.
TEST_CASE("a recovered session is reopened and closed so it is not replayed",
          "[recovery]") {
    Fixture fixture;
    fixture.system.seed("active_scheme", std::string{"high-performance-guid"});
    fixture.system.seed("reg:absent", std::uint32_t{1});
    fixture.journal.incomplete.push_back(Fixture::crashed_session());

    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    RecoveryManager manager{fixture.journal, transaction, fixture.log};

    const RecoveryReport report = manager.recover_if_needed();

    REQUIRE(report.clean());
    REQUIRE(fixture.journal.resumed == std::vector<std::string>{"crashed-1"});
    REQUIRE(fixture.journal.committed);
}

TEST_CASE("a session that crashed before applying anything is still closed",
          "[recovery]") {
    Fixture fixture;

    OptimizationSession session = Fixture::crashed_session();
    for (auto& mutation : session.mutations) {
        mutation.status = MutationStatus::Captured;
    }
    fixture.journal.incomplete.push_back(session);

    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    RecoveryManager manager{fixture.journal, transaction, fixture.log};

    const RecoveryReport report = manager.recover_if_needed();

    REQUIRE(report.clean());

    // Nothing to undo, but the journal still has to be closed -- otherwise
    // this session is rediscovered as incomplete on every single start.
    REQUIRE(fixture.journal.resumed == std::vector<std::string>{"crashed-1"});
    REQUIRE(fixture.journal.committed);
}

TEST_CASE("a journal that cannot be reopened fails loudly instead of pretending",
          "[recovery]") {
    Fixture fixture;
    fixture.system.seed("active_scheme", std::string{"high-performance-guid"});
    fixture.journal.incomplete.push_back(Fixture::crashed_session());
    fixture.journal.fail_resume_for.insert("crashed-1");

    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    RecoveryManager manager{fixture.journal, transaction, fixture.log};

    const RecoveryReport report = manager.recover_if_needed();

    REQUIRE_FALSE(report.clean());
    REQUIRE(report.sessions_failed == 1);
    REQUIRE(report.sessions_recovered == 0);

    // Crucially: nothing was reverted. Rolling back without being able to
    // record that we did would leave the journal claiming the mutations are
    // still applied, so the next start would revert them a second time.
    REQUIRE(fixture.power.reverted.empty());
    REQUIRE(fixture.system.get("active_scheme") ==
            MutationValue{std::string{"high-performance-guid"}});
}

TEST_CASE("multiple crashed sessions are all processed", "[recovery]") {
    Fixture fixture;
    fixture.system.seed("active_scheme", std::string{"high-performance-guid"});
    fixture.system.seed("reg:absent", std::uint32_t{1});

    fixture.journal.incomplete.push_back(Fixture::crashed_session());

    OptimizationSession second = Fixture::crashed_session();
    second.id = "crashed-2";
    for (auto& mutation : second.mutations) {
        mutation.status = MutationStatus::Captured;
    }
    fixture.journal.incomplete.push_back(second);

    Transaction transaction{fixture.adapters, fixture.journal, fixture.log, fixture.clock};
    RecoveryManager manager{fixture.journal, transaction, fixture.log};

    const RecoveryReport report = manager.recover_if_needed();

    REQUIRE(report.sessions_found == 2);
    REQUIRE(report.sessions_recovered == 2);
    REQUIRE(report.clean());
}
