#include "zerphyx/core/services/transaction.hpp"

#include <algorithm>
#include <utility>

namespace zerphyx::core {

bool AdapterRegistry::covers(const std::vector<Mutation>& plan,
                             std::vector<MutationKind>& missing) const {
    missing.clear();
    for (const auto& mutation : plan) {
        if (find(mutation.kind) == nullptr &&
            std::find(missing.begin(), missing.end(), mutation.kind) == missing.end()) {
            missing.push_back(mutation.kind);
        }
    }
    return missing.empty();
}

Transaction::Transaction(const AdapterRegistry& adapters, IJournal& journal, ILogSink& log,
                         IClock& clock)
    : adapters_{adapters}, journal_{journal}, log_{log}, clock_{clock} {}

// ---------------------------------------------------------------------------
// Phase 2 -- capture. Read-only by contract.
// ---------------------------------------------------------------------------
ActionResult Transaction::capture_all(std::vector<Mutation>& plan,
                                      std::vector<ActionResult>& results) {
    for (auto& mutation : plan) {
        auto* adapter = adapters_.find(mutation.kind);
        if (adapter == nullptr) {
            return ActionResult::fail("capture", std::string{"no adapter registered for "} +
                                                     to_string(mutation.kind));
        }

        ActionResult result = adapter->capture(mutation);
        results.push_back(result);
        if (!result.success()) {
            // Capture failed, so we cannot guarantee we know how to undo this
            // mutation. Abort before the journal exists -- nothing has been
            // written and nothing has been changed.
            return ActionResult::fail("capture", "Failed to capture pre-state for '" +
                                                     mutation.target + "': " +
                                                     result.message());
        }
        mutation.status = MutationStatus::Captured;
    }
    return ActionResult::ok("capture", "Captured pre-state for all mutations");
}

// ---------------------------------------------------------------------------
// Phase 4 -- apply. Journal is durable from here on.
// ---------------------------------------------------------------------------
bool Transaction::apply_all(std::vector<Mutation>& plan,
                            std::vector<ActionResult>& results) {
    for (std::size_t i = 0; i < plan.size(); ++i) {
        auto& mutation = plan[i];

        // A ProcessPriority entry with no PID means no game was running at
        // activation time. It is skipped, not failed -- the watcher applies
        // priority later when a game starts.
        if (mutation.kind == MutationKind::ProcessPriority && mutation.target.empty()) {
            results.push_back(ActionResult::ok(
                "process_priority", "No game process detected; priority mutation skipped"));
            continue;
        }

        auto* adapter = adapters_.find(mutation.kind);
        ActionResult result = adapter->apply(mutation);
        results.push_back(result);

        if (!result.success()) {
            mutation.status = MutationStatus::Failed;
            static_cast<void>(journal_.mark(i, MutationStatus::Failed));
            log_.error("Apply failed for '" + mutation.target + "': " + result.message());
            return false;
        }

        mutation.status = MutationStatus::Applied;

        // Durable after EVERY apply. If the process dies on the next
        // instruction, recovery must know this one landed.
        ActionResult marked = journal_.mark(i, MutationStatus::Applied);
        if (!marked.success()) {
            results.push_back(marked);
            log_.error("Journal mark failed after applying '" + mutation.target +
                       "'; treating as transaction failure");
            return false;
        }
    }
    return true;
}

// ---------------------------------------------------------------------------
// Phase 5 -- verify.
// ---------------------------------------------------------------------------
bool Transaction::verify_all(std::vector<Mutation>& plan,
                             std::vector<ActionResult>& results) {
    for (std::size_t i = 0; i < plan.size(); ++i) {
        auto& mutation = plan[i];
        if (mutation.status != MutationStatus::Applied) {
            continue;
        }

        auto* adapter = adapters_.find(mutation.kind);
        ActionResult result = adapter->verify(mutation);
        results.push_back(result);

        if (!result.success()) {
            mutation.status = MutationStatus::Failed;
            static_cast<void>(journal_.mark(i, MutationStatus::Failed));
            log_.error("Verify failed for '" + mutation.target + "': " + result.message());
            return false;
        }

        mutation.status = MutationStatus::Verified;

        // A failed Verified mark is deliberately NOT fatal, and this is the
        // one place in the transaction where a journal write may fail without
        // aborting.
        //
        // The reasoning: the journal still says Applied. If the process dies
        // now, recovery reverts a mutation that was actually fine -- pessimistic
        // but correct. Aborting instead would roll back a fully applied and
        // verified optimization for no safety gain.
        //
        // It is logged rather than discarded, because a journal that cannot
        // write here will probably also fail to commit, and that IS fatal.
        ActionResult marked = journal_.mark(i, MutationStatus::Verified);
        if (!marked.success()) {
            results.push_back(marked);
            log_.warning("Could not journal Verified for '" + mutation.target +
                         "'; journal remains at Applied (recoverable). " +
                         marked.message());
        }
    }
    return true;
}

// ---------------------------------------------------------------------------
// Rollback -- reverse order, every applied mutation.
// ---------------------------------------------------------------------------
bool Transaction::rollback(std::vector<Mutation>& plan,
                           std::vector<ActionResult>& results, RollbackScope scope) {
    bool complete = true;

    // Reverse order: the last thing applied is the first thing undone.
    for (std::size_t i = plan.size(); i-- > 0;) {
        auto& mutation = plan[i];
        const bool revert_this = scope == RollbackScope::Pessimistic
                                     ? mutation.may_be_live()
                                     : mutation.is_applied();
        if (!revert_this) {
            continue;
        }

        auto* adapter = adapters_.find(mutation.kind);
        if (adapter == nullptr) {
            complete = false;
            results.push_back(ActionResult::fail(
                "rollback", std::string{"no adapter to revert "} + to_string(mutation.kind)));
            continue;
        }

        ActionResult result = adapter->revert(mutation);
        results.push_back(result);

        if (result.success()) {
            mutation.status = MutationStatus::Reverted;
            static_cast<void>(journal_.mark(i, MutationStatus::Reverted));
        } else {
            // Keep going. One failed revert must not strand the remaining
            // mutations -- partial restoration beats none, and the failure is
            // reported so the user can act.
            complete = false;
            mutation.status = MutationStatus::Failed;
            static_cast<void>(journal_.mark(i, MutationStatus::Failed));
            log_.error("Rollback failed for '" + mutation.target + "': " + result.message());
        }
    }

    return complete;
}

// ---------------------------------------------------------------------------
// run -- all six phases
// ---------------------------------------------------------------------------
TransactionOutcome Transaction::run(std::vector<Mutation> plan,
                                    const std::string& profile_name) {
    TransactionOutcome outcome;
    outcome.session.id = clock_.new_session_id();
    outcome.session.profile_name = profile_name;
    outcome.session.started_unix = clock_.now_unix();

    // Phase 1 already happened (PolicyEngine). Confirm we can execute it all
    // before touching anything.
    std::vector<MutationKind> missing;
    if (!adapters_.covers(plan, missing)) {
        std::string kinds;
        for (const auto& kind : missing) {
            if (!kinds.empty()) {
                kinds += ", ";
            }
            kinds += to_string(kind);
        }
        outcome.results.push_back(
            ActionResult::fail("plan", "No adapter registered for: " + kinds));
        outcome.session.status = SessionStatus::Failed;
        return outcome;
    }

    // Phase 2 -- capture. Nothing is durable and nothing has changed, so any
    // failure here is a clean abort.
    ActionResult captured = capture_all(plan, outcome.results);
    if (!captured.success()) {
        outcome.results.push_back(captured);
        outcome.session.status = SessionStatus::Failed;
        outcome.session.mutations = std::move(plan);
        log_.error("Capture failed; aborting before journal. Nothing was changed.");
        return outcome;
    }

    // Phase 3 -- persist. THE POINT OF NO RETURN.
    ActionResult began = journal_.begin(outcome.session.id, profile_name);
    if (!began.success()) {
        outcome.results.push_back(began);
        outcome.session.status = SessionStatus::Failed;
        outcome.session.mutations = std::move(plan);
        log_.error("Journal begin failed; aborting. Nothing was changed.");
        return outcome;
    }

    ActionResult appended = journal_.append_all(plan);
    if (!appended.success()) {
        outcome.results.push_back(appended);
        static_cast<void>(journal_.commit(SessionStatus::Failed));
        outcome.session.status = SessionStatus::Failed;
        outcome.session.mutations = std::move(plan);
        log_.error("Journal append failed; aborting. Nothing was changed.");
        return outcome;
    }

    log_.info("Journal durable for session " + outcome.session.id +
              "; beginning apply phase");

    // Phases 4 and 5.
    const bool applied = apply_all(plan, outcome.results);
    const bool verified = applied && verify_all(plan, outcome.results);

    if (!applied || !verified) {
        outcome.rolled_back = true;
        outcome.rollback_complete =
            rollback(plan, outcome.results, RollbackScope::AppliedOnly);
        outcome.success = false;
        outcome.session.status = SessionStatus::Failed;
        outcome.session.mutations = std::move(plan);

        static_cast<void>(journal_.commit(SessionStatus::Failed));

        outcome.results.push_back(
            outcome.rollback_complete
                ? ActionResult::fail("transaction",
                                     "Optimization aborted; rollback completed. "
                                     "System restored to pre-transaction state.")
                : ActionResult::fail("transaction",
                                     "Optimization aborted and rollback FAILED. "
                                     "Manual verification required."));
        return outcome;
    }

    // Phase 6 -- commit.
    ActionResult committed = journal_.commit(SessionStatus::Committed);
    outcome.results.push_back(committed);

    if (!committed.success()) {
        // Reporting failure while leaving the system modified would break the
        // all-or-nothing guarantee: the user is told it failed, but every
        // mutation is still in place until the next service start replays the
        // uncommitted journal. Roll back now instead.
        //
        // The journal stays uncommitted, so recovery will still find it -- but
        // by then every mutation is marked Reverted and replay is a no-op.
        log_.error("Journal commit failed; rolling back to preserve "
                   "all-or-nothing. " +
                   committed.message());

        outcome.rolled_back = true;
        outcome.rollback_complete =
            rollback(plan, outcome.results, RollbackScope::AppliedOnly);
        outcome.success = false;
        outcome.session.status = SessionStatus::Failed;
        outcome.session.mutations = std::move(plan);

        outcome.results.push_back(
            outcome.rollback_complete
                ? ActionResult::fail("transaction",
                                     "Could not commit the journal; rollback completed. "
                                     "System restored to pre-transaction state.")
                : ActionResult::fail("transaction",
                                     "Could not commit the journal and rollback FAILED. "
                                     "Manual verification required."));
        return outcome;
    }

    outcome.success = true;
    outcome.session.status = SessionStatus::Committed;
    outcome.session.mutations = std::move(plan);

    log_.info("Transaction committed for session " + outcome.session.id);
    return outcome;
}

// ---------------------------------------------------------------------------
// revert_session -- deliberate rollback, and the recovery path
// ---------------------------------------------------------------------------
// Always pessimistic, because every caller of this reaches it with a session
// reconstructed from a journal rather than from live memory. A journal's last
// status mark is written after the change it describes, so a session that
// crashed can always be one step further along than it admits: the machine
// was modified, the mark never reached the disk.
//
// Trusting the recorded status here left the very first mutation of a
// transaction permanently applied when the process died between its apply and
// its mark -- recovery reported success and changed nothing. The crash tier
// catches it at boundary 6 of 30.
TransactionOutcome Transaction::revert_session(OptimizationSession session) {
    TransactionOutcome outcome;
    outcome.session = std::move(session);
    outcome.rolled_back = true;

    log_.info("Reverting session " + outcome.session.id + " (" +
              std::to_string(outcome.session.applied_count()) +
              " marked applied; reverting every mutation that could be live)");

    outcome.rollback_complete =
        rollback(outcome.session.mutations, outcome.results, RollbackScope::Pessimistic);
    outcome.success = outcome.rollback_complete;
    outcome.session.status =
        outcome.rollback_complete ? SessionStatus::Restored : SessionStatus::Failed;

    ActionResult committed = journal_.commit(outcome.session.status);
    outcome.results.push_back(committed);
    if (!committed.success()) {
        outcome.success = false;
    }

    outcome.results.push_back(
        outcome.rollback_complete
            ? ActionResult::ok("restore", "Restoration completed successfully.")
            : ActionResult::fail("restore",
                                 "Restoration failed. Manual verification is required."));
    return outcome;
}

}  // namespace zerphyx::core
