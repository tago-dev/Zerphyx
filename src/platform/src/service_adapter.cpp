#include "zerphyx/platform/service_adapter.hpp"

#include "zerphyx/platform/win32_util.hpp"

#include <chrono>
#include <thread>
#include <vector>

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

namespace zerphyx::platform {
namespace {

using core::ActionResult;

// A service can take a while to stop. Bounded so a wedged service cannot
// hang the transaction indefinitely -- a stuck stop must surface as a
// failure the user sees, not as a frozen UI.
constexpr auto kStateChangeTimeout = std::chrono::seconds{20};
constexpr auto kPollInterval = std::chrono::milliseconds{200};

class ScmHandle {
public:
    explicit ScmHandle(SC_HANDLE handle) : handle_{handle} {}

    ~ScmHandle() {
        if (handle_ != nullptr) {
            CloseServiceHandle(handle_);
        }
    }

    ScmHandle(const ScmHandle&) = delete;
    ScmHandle& operator=(const ScmHandle&) = delete;
    ScmHandle(ScmHandle&&) = delete;
    ScmHandle& operator=(ScmHandle&&) = delete;

    [[nodiscard]] bool valid() const noexcept { return handle_ != nullptr; }
    [[nodiscard]] SC_HANDLE get() const noexcept { return handle_; }

private:
    SC_HANDLE handle_;
};

[[nodiscard]] SC_HANDLE open_manager(DWORD access) {
    return OpenSCManagerW(nullptr, nullptr, access);
}

[[nodiscard]] DWORD current_state(SC_HANDLE service) {
    SERVICE_STATUS_PROCESS status{};
    DWORD needed = 0;
    if (!QueryServiceStatusEx(service, SC_STATUS_PROCESS_INFO,
                              reinterpret_cast<LPBYTE>(&status), sizeof(status),
                              &needed)) {
        return 0;
    }
    return status.dwCurrentState;
}

// Waits until the service reaches `wanted` or the timeout expires.
[[nodiscard]] bool wait_for_state(SC_HANDLE service, DWORD wanted) {
    const auto deadline = std::chrono::steady_clock::now() + kStateChangeTimeout;
    while (std::chrono::steady_clock::now() < deadline) {
        const DWORD state = current_state(service);
        if (state == wanted) {
            return true;
        }
        if (state == 0) {
            return false;
        }
        std::this_thread::sleep_for(kPollInterval);
    }
    return current_state(service) == wanted;
}

[[nodiscard]] bool query_start_type(SC_HANDLE service, DWORD& start_type) {
    DWORD needed = 0;
    QueryServiceConfigW(service, nullptr, 0, &needed);
    if (GetLastError() != ERROR_INSUFFICIENT_BUFFER) {
        return false;
    }

    std::vector<std::uint8_t> buffer(needed);
    auto* config = reinterpret_cast<LPQUERY_SERVICE_CONFIGW>(buffer.data());
    if (!QueryServiceConfigW(service, config, needed, &needed)) {
        return false;
    }

    start_type = config->dwStartType;
    return true;
}

[[nodiscard]] std::uint32_t wanted_start_type(const core::Mutation& mutation) {
    if (const auto* raw = std::get_if<std::uint32_t>(&mutation.after)) {
        return *raw;
    }
    return kServiceDisabled;
}

[[nodiscard]] std::string state_name(DWORD state) {
    switch (state) {
        case SERVICE_STOPPED:  return "stopped";
        case SERVICE_RUNNING:  return "running";
        case SERVICE_PAUSED:   return "paused";
        case SERVICE_START_PENDING: return "start_pending";
        case SERVICE_STOP_PENDING:  return "stop_pending";
        default: return "unknown";
    }
}

}  // namespace

bool running_as_administrator() {
    HANDLE token = nullptr;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) {
        return false;
    }

    TOKEN_ELEVATION elevation{};
    DWORD size = sizeof(elevation);
    const bool ok = GetTokenInformation(token, TokenElevation, &elevation,
                                        sizeof(elevation), &size) != 0;
    CloseHandle(token);
    return ok && elevation.TokenIsElevated != 0;
}

//------------------------------------------------------------------------------
// Start type
//------------------------------------------------------------------------------
ActionResult ServiceStartTypeAdapter::capture(core::Mutation& mutation) {
    const ScmHandle manager{open_manager(SC_MANAGER_CONNECT)};
    if (!manager.valid()) {
        return ActionResult::fail("service_capture",
                                  "OpenSCManager failed: " + last_error_text());
    }

    const ScmHandle service{
        OpenServiceW(manager.get(), widen(mutation.target).c_str(), SERVICE_QUERY_CONFIG)};
    if (!service.valid()) {
        return ActionResult::fail("service_capture",
                                  "OpenService failed for '" + mutation.target +
                                      "': " + last_error_text());
    }

    DWORD start_type = 0;
    if (!query_start_type(service.get(), start_type)) {
        return ActionResult::fail("service_capture",
                                  "QueryServiceConfig failed: " + last_error_text());
    }

    mutation.before = static_cast<std::uint32_t>(start_type);
    mutation.existed_before = true;  // a registered service always has one
    return ActionResult::ok("service_capture",
                            mutation.target + " start type is " +
                                std::to_string(start_type));
}

