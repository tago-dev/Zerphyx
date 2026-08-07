// Optimization profile for a game, or the global default.
// Port of `domain/entities/game_profile.py`.
#pragma once

#include <string>
#include <vector>

namespace zerphyx::core {

struct GameProfile {
    std::string name{"standard"};
    bool process_priority{true};
    bool high_resolution_timer{true};
    bool power_plan{true};
    bool registry_tweaks{false};
    std::vector<std::string> disable_services;

    [[nodiscard]] static GameProfile standard() { return GameProfile{}; }
};

}  // namespace zerphyx::core
