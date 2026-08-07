// Read-only queries about the running system.
//
// Kept separate from IMutationAdapter on purpose: these never change
// anything, so they need no journaling, no rollback and no privilege.
#pragma once

#include <cstdint>
#include <optional>
#include <string>
#include <vector>

namespace zerphyx::core {

struct DetectedProcess {
    std::uint32_t pid{};
    std::string executable;  // e.g. "cs2.exe"
};

class IProcessQuery {
public:
    virtual ~IProcessQuery() = default;

    IProcessQuery() = default;
    IProcessQuery(const IProcessQuery&) = delete;
    IProcessQuery& operator=(const IProcessQuery&) = delete;
    IProcessQuery(IProcessQuery&&) = delete;
    IProcessQuery& operator=(IProcessQuery&&) = delete;

    // First running process whose executable is in `known_executables`.
    [[nodiscard]] virtual std::optional<DetectedProcess> find_game_process(
        const std::vector<std::string>& known_executables) = 0;

    [[nodiscard]] virtual bool is_process_alive(std::uint32_t pid) = 0;
};

class IPrivilege {
public:
    virtual ~IPrivilege() = default;

    IPrivilege() = default;
    IPrivilege(const IPrivilege&) = delete;
    IPrivilege& operator=(const IPrivilege&) = delete;
    IPrivilege(IPrivilege&&) = delete;
    IPrivilege& operator=(IPrivilege&&) = delete;

    [[nodiscard]] virtual bool is_elevated() = 0;
};

class IClock {
public:
    virtual ~IClock() = default;

    IClock() = default;
    IClock(const IClock&) = delete;
    IClock& operator=(const IClock&) = delete;
    IClock(IClock&&) = delete;
    IClock& operator=(IClock&&) = delete;

    [[nodiscard]] virtual std::int64_t now_unix() = 0;

    // Session ids come through the clock port rather than being generated in
    // the domain, so tests get deterministic ids instead of real UUIDs.
    [[nodiscard]] virtual std::string new_session_id() = 0;
};

}  // namespace zerphyx::core