ActionResult ServiceStartTypeAdapter::apply(const core::Mutation& mutation) {
    const ScmHandle manager{open_manager(SC_MANAGER_CONNECT)};
    if (!manager.valid()) {
        return ActionResult::fail("service_apply",
                                  "OpenSCManager failed: " + last_error_text());
    }

    const ScmHandle service{OpenServiceW(manager.get(), widen(mutation.target).c_str(),
                                         SERVICE_CHANGE_CONFIG)};
    if (!service.valid()) {
        return ActionResult::fail("service_apply",
                                  "OpenService failed for '" + mutation.target +
                                      "': " + last_error_text());
    }

    // SERVICE_NO_CHANGE everywhere else: this must touch the start type and
    // nothing else. Passing a full config would silently rewrite fields the
    // journal never captured and therefore cannot restore.
    if (!ChangeServiceConfigW(service.get(), SERVICE_NO_CHANGE,
                              wanted_start_type(mutation), SERVICE_NO_CHANGE, nullptr,
                              nullptr, nullptr, nullptr, nullptr, nullptr, nullptr)) {
        return ActionResult::fail("service_apply",
                                  "ChangeServiceConfig failed for '" + mutation.target +
                                      "': " + last_error_text());
    }

    return ActionResult::ok("service_apply",
                            mutation.target + " start type set to " +
                                std::to_string(wanted_start_type(mutation)));
}

ActionResult ServiceStartTypeAdapter::verify(const core::Mutation& mutation) {
    const ScmHandle manager{open_manager(SC_MANAGER_CONNECT)};
    if (!manager.valid()) {
        return ActionResult::fail("service_verify", "OpenSCManager failed");
    }

    const ScmHandle service{
        OpenServiceW(manager.get(), widen(mutation.target).c_str(), SERVICE_QUERY_CONFIG)};
    if (!service.valid()) {
        return ActionResult::fail("service_verify", "OpenService failed");
    }

    DWORD actual = 0;
    if (!query_start_type(service.get(), actual)) {
        return ActionResult::fail("service_verify", "QueryServiceConfig failed");
    }

    if (actual != wanted_start_type(mutation)) {
        return ActionResult::fail("service_verify",
                                  mutation.target + " start type is " +
                                      std::to_string(actual) + ", expected " +
                                      std::to_string(wanted_start_type(mutation)));
    }
    return ActionResult::ok("service_verify", mutation.target + " start type confirmed");
}

ActionResult ServiceStartTypeAdapter::revert(const core::Mutation& mutation) {
    const auto* previous = std::get_if<std::uint32_t>(&mutation.before);
    if (previous == nullptr) {
        return ActionResult::fail("service_revert",
                                  "no captured start type for '" + mutation.target + "'");
    }

    core::Mutation restore = mutation;
    restore.after = *previous;
    ActionResult result = apply(restore);
    if (!result.success()) {
        return ActionResult::fail("service_revert",
                                  "could not restore start type for '" + mutation.target +
                                      "': " + result.message());
    }
    return ActionResult::ok("service_revert",
                            mutation.target + " start type restored to " +
                                std::to_string(*previous));
}

//------------------------------------------------------------------------------
// Run state
//------------------------------------------------------------------------------
ActionResult ServiceRunStateAdapter::capture(core::Mutation& mutation) {
    const ScmHandle manager{open_manager(SC_MANAGER_CONNECT)};
    if (!manager.valid()) {
        return ActionResult::fail("service_state_capture",
                                  "OpenSCManager failed: " + last_error_text());
    }

    const ScmHandle service{
        OpenServiceW(manager.get(), widen(mutation.target).c_str(), SERVICE_QUERY_STATUS)};
    if (!service.valid()) {
        return ActionResult::fail("service_state_capture",
                                  "OpenService failed for '" + mutation.target +
                                      "': " + last_error_text());
    }

    const DWORD state = current_state(service.get());
    if (state == 0) {
        return ActionResult::fail("service_state_capture",
                                  "QueryServiceStatusEx failed: " + last_error_text());
    }

    mutation.before = std::string{state == SERVICE_RUNNING ? "running" : "stopped"};
    mutation.existed_before = true;
    return ActionResult::ok("service_state_capture",
                            mutation.target + " is " + state_name(state));
}

