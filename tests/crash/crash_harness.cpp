// The process that dies.
//
// MIGRATION.md phase 2 exit criterion: "TerminateProcess on the harness at
// every mutation boundary; on restart, recovery restores state bit-identical
// to pre-transaction. Automated, every boundary, every adapter."
//
// This is the half that gets killed. `test_crash_recovery.cpp` is the half
// that drives it and judges the result.
//
// Why a separate executable rather than a fork inside the test process:
// TerminateProcess is the only faithful simulation of a power loss or a
// `taskkill /f`. It runs no destructors, unwinds nothing, and flushes
// nothing. A test that merely threw an exception would still let the journal
// close cleanly on the way out -- and closing cleanly is exactly the thing a
// crash does not do. Doing that to the Catch2 process would end the run, so
// the victim has to be a child.
//
// Everything here writes to HKCU and a scratch directory. It needs no
// administrator rights and cannot damage the machine it runs on.
#include <charconv>
#include <cstdio>
#include <memory>
#include <string>
#include <vector>

#include "zerphyx/core/app/recovery_manager.hpp"
#include "zerphyx/core/services/transaction.hpp"
#include "zerphyx/platform/file_journal.hpp"
#include "zerphyx/platform/process_adapter.hpp"
#include "zerphyx/platform/registry_adapter.hpp"

#include "scratch_state.hpp"

using namespace zerphyx;

namespace {

// Distinctive enough that the driver can tell an injected crash apart from a
// genuine failure -- an assertion, an access violation, or a clean exit.
constexpr unsigned int kCrashExitCode = 0xC0FFEEU;

//------------------------------------------------------------------------------
// The kill switch
//------------------------------------------------------------------------------
// Every boundary in the transaction ticks this counter. When the tick number
// matches the one the driver asked for, the process dies on the spot.
class CrashInjector {
public:
    explicit CrashInjector(unsigned int kill_at) : kill_at_{kill_at} {}

    void tick() {
        ++counter_;
        if (kill_at_ != 0 && counter_ == kill_at_) {
            // No unwinding, no destructors, no buffered anything. The journal
            // handle is not closed, which is the entire point: what survives
            // is only what FlushFileBuffers already pushed to the disk.
            TerminateProcess(GetCurrentProcess(), kCrashExitCode);
        }
    }

    [[nodiscard]] unsigned int count() const noexcept { return counter_; }

private:
    unsigned int kill_at_;
    unsigned int counter_{0};
};

//------------------------------------------------------------------------------
// Decorators that place the boundaries
//------------------------------------------------------------------------------
// Ticking both before and after each operation is deliberate. The two are
// genuinely different crashes: dying before a durable write means the record
// never existed, dying after it means recovery will see it. The nastiest case
// in the whole system -- a mutation applied to the machine but not yet marked
// Applied in the journal -- lives in the gap between the adapter's "after"
// tick and the journal's "before" tick, and only a sweep that stops at both
// ever visits it.
class CrashingJournal final : public core::IJournal {
public:
    CrashingJournal(core::IJournal& inner, CrashInjector& crash)
        : inner_{inner}, crash_{crash} {}

    [[nodiscard]] core::ActionResult begin(const std::string& session_id,
                                           const std::string& profile_name) override {
        crash_.tick();
        core::ActionResult result = inner_.begin(session_id, profile_name);
        crash_.tick();
        return result;
    }

    [[nodiscard]] core::ActionResult append_all(
        const std::vector<core::Mutation>& mutations) override {
        crash_.tick();
        core::ActionResult result = inner_.append_all(mutations);
        crash_.tick();
        return result;
    }

    [[nodiscard]] core::ActionResult mark(std::size_t index,
                                          core::MutationStatus status) override {
        crash_.tick();
        core::ActionResult result = inner_.mark(index, status);
        crash_.tick();
        return result;
    }

    [[nodiscard]] core::ActionResult resume(const std::string& session_id) override {
        return inner_.resume(session_id);
    }

    [[nodiscard]] core::ActionResult commit(core::SessionStatus final_status) override {
        crash_.tick();
        core::ActionResult result = inner_.commit(final_status);
        crash_.tick();
        return result;
    }

