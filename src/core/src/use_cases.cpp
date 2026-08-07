#include "zerphyx/core/app/use_cases.hpp"

#include <utility>

namespace zerphyx::core {

// ---------------------------------------------------------------------------
// AnalyzeEnvironment
// ---------------------------------------------------------------------------
AnalyzeEnvironment::AnalyzeEnvironment(IPrivilege& privilege, IProcessQuery& processes,
                                       const PolicyEngine& engine)
    : privilege_{privilege}, processes_{processes}, engine_{engine} {}

ActionResult AnalyzeEnvironment::validate() const {
    if (!privilege_.is_elevated()) {
        return ActionResult::fail("environment_check",
                                  "Administrator privileges are required");
    }
    return ActionResult::ok("environment_check", "Environment ready for optimization");
}

ActionResult AnalyzeEnvironment::detect_game() const {
    const auto detected = processes_.find_game_process(engine_.known_game_executables());
    if (!detected.has_value()) {
        return ActionResult::ok("game_detection", "No supported game detected");
    }

    std::string game_name = detected->executable;
    for (const auto& [name, executable] : engine_.policy().game_processes()) {
        if (executable == detected->executable) {
            game_name = name;
            break;
        }
    }

    return ActionResult::ok("game_detection",
                            game_name + " detected (PID: " +
                                std::to_string(detected->pid) + ")")
        .with_new(game_name);
}

// ---------------------------------------------------------------------------
// ActivateCompetitiveMode
// ---------------------------------------------------------------------------
ActivateCompetitiveMode::ActivateCompetitiveMode(const PolicyEngine& engine,
                                                 const SafetyValidator& safety,
                                                 Transaction& transaction,
                                                 AnalyzeEnvironment& environment,
                                                 IProcessQuery& processes, ILogSink& log)
    : engine_{engine},
      safety_{safety},
      transaction_{transaction},
      environment_{environment},
      processes_{processes},
      log_{log} {}

TransactionOutcome ActivateCompetitiveMode::execute(const GameProfile& profile) {
    TransactionOutcome outcome;
    outcome.session.profile_name = profile.name;

    // --- Pre-checks. All of these run before anything becomes durable. ---
    ActionResult safety_result = safety_.validate();
    outcome.results.push_back(safety_result);
    if (!safety_result.success()) {
        log_.error("Safety validation failed: " + safety_result.message());
        outcome.session.status = SessionStatus::Failed;
        return outcome;
    }

    ActionResult environment_result = environment_.validate();
    outcome.results.push_back(environment_result);
    if (!environment_result.success()) {
        log_.error("Environment validation failed: " + environment_result.message());
        outcome.session.status = SessionStatus::Failed;
        return outcome;
    }

    // --- Plan ---
    std::vector<Mutation> plan = engine_.plan(profile);

    // Bind the process-priority mutation to a live PID if a game is already
    // running. If not, the entry stays empty and the transaction skips it --
    // the watcher applies priority when a game starts later.
    for (auto& mutation : plan) {
        if (mutation.kind != MutationKind::ProcessPriority) {
            continue;
        }
        const auto detected = processes_.find_game_process(engine_.known_game_executables());
        if (detected.has_value()) {
            mutation.target = std::to_string(detected->pid);
        }
    }

    // Re-validate the concrete plan, not just the static table. A profile can
    // name services the policy table never listed.
    ActionResult plan_safety = safety_.validate_plan(plan);
    outcome.results.push_back(plan_safety);
    if (!plan_safety.success()) {
        log_.error("Planned mutations rejected: " + plan_safety.message());
        outcome.session.status = SessionStatus::Failed;
        return outcome;
    }

    log_.info("Activating competitive mode (profile: " + profile.name + ", " +
              std::to_string(plan.size()) + " mutations)");

    TransactionOutcome transaction_outcome = transaction_.run(std::move(plan), profile.name);

    // Preserve the pre-check results ahead of the transaction's own.
    std::vector<ActionResult> merged = std::move(outcome.results);
    merged.insert(merged.end(), transaction_outcome.results.begin(),
                  transaction_outcome.results.end());
    transaction_outcome.results = std::move(merged);
    return transaction_outcome;
}

// ---------------------------------------------------------------------------
// RestoreSystem
// ---------------------------------------------------------------------------
RestoreSystem::RestoreSystem(Transaction& transaction, ILogSink& log)
    : transaction_{transaction}, log_{log} {}

TransactionOutcome RestoreSystem::execute(OptimizationSession session) {
    if (session.applied_count() == 0) {
        TransactionOutcome outcome;
        outcome.session = std::move(session);
        outcome.success = true;
        outcome.rollback_complete = true;
        outcome.session.status = SessionStatus::Restored;
        outcome.results.push_back(
            ActionResult::ok("restore", "Nothing to restore.").with_new("noop"));
        return outcome;
    }

    log_.info("Deactivating competitive mode");
    return transaction_.revert_session(std::move(session));
}

}  // namespace zerphyx::core
