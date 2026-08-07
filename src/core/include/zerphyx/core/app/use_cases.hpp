// Application layer -- orchestrates use cases and owns transaction
// boundaries. No Win32 calls; every dependency arrives through a port, so
// each use case is unit-testable against fakes with no mocking framework.
#pragma once

#include <string>
#include <vector>

#include "zerphyx/core/domain/action_result.hpp"
#include "zerphyx/core/domain/game_profile.hpp"
#include "zerphyx/core/domain/optimization_session.hpp"
#include "zerphyx/core/ports/i_system_query.hpp"
#include "zerphyx/core/services/policy_engine.hpp"
#include "zerphyx/core/services/safety_validator.hpp"
#include "zerphyx/core/services/transaction.hpp"

namespace zerphyx::core {

class AnalyzeEnvironment {
public:
    AnalyzeEnvironment(IPrivilege& privilege, IProcessQuery& processes,
                       const PolicyEngine& engine);

    [[nodiscard]] ActionResult validate() const;
    [[nodiscard]] ActionResult detect_game() const;

private:
    IPrivilege& privilege_;
    IProcessQuery& processes_;
    const PolicyEngine& engine_;
};

class ActivateCompetitiveMode {
public:
    ActivateCompetitiveMode(const PolicyEngine& engine, const SafetyValidator& safety,
                            Transaction& transaction, AnalyzeEnvironment& environment,
                            IProcessQuery& processes, ILogSink& log);

    // Validation order is not arbitrary. Safety and environment checks both
    // run before capture, so a rejected activation leaves no journal and
    // nothing to undo.
    [[nodiscard]] TransactionOutcome execute(const GameProfile& profile);

private:
    const PolicyEngine& engine_;
    const SafetyValidator& safety_;
    Transaction& transaction_;
    AnalyzeEnvironment& environment_;
    IProcessQuery& processes_;
    ILogSink& log_;
};

class RestoreSystem {
public:
    RestoreSystem(Transaction& transaction, ILogSink& log);

    [[nodiscard]] TransactionOutcome execute(OptimizationSession session);

private:
    Transaction& transaction_;
    ILogSink& log_;
};

}  // namespace zerphyx::core
