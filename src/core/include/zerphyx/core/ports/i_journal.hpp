// Write-ahead journal -- the fix for v1's defect #2.
//
// In v1 the pre-state lived in adapter instance fields
// (`RegistryAdapter._original_values`). A crash left the session file on
// disk but the recovery path empty, so post-crash rollback was partial in
// practice.
//
// Here the contract is explicitly write-ahead: `begin` + `append_all` must
// be durable (fsync'd) BEFORE the first mutation is applied. Everything
// needed to undo the transaction is on disk before anything is done.
#pragma once

#include <cstddef>
#include <string>
#include <vector>

#include "zerphyx/core/domain/action_result.hpp"
#include "zerphyx/core/domain/mutation.hpp"
#include "zerphyx/core/domain/optimization_session.hpp"

namespace zerphyx::core {

class IJournal {
public:
    virtual ~IJournal() = default;

    IJournal() = default;
    IJournal(const IJournal&) = delete;
    IJournal& operator=(const IJournal&) = delete;
    IJournal(IJournal&&) = delete;
    IJournal& operator=(IJournal&&) = delete;

    // Opens a journal for `session_id`. Must be durable before returning.
    [[nodiscard]] virtual ActionResult begin(const std::string& session_id,
                                             const std::string& profile_name) = 0;

    // Records every mutation with its captured `before`. THIS is the point
    // of no return: once it returns success, the transaction is recoverable
    // even if the process dies on the next instruction.
    //
    // Implementations MUST flush to stable storage before returning success.
    [[nodiscard]] virtual ActionResult append_all(const std::vector<Mutation>& mutations) = 0;

    // Updates the status of mutation `index`. Called after every single
    // apply and every single revert, and must be durable each time --
    // otherwise recovery cannot tell which mutations actually landed.
    [[nodiscard]] virtual ActionResult mark(std::size_t index, MutationStatus status) = 0;

    // Reopens a journal that `load_incomplete()` returned, so recovery can
    // append its own status marks and a closing commit record.
    //
    // Without this the recovery path cannot write at all. A journal object
    // constructed at service start holds no handle for a session that crashed
    // in a previous process, so every `mark` and `commit` during recovery
    // fails, the file never gets a commit record, and `load_incomplete()`
    // returns the same session on every subsequent start -- reverting it
    // again, forever, and stomping any value the user has since set by hand.
    //
    // Implementations must also discard a torn tail before appending:
    // continuing after unreadable bytes would hide the commit record behind
    // them and reproduce exactly the same endless replay.
    [[nodiscard]] virtual ActionResult resume(const std::string& session_id) = 0;

    // Closes the journal. A journal without a commit record is treated as
    // crashed and replayed on next startup.
    [[nodiscard]] virtual ActionResult commit(SessionStatus final_status) = 0;

    // Sessions whose journal has no commit record. Used by RecoveryManager
    // at service start.
    [[nodiscard]] virtual std::vector<OptimizationSession> load_incomplete() = 0;
};

}  // namespace zerphyx::core
