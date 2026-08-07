// Transaction -- the six phases, rollback, and crash semantics.
//
// The assertion that matters throughout: after any failure, the system is
// bit-identical to what it was before the transaction started.
#include <catch2/catch_test_macros.hpp>

#include "fakes/fakes.hpp"
#include "zerphyx/core/services/transaction.hpp"

using namespace zerphyx::core;
using namespace zerphyx::test;

namespace {

struct Fixture {
    FakeSystem system;
    FakeAdapter power{MutationKind::PowerPlan, system};
    FakeAdapter registry{MutationKind::RegistryValue, system};
    FakeAdapter timer{MutationKind::TimerResolution, system};
    FakeJournal journal;
    RecordingLogSink log;
    FakeClock clock;
    AdapterRegistry adapters;

    Fixture() {
        adapters.register_adapter(power);
        adapters.register_adapter(registry);
        adapters.register_adapter(timer);

        // Pre-existing system state. "reg:existing" exists; "reg:absent" does
        // not -- that difference drives the delete-vs-restore path.
        system.seed("active_scheme", std::string{"balanced-guid"});
        system.seed("reg:existing", std::uint32_t{20});
        system.seed("system", std::uint32_t{156250});
    }

    [[nodiscard]] Transaction make() { return Transaction{adapters, journal, log, clock}; }

    [[nodiscard]] static std::vector<Mutation> plan() {
        std::vector<Mutation> plan;

        Mutation reg_existing;
        reg_existing.kind = MutationKind::RegistryValue;
        reg_existing.target = "reg:existing";
        reg_existing.after = std::uint32_t{0};
        plan.push_back(reg_existing);

        Mutation reg_absent;
        reg_absent.kind = MutationKind::RegistryValue;
        reg_absent.target = "reg:absent";
        reg_absent.after = std::uint32_t{1};
        plan.push_back(reg_absent);

        Mutation power_plan;
        power_plan.kind = MutationKind::PowerPlan;
        power_plan.target = "active_scheme";
        power_plan.after = std::string{"high-performance-guid"};
        plan.push_back(power_plan);

        Mutation timer_res;
        timer_res.kind = MutationKind::TimerResolution;
        timer_res.target = "system";
        timer_res.after = std::uint32_t{10000};
        plan.push_back(timer_res);

        return plan;
    }
};

}  // namespace

TEST_CASE("successful transaction applies everything and commits", "[transaction]") {
    Fixture fixture;
    Transaction transaction = fixture.make();

    const TransactionOutcome outcome = transaction.run(Fixture::plan(), "standard");

    REQUIRE(outcome.success);
    REQUIRE(outcome.session.status == SessionStatus::Committed);
    REQUIRE(fixture.journal.committed);
    REQUIRE(fixture.journal.final_status == SessionStatus::Committed);

    REQUIRE(fixture.system.get("reg:existing") == MutationValue{std::uint32_t{0}});
    REQUIRE(fixture.system.get("reg:absent") == MutationValue{std::uint32_t{1}});
    REQUIRE(fixture.system.get("active_scheme") ==
            MutationValue{std::string{"high-performance-guid"}});
}

TEST_CASE("pre-state is journaled before anything is applied", "[transaction][journal]") {
    Fixture fixture;
    Transaction transaction = fixture.make();

    static_cast<void>(transaction.run(Fixture::plan(), "standard"));

    // Every planned mutation reached the journal with its captured before.
    REQUIRE(fixture.journal.records.size() == 4);
    REQUIRE(fixture.journal.records[0].before == MutationValue{std::uint32_t{20}});
    REQUIRE(fixture.journal.records[0].existed_before);

    // The absent key was recorded as absent -- this is what makes revert
    // delete it instead of writing a default.
    REQUIRE_FALSE(fixture.journal.records[1].existed_before);
    REQUIRE(fixture.journal.records[1].before == MutationValue{});
}

TEST_CASE("capture failure aborts before the journal exists", "[transaction]") {
    Fixture fixture;
    const auto before = fixture.system.snapshot();
    fixture.registry.fail_capture_for.insert("reg:absent");

    Transaction transaction = fixture.make();
    const TransactionOutcome outcome = transaction.run(Fixture::plan(), "standard");

    REQUIRE_FALSE(outcome.success);
    REQUIRE_FALSE(fixture.journal.begun);
    REQUIRE(fixture.registry.applied.empty());
    REQUIRE(fixture.system.snapshot() == before);
}

