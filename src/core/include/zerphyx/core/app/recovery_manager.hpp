// Crash recovery -- the payoff for the write-ahead journal.
//
// At service start, any journal without a commit record is replayed
// backward: every mutation marked Applied is reverted, in reverse order.
// Because the service starts at boot, this runs even if the user never
// opens the UI again.
//
// In v1 this could not work. The pre-state only existed inside a dead
// process's heap, so a crash left the session file on disk pointing at
// state nobody could reconstruct.
#pragma once

#include <cstddef>
#include <vector>

#include "zerphyx/core/domain/action_result.hpp"
#include "zerphyx/core/ports/i_journal.hpp"
#include "zerphyx/core/ports/i_log_sink.hpp"
#include "zerphyx/core/services/transaction.hpp"

namespace zerphyx::core {

struct RecoveryReport {
    std::size_t sessions_found{0};
    std::size_t sessions_recovered{0};
    std::size_t sessions_failed{0};
    std::vector<ActionResult> results;

    [[nodiscard]] bool clean() const noexcept { return sessions_failed == 0; }
    [[nodiscard]] bool anything_to_do() const noexcept { return sessions_found > 0; }
};

class RecoveryManager {
public:
    RecoveryManager(IJournal& journal, Transaction& transaction, ILogSink& log);

    [[nodiscard]] RecoveryReport recover_if_needed();

private:
    IJournal& journal_;
    Transaction& transaction_;
    ILogSink& log_;
};

}  // namespace zerphyx::core
