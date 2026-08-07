#include "zerphyx/platform/process_adapter.hpp"

#include "zerphyx/platform/win32_util.hpp"

#include <charconv>

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <tlhelp32.h>

namespace zerphyx::platform {
namespace {

using core::ActionResult;

// RAII for a process handle. Leaking one in a long-lived service pins the
// process object in the kernel long after the game has exited.
class ProcessHandle {
public:
    ProcessHandle(DWORD access, DWORD pid)
        : handle_{OpenProcess(access, FALSE, pid)} {}

    ~ProcessHandle() {
        if (valid()) {
            CloseHandle(handle_);
        }
    }

    ProcessHandle(const ProcessHandle&) = delete;
    ProcessHandle& operator=(const ProcessHandle&) = delete;
    ProcessHandle(ProcessHandle&&) = delete;
    ProcessHandle& operator=(ProcessHandle&&) = delete;

    [[nodiscard]] bool valid() const noexcept { return handle_ != nullptr; }
    [[nodiscard]] HANDLE get() const noexcept { return handle_; }

private:
    HANDLE handle_;
};

[[nodiscard]] bool parse_pid(const std::string& target, DWORD& pid) {
    if (target.empty()) {
        return false;
    }
    unsigned long value = 0;
    const char* first = target.data();
    const char* last = first + target.size();
    const auto [pointer, ec] = std::from_chars(first, last, value);
    if (ec != std::errc{} || pointer != last) {
        return false;
    }
    pid = static_cast<DWORD>(value);
    return true;
}

[[nodiscard]] DWORD priority_from_name(const std::string& name) {
    if (name == "high") {
        return HIGH_PRIORITY_CLASS;
    }
    if (name == "above_normal") {
        return ABOVE_NORMAL_PRIORITY_CLASS;
    }
    if (name == "normal") {
        return NORMAL_PRIORITY_CLASS;
    }
    if (name == "below_normal") {
        return BELOW_NORMAL_PRIORITY_CLASS;
    }
    // REALTIME_PRIORITY_CLASS is deliberately unreachable. A realtime game
    // process can starve kernel threads and freeze the machine -- exactly the
    // "stability over aggressiveness" line the project draws.
    return 0;
}

[[nodiscard]] DWORD wanted_priority(const core::Mutation& mutation) {
    if (const auto* name = std::get_if<std::string>(&mutation.after)) {
        return priority_from_name(*name);
    }
    if (const auto* raw = std::get_if<std::uint32_t>(&mutation.after)) {
        return static_cast<DWORD>(*raw);
    }
    return 0;
}

}  // namespace

ActionResult ProcessAdapter::capture(core::Mutation& mutation) {
    DWORD pid = 0;
    if (!parse_pid(mutation.target, pid)) {
        return ActionResult::fail("priority_capture",
                                  "invalid PID '" + mutation.target + "'");
    }

    const ProcessHandle process{PROCESS_QUERY_LIMITED_INFORMATION, pid};
    if (!process.valid()) {
        return ActionResult::fail("priority_capture",
                                  "OpenProcess failed for PID " + mutation.target + ": " +
                                      last_error_text());
    }

    const DWORD current = GetPriorityClass(process.get());
    if (current == 0) {
        return ActionResult::fail("priority_capture",
                                  "GetPriorityClass failed: " + last_error_text());
    }

    mutation.before = static_cast<std::uint32_t>(current);
    mutation.existed_before = true;  // a process always has a priority class
    return ActionResult::ok("priority_capture",
                            "PID " + mutation.target + " is at priority class " +
                                std::to_string(current));
}

ActionResult ProcessAdapter::apply(const core::Mutation& mutation) {
    DWORD pid = 0;
    if (!parse_pid(mutation.target, pid)) {
        return ActionResult::fail("priority_apply", "invalid PID '" + mutation.target + "'");
    }

    const DWORD wanted = wanted_priority(mutation);
    if (wanted == 0) {
        return ActionResult::fail("priority_apply", "unsupported priority class requested");
    }

    const ProcessHandle process{PROCESS_SET_INFORMATION, pid};
    if (!process.valid()) {
        return ActionResult::fail("priority_apply",
                                  "OpenProcess failed for PID " + mutation.target + ": " +
                                      last_error_text());
    }

    if (!SetPriorityClass(process.get(), wanted)) {
        return ActionResult::fail("priority_apply",
                                  "SetPriorityClass failed: " + last_error_text());
    }

    return ActionResult::ok("priority_apply",
                            "PID " + mutation.target + " set to priority class " +
                                std::to_string(wanted))
        .with_new(std::to_string(wanted));
}

ActionResult ProcessAdapter::verify(const core::Mutation& mutation) {
    DWORD pid = 0;
    if (!parse_pid(mutation.target, pid)) {
        return ActionResult::fail("priority_verify", "invalid PID");
    }

    const ProcessHandle process{PROCESS_QUERY_LIMITED_INFORMATION, pid};
    if (!process.valid()) {
        // The game exited between apply and verify. That is not a failure:
        // there is nothing left to be wrong, and failing here would trigger a
        // pointless rollback of everything else in the transaction.
        return ActionResult::ok("priority_verify",
                                "PID " + mutation.target + " is gone; nothing to verify")
            .with_new("process_exited");
    }

    const DWORD actual = GetPriorityClass(process.get());
    const DWORD wanted = wanted_priority(mutation);
    if (actual != wanted) {
        return ActionResult::fail("priority_verify",
                                  "expected priority class " + std::to_string(wanted) +
                                      " but found " + std::to_string(actual));
    }
    return ActionResult::ok("priority_verify", "priority class confirmed");
}

ActionResult ProcessAdapter::revert(const core::Mutation& mutation) {
    DWORD pid = 0;
    if (!parse_pid(mutation.target, pid)) {
        return ActionResult::fail("priority_revert", "invalid PID");
    }

    const auto* previous = std::get_if<std::uint32_t>(&mutation.before);
    if (previous == nullptr) {
        return ActionResult::fail("priority_revert", "no captured priority to restore");
    }

    const ProcessHandle process{PROCESS_SET_INFORMATION, pid};
    if (!process.valid()) {
        // The process is gone, so its priority went with it. Genuinely
        // nothing to restore -- reporting failure here would make an
        // otherwise clean rollback look incomplete.
        return ActionResult::ok("priority_revert",
                                "PID " + mutation.target + " no longer exists")
            .with_new("process_exited");
    }

    if (!SetPriorityClass(process.get(), static_cast<DWORD>(*previous))) {
        return ActionResult::fail("priority_revert",
                                  "SetPriorityClass failed: " + last_error_text());
    }
    return ActionResult::ok("priority_revert",
                            "PID " + mutation.target + " restored to priority class " +
                                std::to_string(*previous));
}

//------------------------------------------------------------------------------
// IProcessQuery
//------------------------------------------------------------------------------
std::optional<core::DetectedProcess> ProcessQuery::find_game_process(
    const std::vector<std::string>& known_executables) {
    if (known_executables.empty()) {
        return std::nullopt;
    }

    const HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (snapshot == INVALID_HANDLE_VALUE) {
        return std::nullopt;
    }

    PROCESSENTRY32W entry{};
    entry.dwSize = sizeof(entry);

    std::optional<core::DetectedProcess> found;
    if (Process32FirstW(snapshot, &entry)) {
        do {
            const std::string name = narrow(entry.szExeFile);
            for (const auto& candidate : known_executables) {
                if (_stricmp(name.c_str(), candidate.c_str()) == 0) {
                    found = core::DetectedProcess{
                        static_cast<std::uint32_t>(entry.th32ProcessID), name};
                    break;
                }
            }
        } while (!found.has_value() && Process32NextW(snapshot, &entry));
    }

    CloseHandle(snapshot);
    return found;
}

bool ProcessQuery::is_process_alive(std::uint32_t pid) {
    const ProcessHandle process{PROCESS_QUERY_LIMITED_INFORMATION,
                                static_cast<DWORD>(pid)};
    if (!process.valid()) {
        return false;
    }

    // An open handle is not proof of life: a terminated process keeps its
    // object alive while a handle exists. The exit code is the real answer.
    DWORD exit_code = 0;
    if (!GetExitCodeProcess(process.get(), &exit_code)) {
        return false;
    }
    return exit_code == STILL_ACTIVE;
}

}  // namespace zerphyx::platform