    [[nodiscard]] std::vector<core::OptimizationSession> load_incomplete() override {
        return inner_.load_incomplete();
    }

private:
    core::IJournal& inner_;
    CrashInjector& crash_;
};

class CrashingAdapter final : public core::IMutationAdapter {
public:
    CrashingAdapter(core::IMutationAdapter& inner, CrashInjector& crash)
        : inner_{inner}, crash_{crash} {}

    [[nodiscard]] core::MutationKind kind() const noexcept override {
        return inner_.kind();
    }

    // Capture is read-only by contract, so a crash inside it can never leave
    // the machine changed. No boundary needed.
    [[nodiscard]] core::ActionResult capture(core::Mutation& mutation) override {
        return inner_.capture(mutation);
    }

    [[nodiscard]] core::ActionResult apply(const core::Mutation& mutation) override {
        crash_.tick();
        core::ActionResult result = inner_.apply(mutation);
        crash_.tick();
        return result;
    }

    [[nodiscard]] core::ActionResult verify(const core::Mutation& mutation) override {
        return inner_.verify(mutation);
    }

    [[nodiscard]] core::ActionResult revert(const core::Mutation& mutation) override {
        crash_.tick();
        core::ActionResult result = inner_.revert(mutation);
        crash_.tick();
        return result;
    }

private:
    core::IMutationAdapter& inner_;
    CrashInjector& crash_;
};

//------------------------------------------------------------------------------
// Minimal ports the transaction needs but the platform layer does not yet ship
//------------------------------------------------------------------------------
// A real SystemClock and an Event Log sink land with the service in phase 3.
// The gate needs neither to be real: a fixed clock makes the sweep
// reproducible, and the log is noise here.
class FixedClock final : public core::IClock {
public:
    explicit FixedClock(std::string session_id) : session_id_{std::move(session_id)} {}

