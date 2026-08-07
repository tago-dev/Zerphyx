// Structured result of a single domain operation.
//
// Port of `domain/entities/action_result.py` (v1 `OptimizationResult`).
// Every fallible operation returns one of these; nothing swallows an error.
#pragma once

#include <optional>
#include <string>
#include <utility>

namespace zerphyx::core {

class ActionResult {
public:
    [[nodiscard]] static ActionResult ok(std::string action, std::string message) {
        return ActionResult{true, std::move(action), std::move(message)};
    }

    [[nodiscard]] static ActionResult fail(std::string action, std::string message) {
        return ActionResult{false, std::move(action), std::move(message)};
    }

    [[nodiscard]] bool success() const noexcept { return success_; }
    [[nodiscard]] const std::string& action() const noexcept { return action_; }
    [[nodiscard]] const std::string& message() const noexcept { return message_; }

    [[nodiscard]] const std::optional<std::string>& original_value() const noexcept {
        return original_value_;
    }
    [[nodiscard]] const std::optional<std::string>& new_value() const noexcept {
        return new_value_;
    }

    ActionResult& with_original(std::string value) {
        original_value_ = std::move(value);
        return *this;
    }

    ActionResult& with_new(std::string value) {
        new_value_ = std::move(value);
        return *this;
    }

    [[nodiscard]] std::string to_string() const {
        return std::string{success_ ? "[OK] " : "[FAIL] "} + action_ + ": " + message_;
    }

private:
    ActionResult(bool success, std::string action, std::string message)
        : success_{success}, action_{std::move(action)}, message_{std::move(message)} {}

    bool success_;
    std::string action_;
    std::string message_;
    std::optional<std::string> original_value_;
    std::optional<std::string> new_value_;
};

}  // namespace zerphyx::core
