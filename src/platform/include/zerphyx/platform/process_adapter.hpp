// Process priority mutations, and read-only process queries.
//
// Two classes because they are two different things: one changes the system
// and must be journaled, the other only looks. Splitting them keeps the
// read-only path free of privilege and rollback concerns.
#pragma once

#include <optional>
#include <string>
#include <vector>

#include "zerphyx/core/ports/i_mutation_adapter.hpp"
#include "zerphyx/core/ports/i_system_query.hpp"

namespace zerphyx::platform {

class ProcessAdapter final : public core::IMutationAdapter {
public:
    [[nodiscard]] core::MutationKind kind() const noexcept override {
        return core::MutationKind::ProcessPriority;
    }

    [[nodiscard]] core::ActionResult capture(core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult apply(const core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult verify(const core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult revert(const core::Mutation& mutation) override;
};

class ProcessQuery final : public core::IProcessQuery {
public:
    [[nodiscard]] std::optional<core::DetectedProcess> find_game_process(
        const std::vector<std::string>& known_executables) override;

    [[nodiscard]] bool is_process_alive(std::uint32_t pid) override;
};

}  // namespace zerphyx::platform
