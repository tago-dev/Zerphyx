// The transactional engine. This is the core of v2.
//
//   1. plan()      PolicyEngine produced the ordered mutation vector
//   2. capture()   each adapter fills `before`. Read-only. Nothing changed.
//   3. persist()   journal.begin() + append_all() + flush
//                  <-- POINT OF NO RETURN. Every pre-state is now durable.
//   4. apply()     execute each mutation; mark() + flush after each
//   5. verify()    re-read live state, compare against `after`
//   6. commit()    journal.commit()
//
// Failure anywhere in 4 or 5 triggers rollback(): walk backward, revert
// every mutation marked Applied, mark each Reverted.
//
// No partial application is ever left in place.
#pragma once

#include <cstddef>
#include <map>
#include <string>
#include <vector>

#include "zerphyx/core/domain/action_result.hpp"
#include "zerphyx/core/domain/mutation.hpp"
#include "zerphyx/core/domain/optimization_session.hpp"
#include "zerphyx/core/ports/i_journal.hpp"
#include "zerphyx/core/ports/i_log_sink.hpp"
#include "zerphyx/core/ports/i_mutation_adapter.hpp"
#include "zerphyx/core/ports/i_system_query.hpp"

namespace zerphyx::core {

// Maps each MutationKind to the adapter that can execute it. Non-owning:
// adapters outlive the transaction.
class AdapterRegistry {
public:
    void register_adapter(IMutationAdapter& adapter) {
        adapters_[adapter.kind()] = &adapter;
    }

    [[nodiscard]] IMutationAdapter* find(MutationKind kind) const {
        const auto it = adapters_.find(kind);
        return it == adapters_.end() ? nullptr : it->second;
    }

    [[nodiscard]] bool covers(const std::vector<Mutation>& plan,
                              std::vector<MutationKind>& missing) const;

private:
    std::map<MutationKind, IMutationAdapter*> adapters_;
};

// Which mutations a rollback walks over.
//
// The distinction exists because the two callers know different things. A
// rollback inside a live transaction has the in-memory status of every
// mutation and knows exactly what it applied. A rollback driven by a journal
// read off the disk does not: the journal is written after the fact, so its
// last mark may be one step behind what actually happened to the machine.
enum class RollbackScope {
    // Only what is recorded as Applied or Verified. Correct when the status
    // comes from this process's own memory.
    AppliedOnly,

    // Everything that has not already been reverted, whatever the recorded
    // status. Correct -- and necessary -- when the status comes from a journal
    // written by a process that died.
    Pessimistic,
};

struct TransactionOutcome {
    bool success{false};
    SessionStatus status{SessionStatus::Failed};
    OptimizationSession session;
    std::vector<ActionResult> results;

    // True when a failure occurred AND rollback restored everything. False
    // with success==false means rollback itself failed -- the case that
    // demands manual intervention.
    bool rolled_back{false};
    bool rollback_complete{false};
};

class Transaction {
public:
    Transaction(const AdapterRegistry& adapters, IJournal& journal, ILogSink& log,
                IClock& clock);

    // Runs all six phases. `plan` is consumed.
    [[nodiscard]] TransactionOutcome run(std::vector<Mutation> plan,
                                         const std::string& profile_name);

    // Deliberate user-initiated rollback of a committed session, and the
    // path RecoveryManager uses for a crashed one.
    [[nodiscard]] TransactionOutcome revert_session(OptimizationSession session);

private:
    [[nodiscard]] ActionResult capture_all(std::vector<Mutation>& plan,
                                           std::vector<ActionResult>& results);
    [[nodiscard]] bool apply_all(std::vector<Mutation>& plan,
                                 std::vector<ActionResult>& results);
    [[nodiscard]] bool verify_all(std::vector<Mutation>& plan,
                                  std::vector<ActionResult>& results);

    // Walks backward over `plan`, reverting everything `scope` selects.
    // Returns true only if every revert succeeded.
    [[nodiscard]] bool rollback(std::vector<Mutation>& plan,
                                std::vector<ActionResult>& results, RollbackScope scope);

    const AdapterRegistry& adapters_;
    IJournal& journal_;
    ILogSink& log_;
    IClock& clock_;
};

}  // namespace zerphyx::core