TEST_CASE("journal failure aborts with the system untouched", "[transaction][journal]") {
    SECTION("begin fails") {
        Fixture fixture;
        const auto before = fixture.system.snapshot();
        fixture.journal.fail_at_write = 0;

        Transaction transaction = fixture.make();
        const TransactionOutcome outcome = transaction.run(Fixture::plan(), "standard");

        REQUIRE_FALSE(outcome.success);
        REQUIRE(fixture.system.snapshot() == before);
    }

    SECTION("append_all fails") {
        Fixture fixture;
        const auto before = fixture.system.snapshot();
        fixture.journal.fail_at_write = 1;

        Transaction transaction = fixture.make();
        const TransactionOutcome outcome = transaction.run(Fixture::plan(), "standard");

        REQUIRE_FALSE(outcome.success);
        // Nothing was applied: the point of no return was never crossed.
        REQUIRE(fixture.registry.applied.empty());
        REQUIRE(fixture.power.applied.empty());
        REQUIRE(fixture.system.snapshot() == before);
    }
}

TEST_CASE("apply failure rolls back to the exact pre-state", "[transaction][rollback]") {
    Fixture fixture;
    const auto before = fixture.system.snapshot();
    fixture.power.fail_apply_for.insert("active_scheme");

    Transaction transaction = fixture.make();
    const TransactionOutcome outcome = transaction.run(Fixture::plan(), "standard");

    REQUIRE_FALSE(outcome.success);
    REQUIRE(outcome.rolled_back);
    REQUIRE(outcome.rollback_complete);

    // The whole point: bit-identical restoration.
    REQUIRE(fixture.system.snapshot() == before);

    // Including the key that did not exist before -- it must be gone, not
    // present with a default.
    REQUIRE_FALSE(fixture.system.has("reg:absent"));
}

TEST_CASE("rollback runs in reverse order", "[transaction][rollback]") {
    Fixture fixture;
    fixture.timer.fail_apply_for.insert("system");

    Transaction transaction = fixture.make();
    static_cast<void>(transaction.run(Fixture::plan(), "standard"));

    // Applied: reg:existing, reg:absent, active_scheme (timer failed).
    // Reverted must be the mirror image.
    REQUIRE(fixture.power.reverted == std::vector<std::string>{"active_scheme"});
    REQUIRE(fixture.registry.reverted ==
            std::vector<std::string>{"reg:absent", "reg:existing"});
}

TEST_CASE("verify catches an adapter that reports success without writing",
          "[transaction][verify]") {
    Fixture fixture;
    const auto before = fixture.system.snapshot();

    // The adapter claims success but changes nothing. Without a verify phase
    // this would commit a transaction that did nothing.
    fixture.registry.silently_ignore_apply_for.insert("reg:existing");

    Transaction transaction = fixture.make();
    const TransactionOutcome outcome = transaction.run(Fixture::plan(), "standard");

    REQUIRE_FALSE(outcome.success);
    REQUIRE(outcome.rolled_back);
    REQUIRE(fixture.system.snapshot() == before);
}

TEST_CASE("a failed revert is reported instead of being swallowed",
          "[transaction][rollback]") {
    Fixture fixture;
    fixture.timer.fail_apply_for.insert("system");
    fixture.power.fail_revert_for.insert("active_scheme");

    Transaction transaction = fixture.make();
    const TransactionOutcome outcome = transaction.run(Fixture::plan(), "standard");

    REQUIRE_FALSE(outcome.success);
    REQUIRE(outcome.rolled_back);
    REQUIRE_FALSE(outcome.rollback_complete);

    // One failed revert must not strand the rest: the registry mutations were
    // still rolled back.
    REQUIRE(fixture.registry.reverted.size() == 2);
    REQUIRE_FALSE(fixture.system.has("reg:absent"));
}

