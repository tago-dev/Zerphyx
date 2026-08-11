// In-memory implementations of every port.
//
// These are not mocks. They are real, working implementations backed by
// std::map, with explicit failure injection. That is deliberate: a mock
// asserts on calls, a fake lets the test assert on *state* -- which is what
// actually matters for a transactional system. It is also why the unit tier
// needs no mocking framework.
//
// The failure knobs (`fail_at_record`, `fail_apply_at`, `fail_revert_for`)
// are what let crash and rollback semantics be tested exhaustively in
// milliseconds, without a VM. The VM-based crash tier in phase 2 then
// verifies the real journal against real Win32 state.
#pragma once

#include <cstdint>
#include <map>
#include <optional>
#include <set>
#include <string>
#include <vector>

#include "zerphyx/core/domain/mutation.hpp"
#include "zerphyx/core/ports/i_journal.hpp"
#include "zerphyx/core/ports/i_log_sink.hpp"
#include "zerphyx/core/ports/i_mutation_adapter.hpp"
#include "zerphyx/core/ports/i_system_query.hpp"

namespace zerphyx::test {

using namespace zerphyx::core;

// ---------------------------------------------------------------------------
// FakeSystem -- the "operating system" the adapters read and write.
// ---------------------------------------------------------------------------
class FakeSystem {
public:
    std::map<std::string, MutationValue> state;

    void seed(const std::string& target, MutationValue value) { state[target] = value; }

    [[nodiscard]] bool has(const std::string& target) const {
        return state.find(target) != state.end();
    }

    [[nodiscard]] MutationValue get(const std::string& target) const {
        const auto it = state.find(target);
        return it == state.end() ? MutationValue{} : it->second;
    }

    // Snapshot for the assertion that matters most: after a rollback, is the
    // system bit-identical to what it was before?
    [[nodiscard]] std::map<std::string, MutationValue> snapshot() const { return state; }
};

// ---------------------------------------------------------------------------
// FakeAdapter -- a working adapter for one MutationKind.
// ---------------------------------------------------------------------------
class FakeAdapter final : public IMutationAdapter {
public:
    FakeAdapter(MutationKind kind, FakeSystem& system) : kind_{kind}, system_{system} {}

    // Failure injection.
    std::set<std::string> fail_capture_for;
    std::set<std::string> fail_apply_for;
    std::set<std::string> fail_verify_for;
    std::set<std::string> fail_revert_for;

    // Simulates an adapter that reports success but does not actually write --
    // the bug class `verify()` exists to catch.
    std::set<std::string> silently_ignore_apply_for;

    std::vector<std::string> captured;
    std::vector<std::string> applied;
    std::vector<std::string> reverted;

    [[nodiscard]] MutationKind kind() const noexcept override { return kind_; }

    [[nodiscard]] ActionResult capture(Mutation& mutation) override {
        if (fail_capture_for.contains(mutation.target)) {
            return ActionResult::fail("capture", "injected capture failure");
        }
        captured.push_back(mutation.target);
        mutation.existed_before = system_.has(mutation.target);
        mutation.before = system_.get(mutation.target);
        return ActionResult::ok("capture", "captured " + mutation.target);
    }

    [[nodiscard]] ActionResult apply(const Mutation& mutation) override {
        if (fail_apply_for.contains(mutation.target)) {
            return ActionResult::fail("apply", "injected apply failure");
        }
        applied.push_back(mutation.target);
        if (!silently_ignore_apply_for.contains(mutation.target)) {
            system_.state[mutation.target] = mutation.after;
        }
        return ActionResult::ok("apply", "applied " + mutation.target);
    }

    [[nodiscard]] ActionResult verify(const Mutation& mutation) override {
        if (fail_verify_for.contains(mutation.target)) {
            return ActionResult::fail("verify", "injected verify failure");
        }
        if (system_.get(mutation.target) != mutation.after) {
            return ActionResult::fail("verify",
                                      "live state does not match intent for " +
                                          mutation.target);
        }
        return ActionResult::ok("verify", "verified " + mutation.target);
    }

