// The gate for the whole rewrite.
//
// MIGRATION.md phase 2: "TerminateProcess on the harness at every mutation
// boundary; on restart, recovery restores state bit-identical to
// pre-transaction. Automated, every boundary, every adapter."
//
// This drives `zerphyx-crash-harness.exe`, kills it at boundary N for every N
// the transaction has, runs recovery in a fresh process, and compares the
// live machine state against what it was before.
//
// One subtlety worth stating plainly, because getting it wrong would make
// this whole file assert the opposite of the truth: "restores to
// pre-transaction state" does NOT apply once the commit record is durable. A
// committed transaction is a finished, successful optimization, and rolling
// it back on the next start would mean no optimization ever survived a
// reboot. So the expected end state is the baseline in every case except the
// one where the journal actually got its commit record -- and that is decided
// by decoding the journal on disk, not by trusting anything the harness said
// on its way out.
#include <catch2/catch_test_macros.hpp>

#include <filesystem>
#include <fstream>
#include <string>
#include <vector>

#include "zerphyx/core/services/journal_codec.hpp"

#include "scratch_state.hpp"

using namespace zerphyx;

namespace {

constexpr DWORD kCrashExitCode = 0xC0FFEEU;
constexpr const char* kSessionId = "crash-gate-session";

//------------------------------------------------------------------------------
// Child process plumbing
//------------------------------------------------------------------------------
struct RunResult {
    DWORD exit_code{0};
    std::string output;
};

[[nodiscard]] std::filesystem::path harness_path() {
    wchar_t buffer[MAX_PATH]{};
    const DWORD length = GetModuleFileNameW(nullptr, buffer, MAX_PATH);
    REQUIRE(length > 0);
    // The harness is built into the same output directory as this test binary.
    return std::filesystem::path{buffer}.parent_path() / "zerphyx-crash-harness.exe";
}

// Runs the harness to completion and captures stdout. stderr is left attached
// to the parent so a failing sweep shows the harness's own log lines in the
// ctest output rather than swallowing them.
[[nodiscard]] RunResult run_harness(const std::wstring& arguments) {
    SECURITY_ATTRIBUTES security{};
    security.nLength = sizeof(security);
    security.bInheritHandle = TRUE;

    HANDLE read_end = nullptr;
    HANDLE write_end = nullptr;
    REQUIRE(CreatePipe(&read_end, &write_end, &security, 0) != 0);
    REQUIRE(SetHandleInformation(read_end, HANDLE_FLAG_INHERIT, 0) != 0);

    STARTUPINFOW startup{};
    startup.cb = sizeof(startup);
    startup.dwFlags = STARTF_USESTDHANDLES;
    startup.hStdOutput = write_end;
    startup.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    startup.hStdInput = GetStdHandle(STD_INPUT_HANDLE);

    std::wstring command_line = L"\"" + harness_path().wstring() + L"\" " + arguments;

    PROCESS_INFORMATION process{};
    const BOOL created =
        CreateProcessW(nullptr, command_line.data(), nullptr, nullptr, TRUE, 0, nullptr,
                       nullptr, &startup, &process);
    CloseHandle(write_end);
    if (created == 0) {
        CloseHandle(read_end);
    }
    INFO("starting " << harness_path().string() << ": " << platform::last_error_text());
    REQUIRE(created != 0);

    // Drain before waiting. A child that fills the pipe buffer while the
    // parent blocks in WaitForSingleObject deadlocks both.
    RunResult result;
    char buffer[4096];
    DWORD read = 0;
    while (ReadFile(read_end, buffer, sizeof(buffer), &read, nullptr) && read > 0) {
        result.output.append(buffer, read);
    }
    CloseHandle(read_end);

    REQUIRE(WaitForSingleObject(process.hProcess, 60'000) == WAIT_OBJECT_0);
    REQUIRE(GetExitCodeProcess(process.hProcess, &result.exit_code) != 0);
    CloseHandle(process.hProcess);
    CloseHandle(process.hThread);
    return result;
}

// A long-lived process for the priority mutation to act on. It must outlive
// the crashing harness -- a priority class dies with its process, so
// targeting the short-lived harness itself would make the whole
// ProcessPriority path silently untested.
class Sleeper {
public:
    Sleeper() {
        STARTUPINFOW startup{};
        startup.cb = sizeof(startup);

        std::wstring command_line =
            L"\"" + harness_path().wstring() + L"\" --mode sleep";

        const BOOL created =
            CreateProcessW(nullptr, command_line.data(), nullptr, nullptr, FALSE,
                           CREATE_NO_WINDOW, nullptr, nullptr, &startup, &process_);
        REQUIRE(created != 0);
    }

    ~Sleeper() {
        TerminateProcess(process_.hProcess, 0);
        CloseHandle(process_.hProcess);
        CloseHandle(process_.hThread);
    }

    Sleeper(const Sleeper&) = delete;
    Sleeper& operator=(const Sleeper&) = delete;
    Sleeper(Sleeper&&) = delete;
    Sleeper& operator=(Sleeper&&) = delete;

    [[nodiscard]] unsigned long pid() const noexcept { return process_.dwProcessId; }

private:
    PROCESS_INFORMATION process_{};
};

//------------------------------------------------------------------------------
// Scratch journal directory
//------------------------------------------------------------------------------
class ScratchJournalDir {
public:
    ScratchJournalDir() {
        path_ = std::filesystem::temp_directory_path() /
                ("zerphyx-crash-" + std::to_string(GetCurrentProcessId()));
        clear();
    }

    ~ScratchJournalDir() {
        std::error_code ec;
        std::filesystem::remove_all(path_, ec);
    }

    ScratchJournalDir(const ScratchJournalDir&) = delete;
    ScratchJournalDir& operator=(const ScratchJournalDir&) = delete;
    ScratchJournalDir(ScratchJournalDir&&) = delete;
    ScratchJournalDir& operator=(ScratchJournalDir&&) = delete;

    void clear() {
        std::error_code ec;
        std::filesystem::remove_all(path_, ec);
        std::filesystem::create_directories(path_, ec);
    }

    [[nodiscard]] const std::filesystem::path& path() const noexcept { return path_; }

    // Reads the journal straight off the disk. This is how the driver decides
    // what the correct end state is, independently of anything the harness
    // reported before it died.
    [[nodiscard]] core::DecodedJournal decode_session() const {
        const std::filesystem::path file =
            path_ / (std::string{kSessionId} + std::string{".zjl"});
        std::error_code ec;
        if (!std::filesystem::exists(file, ec)) {
            return {};
        }

        std::ifstream stream{file, std::ios::binary};
        const core::Bytes bytes{std::istreambuf_iterator<char>{stream},
                                std::istreambuf_iterator<char>{}};
        return core::JournalCodec::decode(bytes);
    }

private:
    std::filesystem::path path_;
};

[[nodiscard]] std::wstring harness_args(const ScratchJournalDir& journal,
                                        unsigned long pid, const std::wstring& mode,
                                        unsigned int kill_at) {
    return L"--mode " + mode + L" --journal \"" + journal.path().wstring() +
           L"\" --session " + platform::widen(kSessionId) + L" --pid " +
           std::to_wstring(pid) + L" --kill-at " + std::to_wstring(kill_at);
}

[[nodiscard]] unsigned int parse_boundaries(const std::string& output) {
    const std::size_t position = output.find("boundaries=");
    if (position == std::string::npos) {
        return 0;
    }
    return static_cast<unsigned int>(
        std::stoul(output.substr(position + std::string{"boundaries="}.size())));
}

}  // namespace

//------------------------------------------------------------------------------
// The sweep
//------------------------------------------------------------------------------
// Deliberately a single TEST_CASE rather than one per boundary. Every
// iteration mutates the same HKCU key and the same sleeper process, so
// splitting them would let `ctest -j` run two iterations against each other's
// state and fail for reasons that have nothing to do with the code.
TEST_CASE("recovery restores the machine after a crash at every mutation boundary",
          "[crash][gate]") {
    Sleeper sleeper;
    ScratchJournalDir journal;

    REQUIRE(crash::reset_baseline(sleeper.pid()));
    const std::string baseline = crash::probe(sleeper.pid());

    // One uninterrupted run: it tells us how many boundaries there are, and
    // what a fully applied optimization looks like.
    const RunResult complete =
        run_harness(harness_args(journal, sleeper.pid(), L"run", 0));
    INFO("uninterrupted run output:\n" << complete.output);
    REQUIRE(complete.exit_code == 0);

    const unsigned int boundaries = parse_boundaries(complete.output);
    REQUIRE(boundaries > 0);

    const std::string optimized = crash::probe(sleeper.pid());
    REQUIRE(optimized != baseline);  // the plan must actually change something
    REQUIRE(journal.decode_session().committed);

    for (unsigned int kill_at = 1; kill_at <= boundaries; ++kill_at) {
        INFO("kill at boundary " << kill_at << " of " << boundaries);

        journal.clear();
        REQUIRE(crash::reset_baseline(sleeper.pid()));
        REQUIRE(crash::probe(sleeper.pid()) == baseline);

        const RunResult crashed =
            run_harness(harness_args(journal, sleeper.pid(), L"run", kill_at));
        INFO("harness output:\n" << crashed.output);

        // It must have died where we asked, not finished and not fallen over
        // some other way. A clean exit here would mean the boundary was never
        // reached and the iteration proved nothing.
        REQUIRE(crashed.exit_code == kCrashExitCode);

        // Whether the machine should end up at baseline or stay optimized is
        // decided by the bytes on disk, before recovery gets a chance to
        // change them.
        const core::DecodedJournal after_crash = journal.decode_session();
        const bool was_committed =
            after_crash.committed && after_crash.final_status == core::SessionStatus::Committed;

        const RunResult recovery =
            run_harness(harness_args(journal, sleeper.pid(), L"recover", 0));
        INFO("recovery output:\n" << recovery.output);
        REQUIRE(recovery.exit_code == 0);

        const std::string recovered = crash::probe(sleeper.pid());
        if (was_committed) {
            // The transaction finished. Recovery must leave it alone.
            REQUIRE(recovered == optimized);
        } else {
            REQUIRE(recovered == baseline);
        }

        // Convergence. A second start must find nothing left to do -- if it
        // still sees the session as incomplete, recovery would revert it again
        // on every boot from here on.
        const RunResult second =
            run_harness(harness_args(journal, sleeper.pid(), L"recover", 0));
        INFO("second recovery output:\n" << second.output);
        REQUIRE(second.exit_code == 0);
        REQUIRE(second.output.find("found=0") != std::string::npos);

        // And it must not have moved anything on the second pass either.
        REQUIRE(crash::probe(sleeper.pid()) == recovered);
    }

    REQUIRE(crash::reset_baseline(sleeper.pid()));
    crash::remove_scratch_key();
}