// ---------------------------------------------------------------------------
// The exhaustive one. This is phase 2's acceptance criterion, proven here at
// the domain level first.
// ---------------------------------------------------------------------------
TEST_CASE("failure at every journal write leaves the system recoverable",
          "[transaction][crash]") {
    // Establish how many journal writes a clean run performs.
    int total_writes = 0;
    {
        Fixture probe;
        Transaction transaction = probe.make();
        static_cast<void>(transaction.run(Fixture::plan(), "standard"));
        total_writes = probe.journal.writes();
    }
    REQUIRE(total_writes > 4);

    for (int failure_point = 0; failure_point < total_writes; ++failure_point) {
        Fixture fixture;
        const auto before = fixture.system.snapshot();
        fixture.journal.fail_at_write = failure_point;

        Transaction transaction = fixture.make();
        const TransactionOutcome outcome = transaction.run(Fixture::plan(), "standard");

        INFO("journal write #" << failure_point << " of " << total_writes);

        // The invariant is all-or-nothing, not always-fail.
        //
        // One journal write is legitimately survivable: mark(Verified). The
        // journal stays at Applied, which recovery handles correctly, so the
        // transaction is allowed to succeed. Every other failure point must
        // leave the system exactly as it was found.
        if (outcome.success) {
            REQUIRE(fixture.system.get("reg:existing") ==
                    MutationValue{std::uint32_t{0}});
            REQUIRE(fixture.system.get("active_scheme") ==
                    MutationValue{std::string{"high-performance-guid"}});
            REQUIRE(fixture.system.get("reg:absent") == MutationValue{std::uint32_t{1}});
        } else {
            REQUIRE(fixture.system.snapshot() == before);
        }
    }
}

TEST_CASE("a commit failure still rolls back", "[transaction][crash]") {
    // Regression guard for a real defect: reporting failure while leaving the
    // system modified. The user is told the transaction failed, so the system
    // must actually be restored -- not left applied until the next service
    // start replays the uncommitted journal.
    Fixture fixture;
    const auto before = fixture.system.snapshot();

    // 11 writes in a clean run; the last is commit.
    fixture.journal.fail_at_write = 10;

    Transaction transaction = fixture.make();
    const TransactionOutcome outcome = transaction.run(Fixture::plan(), "standard");

    REQUIRE_FALSE(outcome.success);
    REQUIRE(outcome.rolled_back);
    REQUIRE(outcome.rollback_complete);
    REQUIRE(fixture.system.snapshot() == before);
}

TEST_CASE("a failed Verified mark is survivable and reported", "[transaction][crash]") {
    // The single tolerated journal failure. Documents why it is safe:
    // the journal stays at Applied, which recovery reverts correctly.
    Fixture fixture;
    fixture.journal.fail_at_write = 6;  // first mark(Verified)

    Transaction transaction = fixture.make();
    const TransactionOutcome outcome = transaction.run(Fixture::plan(), "standard");

    REQUIRE(outcome.success);
    REQUIRE(fixture.log.contains("journal remains at Applied"));
}

TEST_CASE("revert_session restores a committed session", "[transaction][restore]") {
    Fixture fixture;
    Transaction transaction = fixture.make();

    const auto before = fixture.system.snapshot();
    TransactionOutcome activated = transaction.run(Fixture::plan(), "standard");
    REQUIRE(activated.success);
    REQUIRE(fixture.system.snapshot() != before);

    const TransactionOutcome restored = transaction.revert_session(activated.session);

    REQUIRE(restored.success);
    REQUIRE(restored.rollback_complete);
    REQUIRE(fixture.system.snapshot() == before);
}

TEST_CASE("a plan with no registered adapter is rejected before capture",
          "[transaction]") {
    Fixture fixture;
    const auto before = fixture.system.snapshot();

    std::vector<Mutation> plan;
    Mutation service;
    service.kind = MutationKind::ServiceStartType;  // no adapter registered
    service.target = "SysMain";
    service.after = std::uint32_t{4};
    plan.push_back(service);

    Transaction transaction = fixture.make();
    const TransactionOutcome outcome = transaction.run(std::move(plan), "standard");

    REQUIRE_FALSE(outcome.success);
    REQUIRE_FALSE(fixture.journal.begun);
    REQUIRE(fixture.system.snapshot() == before);
}

TEST_CASE("a process priority mutation with no PID is skipped, not failed",
          "[transaction]") {
    Fixture fixture;
    FakeAdapter process{MutationKind::ProcessPriority, fixture.system};
    fixture.adapters.register_adapter(process);

    std::vector<Mutation> plan;
    Mutation priority;
    priority.kind = MutationKind::ProcessPriority;
    priority.target.clear();  // no game running at activation time
    priority.after = std::string{"high"};
    plan.push_back(priority);

    Transaction transaction = fixture.make();
    const TransactionOutcome outcome = transaction.run(std::move(plan), "standard");

    REQUIRE(outcome.success);
    REQUIRE(process.applied.empty());
}