    [[nodiscard]] ActionResult revert(const Mutation& mutation) override {
        if (fail_revert_for.contains(mutation.target)) {
            return ActionResult::fail("revert", "injected revert failure");
        }
        reverted.push_back(mutation.target);

        // The distinction that matters: reverting a value that did not exist
        // means removing it, not writing a default.
        if (mutation.existed_before) {
            system_.state[mutation.target] = mutation.before;
        } else {
            system_.state.erase(mutation.target);
        }
        return ActionResult::ok("revert", "reverted " + mutation.target);
    }

private:
    MutationKind kind_;
    FakeSystem& system_;
};

// ---------------------------------------------------------------------------
// FakeJournal -- durable-by-pretend, with precise failure injection.
// ---------------------------------------------------------------------------
class FakeJournal final : public IJournal {
public:
    // -1 disables. Otherwise the Nth journal write fails, where N counts
    // begin/append_all/mark/commit calls. This is how "the machine lost power
    // at exactly this instruction" gets tested.
    int fail_at_write{-1};

    bool begun{false};
    bool committed{false};
    SessionStatus final_status{SessionStatus::Active};
    std::string session_id;
    std::string profile_name;
    std::vector<Mutation> records;
    std::vector<std::pair<std::size_t, MutationStatus>> marks;
    std::vector<OptimizationSession> incomplete;

    // Session ids whose reopen should fail -- the "the crashed journal is
    // gone or unreadable" case recovery has to survive without pretending it
    // rolled anything back.
    std::set<std::string> fail_resume_for;
    std::vector<std::string> resumed;

    [[nodiscard]] int writes() const noexcept { return writes_; }

    [[nodiscard]] ActionResult begin(const std::string& id,
                                     const std::string& profile) override {
        if (should_fail()) {
            return ActionResult::fail("journal_begin", "injected journal failure");
        }
        begun = true;
        session_id = id;
        profile_name = profile;
        return ActionResult::ok("journal_begin", "journal opened");
    }

    [[nodiscard]] ActionResult append_all(const std::vector<Mutation>& mutations) override {
        if (should_fail()) {
            return ActionResult::fail("journal_append", "injected journal failure");
        }
        records = mutations;
        return ActionResult::ok("journal_append", "pre-state durable");
    }

    [[nodiscard]] ActionResult mark(std::size_t index, MutationStatus status) override {
        if (should_fail()) {
            return ActionResult::fail("journal_mark", "injected journal failure");
        }
        marks.emplace_back(index, status);
        if (index < records.size()) {
            records[index].status = status;
        }
        return ActionResult::ok("journal_mark", "marked");
    }

    [[nodiscard]] ActionResult resume(const std::string& id) override {
        if (fail_resume_for.contains(id)) {
            return ActionResult::fail("journal_resume", "injected resume failure");
        }
        resumed.push_back(id);
        session_id = id;
        begun = true;
        committed = false;
        return ActionResult::ok("journal_resume", "resumed " + id);
    }

    [[nodiscard]] ActionResult commit(SessionStatus status) override {
        if (should_fail()) {
            return ActionResult::fail("journal_commit", "injected journal failure");
        }
        committed = true;
        final_status = status;
        return ActionResult::ok("journal_commit", "committed");
    }

    [[nodiscard]] std::vector<OptimizationSession> load_incomplete() override {
        return incomplete;
    }

private:
    [[nodiscard]] bool should_fail() {
        const bool fail = (fail_at_write >= 0 && writes_ == fail_at_write);
        ++writes_;
        return fail;
    }

    int writes_{0};
};

// ---------------------------------------------------------------------------
// Remaining ports
// ---------------------------------------------------------------------------
class FakeProcessQuery final : public IProcessQuery {
public:
    std::optional<DetectedProcess> detected;
    std::set<std::uint32_t> alive;

    [[nodiscard]] std::optional<DetectedProcess> find_game_process(
        const std::vector<std::string>&) override {
        return detected;
    }

    [[nodiscard]] bool is_process_alive(std::uint32_t pid) override {
        return alive.contains(pid);
    }
};

class FakePrivilege final : public IPrivilege {
public:
    bool elevated{true};
    [[nodiscard]] bool is_elevated() override { return elevated; }
};

class FakeClock final : public IClock {
public:
    std::int64_t time{1'700'000'000};
    int session_counter{0};

    [[nodiscard]] std::int64_t now_unix() override { return time; }

    [[nodiscard]] std::string new_session_id() override {
        return "session-" + std::to_string(++session_counter);
    }
};

class RecordingLogSink final : public ILogSink {
public:
    std::vector<std::pair<LogLevel, std::string>> entries;

    void log(LogLevel level, const std::string& message) override {
        entries.emplace_back(level, message);
    }

    [[nodiscard]] bool contains(const std::string& needle) const {
        for (const auto& [level, message] : entries) {
            if (message.find(needle) != std::string::npos) {
                return true;
            }
        }
        return false;
    }
};

}  // namespace zerphyx::test
