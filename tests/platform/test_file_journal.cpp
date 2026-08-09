// Platform tier: the real journal, on a real disk.
//
// The codec is covered exhaustively in the unit tier. What can only be tested
// here is that bytes actually reach the file, that a second process can read
// what this one wrote, and that recovery works from disk contents alone.
#include <catch2/catch_test_macros.hpp>

#include <filesystem>
#include <fstream>
#include <string>

#include "zerphyx/core/services/transaction.hpp"
#include "zerphyx/platform/file_journal.hpp"

using namespace zerphyx::core;
using namespace zerphyx::platform;

namespace {

// A scratch directory under the OS temp dir, removed on scope exit. The
// platform tier never touches the real %ProgramData% journal -- a test run
// must not be able to delete a live session's rollback data.
class ScratchDir {
public:
    ScratchDir() {
        static int counter = 0;
        path_ = std::filesystem::temp_directory_path() /
                ("zerphyx-test-" + std::to_string(++counter) + "-" +
                 std::to_string(std::filesystem::hash_value(
                     std::filesystem::temp_directory_path())));
        std::filesystem::create_directories(path_);
    }

    ~ScratchDir() {
        std::error_code ec;
        std::filesystem::remove_all(path_, ec);
    }

    ScratchDir(const ScratchDir&) = delete;
    ScratchDir& operator=(const ScratchDir&) = delete;
    ScratchDir(ScratchDir&&) = delete;
    ScratchDir& operator=(ScratchDir&&) = delete;

    [[nodiscard]] const std::filesystem::path& path() const noexcept { return path_; }

private:
    std::filesystem::path path_;
};

[[nodiscard]] Mutation make_mutation(std::string target, MutationValue before,
                                     MutationValue after, bool existed) {
    Mutation mutation;
    mutation.kind = MutationKind::RegistryValue;
    mutation.target = std::move(target);
    mutation.before = std::move(before);
    mutation.after = std::move(after);
    mutation.existed_before = existed;
    mutation.status = MutationStatus::Captured;
    return mutation;
}

[[nodiscard]] std::vector<Mutation> sample_plan() {
    return {make_mutation("reg:existing", std::uint32_t{20}, std::uint32_t{0}, true),
            make_mutation("reg:absent", MutationValue{}, std::uint32_t{1}, false)};
}

}  // namespace

TEST_CASE("a journal is written to disk and reread", "[platform][journal]") {
    ScratchDir scratch;
    std::filesystem::path written;

    {
        FileJournal journal{scratch.path()};
        REQUIRE(journal.begin("session-disk-1", "standard").success());
        written = journal.current_path();
        REQUIRE(journal.append_all(sample_plan()).success());
        REQUIRE(journal.mark(0, MutationStatus::Applied).success());
        REQUIRE(journal.commit(SessionStatus::Committed).success());
    }

    REQUIRE(std::filesystem::exists(written));
    REQUIRE(std::filesystem::file_size(written) > 0);

    // Reopened by a *different* journal instance holding no in-memory state --
    // exactly the situation a service restart faces.
    FileJournal reader{scratch.path()};
    const auto incomplete = reader.load_incomplete();
    REQUIRE(incomplete.empty());  // it was committed
}

TEST_CASE("an uncommitted journal is found as incomplete", "[platform][journal]") {
    ScratchDir scratch;

    {
        FileJournal journal{scratch.path()};
        REQUIRE(journal.begin("session-crash-1", "standard").success());
        REQUIRE(journal.append_all(sample_plan()).success());
        REQUIRE(journal.mark(0, MutationStatus::Applied).success());
        // No commit: simulates the process dying here.
    }

    FileJournal reader{scratch.path()};
    const auto incomplete = reader.load_incomplete();

    REQUIRE(incomplete.size() == 1);
    REQUIRE(incomplete[0].id == "session-crash-1");
    REQUIRE(incomplete[0].status == SessionStatus::Crashed);
    REQUIRE(incomplete[0].mutations.size() == 2);

    // The pre-state survived the process, which is the entire point.
    REQUIRE(incomplete[0].mutations[0].before == MutationValue{std::uint32_t{20}});
    REQUIRE(incomplete[0].mutations[0].status == MutationStatus::Applied);
    REQUIRE(incomplete[0].applied_count() == 1);

    // And the absent-vs-zero distinction rollback depends on.
    REQUIRE_FALSE(incomplete[0].mutations[1].existed_before);
}

TEST_CASE("a torn tail still yields the records before it", "[platform][journal][crash]") {
    ScratchDir scratch;
    std::filesystem::path path;

    {
        FileJournal journal{scratch.path()};
        REQUIRE(journal.begin("session-torn", "standard").success());
        path = journal.current_path();
        REQUIRE(journal.append_all(sample_plan()).success());
        REQUIRE(journal.mark(0, MutationStatus::Applied).success());
    }

    // Chop the last few bytes, as a power loss mid-write would.
    const auto size = std::filesystem::file_size(path);
    std::filesystem::resize_file(path, size - 3);

    FileJournal reader{scratch.path()};
    const auto incomplete = reader.load_incomplete();

    REQUIRE(incomplete.size() == 1);
    // The mutations were durable before the mark that got torn.
    REQUIRE(incomplete[0].mutations.size() == 2);
}