ActionResult ServiceRunStateAdapter::apply(const core::Mutation& mutation) {
    const auto* wanted = std::get_if<std::string>(&mutation.after);
    if (wanted == nullptr) {
        return ActionResult::fail("service_state_apply", "no target run state");
    }

    const ScmHandle manager{open_manager(SC_MANAGER_CONNECT)};
    if (!manager.valid()) {
        return ActionResult::fail("service_state_apply",
                                  "OpenSCManager failed: " + last_error_text());
    }

    const ScmHandle service{OpenServiceW(
        manager.get(), widen(mutation.target).c_str(),
        SERVICE_QUERY_STATUS | SERVICE_STOP | SERVICE_START)};
    if (!service.valid()) {
        return ActionResult::fail("service_state_apply",
                                  "OpenService failed for '" + mutation.target +
                                      "': " + last_error_text());
    }

    if (*wanted == "stopped") {
        const DWORD state = current_state(service.get());
        if (state == SERVICE_STOPPED) {
            return ActionResult::ok("service_state_apply",
                                    mutation.target + " was already stopped")
                .with_new("noop");
        }

        SERVICE_STATUS status{};
        if (!ControlService(service.get(), SERVICE_CONTROL_STOP, &status)) {
            const DWORD error = GetLastError();
            if (error == ERROR_SERVICE_NOT_ACTIVE) {
                return ActionResult::ok("service_state_apply",
                                        mutation.target + " was already stopped")
                    .with_new("noop");
            }
            return ActionResult::fail("service_state_apply",
                                      "could not stop '" + mutation.target +
                                          "': " + win32_error_text(error));
        }

        if (!wait_for_state(service.get(), SERVICE_STOPPED)) {
            return ActionResult::fail("service_state_apply",
                                      mutation.target +
                                          " did not stop within the timeout");
        }
        return ActionResult::ok("service_state_apply", mutation.target + " stopped");
    }

    if (*wanted == "running") {
        if (current_state(service.get()) == SERVICE_RUNNING) {
            return ActionResult::ok("service_state_apply",
                                    mutation.target + " was already running")
                .with_new("noop");
        }
        if (!StartServiceW(service.get(), 0, nullptr)) {
            const DWORD error = GetLastError();
            if (error != ERROR_SERVICE_ALREADY_RUNNING) {
                return ActionResult::fail("service_state_apply",
                                          "could not start '" + mutation.target +
                                              "': " + win32_error_text(error));
            }
        }
        if (!wait_for_state(service.get(), SERVICE_RUNNING)) {
            return ActionResult::fail("service_state_apply",
                                      mutation.target +
                                          " did not start within the timeout");
        }
        return ActionResult::ok("service_state_apply", mutation.target + " started");
    }

    return ActionResult::fail("service_state_apply", "unknown run state '" + *wanted + "'");
}

ActionResult ServiceRunStateAdapter::verify(const core::Mutation& mutation) {
    const ScmHandle manager{open_manager(SC_MANAGER_CONNECT)};
    if (!manager.valid()) {
        return ActionResult::fail("service_state_verify", "OpenSCManager failed");
    }

    const ScmHandle service{
        OpenServiceW(manager.get(), widen(mutation.target).c_str(), SERVICE_QUERY_STATUS)};
    if (!service.valid()) {
        return ActionResult::fail("service_state_verify", "OpenService failed");
    }

    const DWORD state = current_state(service.get());
    const auto* wanted = std::get_if<std::string>(&mutation.after);
    if (wanted == nullptr) {
        return ActionResult::fail("service_state_verify", "no target run state");
    }

    const bool matches = (*wanted == "stopped" && state == SERVICE_STOPPED) ||
                         (*wanted == "running" && state == SERVICE_RUNNING);
    if (!matches) {
        return ActionResult::fail("service_state_verify",
                                  mutation.target + " is " + state_name(state) +
                                      ", expected " + *wanted);
    }
    return ActionResult::ok("service_state_verify",
                            mutation.target + " run state confirmed");
}

ActionResult ServiceRunStateAdapter::revert(const core::Mutation& mutation) {
    const auto* previous = std::get_if<std::string>(&mutation.before);
    if (previous == nullptr) {
        return ActionResult::fail("service_state_revert",
                                  "no captured run state for '" + mutation.target + "'");
    }

    core::Mutation restore = mutation;
    restore.after = *previous;
    ActionResult result = apply(restore);
    if (!result.success()) {
        return ActionResult::fail("service_state_revert",
                                  "could not restore run state for '" + mutation.target +
                                      "': " + result.message());
    }
    return ActionResult::ok("service_state_revert",
                            mutation.target + " run state restored to " + *previous);
}

}  // namespace zerphyx::platform
