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
        // Reopen before writing anything. The journal object was constructed
        // by this process; the session it is about to close was written by a
        // dead one, so there is no open handle for it yet. Skipping this makes
        // every recovery write fail silently and the session replay on every
        // subsequent start.
        ActionResult resumed = journal_.resume(session.id);
        if (!resumed.success()) {
            report.sessions_failed++;
            report.results.push_back(resumed);
            report.results.push_back(ActionResult::fail(
                "recovery", "Could not reopen the journal for session " + session.id +
                                "; it was left untouched so a later start can retry. " +
                                resumed.message()));
            log_.error("Recovery skipped session " + session.id + ": " + resumed.message());
            continue;
        }

        // The only case with genuinely nothing to undo is a journal that has
        // no mutation records at all -- the crash landed between `begin` and
        // `append_all`, before any pre-state was durable and therefore before
        // anything could have been applied.
        //
        // Deciding this on `applied_count() == 0` instead was wrong, and
        // wrong in the most damaging direction. A status mark is written after
        // the change it describes, so a process that died between the first
        // apply and its mark leaves a journal reporting zero applied
        // mutations and a machine that has already been modified. Recovery
        // would report a clean run and restore nothing.
        if (session.mutations.empty()) {
            report.sessions_recovered++;
            static_cast<void>(journal_.commit(SessionStatus::Recovered));
            report.results.push_back(
                ActionResult::ok("recovery",
                                 "Session " + session.id +
                                     " crashed before any pre-state was durable; "
                                     "nothing to undo")
                    .with_new("clean"));
            continue;
        }

        log_.warning("Recovering session " + session.id + " with " +
                     std::to_string(session.mutations.size()) +
                     " journaled mutation(s), " +
                     std::to_string(session.applied_count()) + " marked applied");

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
