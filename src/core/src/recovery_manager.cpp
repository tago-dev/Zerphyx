#include "zerphyx/core/app/recovery_manager.hpp"

#include <utility>

namespace zerphyx::core {

RecoveryManager::RecoveryManager(IJournal& journal, Transaction& transaction, ILogSink& log)
    : journal_{journal}, transaction_{transaction}, log_{log} {}

RecoveryReport RecoveryManager::recover_if_needed() {
    RecoveryReport report;

    std::vector<OptimizationSession> incomplete = journal_.load_incomplete();
    report.sessions_found = incomplete.size();

    if (incomplete.empty()) {
        report.results.push_back(
            ActionResult::ok("recovery", "No incomplete sessions found").with_new("noop"));
        return report;
    }

    log_.warning("Found " + std::to_string(incomplete.size()) +
                 " incomplete session(s); starting recovery");

    for (auto& session : incomplete) {
        const std::size_t applied = session.applied_count();

        if (applied == 0) {
            // The journal was durable but nothing had been applied yet --
            // the crash landed between phase 3 and phase 4. There is nothing
            // to undo, which is exactly what write-ahead ordering buys.
            report.sessions_recovered++;
            static_cast<void>(journal_.commit(SessionStatus::Recovered));
            report.results.push_back(
                ActionResult::ok("recovery",
                                 "Session " + session.id +
                                     " crashed before applying anything; nothing to undo")
                    .with_new("clean"));
            continue;
        }

        log_.warning("Recovering session " + session.id + " with " +
                     std::to_string(applied) + " applied mutation(s)");

        TransactionOutcome outcome = transaction_.revert_session(std::move(session));

        for (auto& result : outcome.results) {
            report.results.push_back(std::move(result));
        }

        if (outcome.rollback_complete) {
            report.sessions_recovered++;
        } else {
            report.sessions_failed++;
        }
    }

    report.results.push_back(
        report.clean()
            ? ActionResult::ok("recovery", "All incomplete sessions recovered")
            : ActionResult::fail("recovery",
                                 std::to_string(report.sessions_failed) +
                                     " session(s) could not be fully recovered. "
                                     "Manual verification is required."));
    return report;
}

}  // namespace zerphyx::core