    [[nodiscard]] std::int64_t now_unix() override { return 1'700'000'000; }
    [[nodiscard]] std::string new_session_id() override { return session_id_; }

private:
    std::string session_id_;
};

class StderrLogSink final : public core::ILogSink {
public:
    void log(core::LogLevel level, const std::string& message) override {
        const char* label = "info";
        switch (level) {
            case core::LogLevel::Debug:   label = "debug"; break;
            case core::LogLevel::Info:    label = "info"; break;
            case core::LogLevel::Warning: label = "warn"; break;
            case core::LogLevel::Error:   label = "error"; break;
        }
        std::fprintf(stderr, "[%s] %s\n", label, message.c_str());
    }
};

//------------------------------------------------------------------------------
// The plan
//------------------------------------------------------------------------------
[[nodiscard]] core::Mutation registry_mutation(std::string target,
                                               core::MutationValue after) {
    core::Mutation mutation;
    mutation.kind = core::MutationKind::RegistryValue;
    mutation.target = std::move(target);
    mutation.after = std::move(after);
    return mutation;
}

// Deliberately covers every revert path that behaves differently: restore a
// number, restore a string, delete a value that was not there, and put a
// live process back to the priority class it had.
[[nodiscard]] std::vector<core::Mutation> build_plan(unsigned long priority_pid) {
    std::vector<core::Mutation> plan;
    plan.push_back(registry_mutation(crash::existing_dword_target(), std::uint32_t{1}));
    plan.push_back(
        registry_mutation(crash::existing_text_target(), std::string{"optimized"}));
    plan.push_back(registry_mutation(crash::absent_target(), std::uint32_t{1}));

    core::Mutation priority;
    priority.kind = core::MutationKind::ProcessPriority;
    priority.target = std::to_string(priority_pid);
    priority.after = std::string{"high"};
    plan.push_back(priority);

    return plan;
}

//------------------------------------------------------------------------------
// Argument parsing
//------------------------------------------------------------------------------
struct Options {
    std::string mode;
    std::string journal_dir;
    std::string session_id{"crash-gate-session"};
    unsigned long priority_pid{0};
    unsigned int kill_at{0};
};

[[nodiscard]] bool parse_unsigned(const char* text, unsigned long& out) {
    const std::string_view view{text};
    const auto [pointer, ec] =
        std::from_chars(view.data(), view.data() + view.size(), out);
    return ec == std::errc{} && pointer == view.data() + view.size();
}

[[nodiscard]] bool parse_options(int argc, char** argv, Options& options) {
    for (int i = 1; i < argc; ++i) {
        const std::string flag{argv[i]};
        const bool has_value = (i + 1) < argc;

        if (flag == "--mode" && has_value) {
            options.mode = argv[++i];
        } else if (flag == "--journal" && has_value) {
            options.journal_dir = argv[++i];
        } else if (flag == "--session" && has_value) {
            options.session_id = argv[++i];
        } else if (flag == "--pid" && has_value) {
            if (!parse_unsigned(argv[++i], options.priority_pid)) {
                return false;
            }
        } else if (flag == "--kill-at" && has_value) {
            unsigned long value = 0;
            if (!parse_unsigned(argv[++i], value)) {
                return false;
            }
            options.kill_at = static_cast<unsigned int>(value);
        } else {
            std::fprintf(stderr, "unknown or incomplete argument: %s\n", flag.c_str());
            return false;
        }
    }
    return !options.mode.empty();
}

//------------------------------------------------------------------------------
// Modes
//------------------------------------------------------------------------------
int run_transaction(const Options& options) {
    platform::FileJournal journal{std::filesystem::path{options.journal_dir}};
    platform::RegistryAdapter registry;
    platform::ProcessAdapter process;

    CrashInjector crash{options.kill_at};
    CrashingJournal crashing_journal{journal, crash};
    CrashingAdapter crashing_registry{registry, crash};
    CrashingAdapter crashing_process{process, crash};

    core::AdapterRegistry adapters;
    adapters.register_adapter(crashing_registry);
    adapters.register_adapter(crashing_process);

    FixedClock clock{options.session_id};
    StderrLogSink log;
    core::Transaction transaction{adapters, crashing_journal, log, clock};

    const core::TransactionOutcome outcome =
        transaction.run(build_plan(options.priority_pid), "competitive");

    // Only reached when the process was not killed. The boundary count is how
    // the driver learns how many iterations the sweep needs.
    std::printf("boundaries=%u\n", crash.count());
    std::printf("success=%d\n", outcome.success ? 1 : 0);
    return outcome.success ? 0 : 2;
}

int run_recovery(const Options& options) {
    platform::FileJournal journal{std::filesystem::path{options.journal_dir}};
    platform::RegistryAdapter registry;
    platform::ProcessAdapter process;

    core::AdapterRegistry adapters;
    adapters.register_adapter(registry);
    adapters.register_adapter(process);

    FixedClock clock{options.session_id};
    StderrLogSink log;
    core::Transaction transaction{adapters, journal, log, clock};
    core::RecoveryManager manager{journal, transaction, log};

    const core::RecoveryReport report = manager.recover_if_needed();

    std::printf("found=%zu\n", report.sessions_found);
    std::printf("recovered=%zu\n", report.sessions_recovered);
    std::printf("failed=%zu\n", report.sessions_failed);
    for (const auto& result : report.results) {
        std::fprintf(stderr, "  %s\n", result.to_string().c_str());
    }
    return report.clean() ? 0 : 3;
}

}  // namespace

int main(int argc, char** argv) {
    Options options;
    if (!parse_options(argc, argv, options)) {
        std::fprintf(stderr,
                     "usage: zerphyx-crash-harness --mode <run|recover|probe|sleep> "
                     "[--journal DIR] [--session ID] [--pid PID] [--kill-at N]\n");
        return 64;
    }

    if (options.mode == "sleep") {
        // A process for the priority mutation to target. It has to outlive the
        // crashing process, otherwise recovery would find nothing to restore
        // and the priority path would silently never be exercised.
        //
        // Bounded rather than INFINITE so a leaked sleeper cannot outlive the
        // test run indefinitely.
        std::printf("pid=%lu\n", static_cast<unsigned long>(GetCurrentProcessId()));
        std::fflush(stdout);
        Sleep(10U * 60U * 1000U);
        return 0;
    }

    if (options.mode == "probe") {
        const std::string state = crash::probe(options.priority_pid);
        std::fwrite(state.data(), 1, state.size(), stdout);
        return 0;
    }

    if (options.journal_dir.empty()) {
        std::fprintf(stderr, "--journal is required for mode '%s'\n", options.mode.c_str());
        return 64;
    }

    if (options.mode == "run") {
        return run_transaction(options);
    }
    if (options.mode == "recover") {
        return run_recovery(options);
    }

    std::fprintf(stderr, "unknown mode '%s'\n", options.mode.c_str());
    return 64;
}