TEST_CASE("begin refuses to overwrite an existing journal", "[platform][journal]") {
    ScratchDir scratch;

    FileJournal first{scratch.path()};
    REQUIRE(first.begin("duplicate-id", "standard").success());
    REQUIRE(first.append_all(sample_plan()).success());

    // Truncating this file would destroy the pre-state of a session that may
    // still need rollback, so CREATE_NEW must fail rather than clobber.
    FileJournal second{scratch.path()};
    const ActionResult result = second.begin("duplicate-id", "standard");
    REQUIRE_FALSE(result.success());
}

TEST_CASE("a session id cannot escape the journal directory",
          "[platform][journal][security]") {
    ScratchDir scratch;
    FileJournal journal{scratch.path()};

    REQUIRE(journal.begin("../../evil", "standard").success());
    const auto path = journal.current_path();

    // The file must land inside the journal directory, not two levels up.
    REQUIRE(path.parent_path() == scratch.path());
    REQUIRE(path.filename().string().find("..") == std::string::npos);
}

TEST_CASE("a crashed journal can be reopened and closed", "[platform][journal][crash]") {
    ScratchDir scratch;

    {
        FileJournal journal{scratch.path()};
        REQUIRE(journal.begin("session-resume", "standard").success());
        REQUIRE(journal.append_all(sample_plan()).success());
        REQUIRE(journal.mark(0, MutationStatus::Applied).success());
    }

    // A fresh object, as a restarted service would have: no handle, no state.
    FileJournal restarted{scratch.path()};
    REQUIRE(restarted.load_incomplete().size() == 1);

    REQUIRE(restarted.resume("session-resume").success());
    REQUIRE(restarted.mark(0, MutationStatus::Reverted).success());
    REQUIRE(restarted.commit(SessionStatus::Recovered).success());

    // Convergence: the whole point. A third start must find nothing left to do.
    FileJournal next_start{scratch.path()};
    REQUIRE(next_start.load_incomplete().empty());
}

TEST_CASE("resume discards a torn tail before appending",
          "[platform][journal][crash]") {
    ScratchDir scratch;
    std::filesystem::path path;

    {
        FileJournal journal{scratch.path()};
        REQUIRE(journal.begin("session-torn-resume", "standard").success());
        path = journal.current_path();
        REQUIRE(journal.append_all(sample_plan()).success());
        REQUIRE(journal.mark(0, MutationStatus::Applied).success());
    }

    // Cut the last mark in half, as a crash mid-write would.
    std::filesystem::resize_file(path, std::filesystem::file_size(path) - 3);

    FileJournal restarted{scratch.path()};
    REQUIRE(restarted.resume("session-torn-resume").success());
    REQUIRE(restarted.commit(SessionStatus::Recovered).success());

    // Appending after the torn bytes instead of truncating them would leave
    // the commit record behind a stop point the decoder never gets past, so
    // the session would look uncommitted forever.
    FileJournal next_start{scratch.path()};
    REQUIRE(next_start.load_incomplete().empty());
}

TEST_CASE("resume refuses a journal that is missing or already closed",
          "[platform][journal]") {
    ScratchDir scratch;

    FileJournal journal{scratch.path()};
    REQUIRE_FALSE(journal.resume("never-existed").success());

    REQUIRE(journal.begin("already-done", "standard").success());
    REQUIRE(journal.append_all(sample_plan()).success());
    REQUIRE(journal.commit(SessionStatus::Committed).success());

    // Reopening a committed session would append a second commit record to a
    // finished history.
    FileJournal reopener{scratch.path()};
    REQUIRE_FALSE(reopener.resume("already-done").success());
}

TEST_CASE("prune keeps committed journals and never deletes incomplete ones",
          "[platform][journal]") {
    ScratchDir scratch;

    for (int i = 0; i < 5; ++i) {
        FileJournal journal{scratch.path()};
        REQUIRE(journal.begin("committed-" + std::to_string(i), "standard").success());
        REQUIRE(journal.append_all(sample_plan()).success());
        REQUIRE(journal.commit(SessionStatus::Committed).success());
    }

    {
        FileJournal journal{scratch.path()};
        REQUIRE(journal.begin("still-open", "standard").success());
        REQUIRE(journal.append_all(sample_plan()).success());
        // never committed
    }

    FileJournal pruner{scratch.path()};
    const std::size_t removed = pruner.prune(2);

    REQUIRE(removed == 3);  // 5 committed, keep 2

    // The uncommitted one describes a machine that may still need rolling
    // back. Deleting it would destroy the only record of how to undo it.
    REQUIRE(std::filesystem::exists(scratch.path() / "still-open.zjl"));
    REQUIRE(pruner.load_incomplete().size() == 1);
}
