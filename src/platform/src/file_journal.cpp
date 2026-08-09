#include "zerphyx/platform/file_journal.hpp"

#include <algorithm>
#include <system_error>

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <shlobj.h>

namespace zerphyx::platform {
namespace {

using core::ActionResult;
using core::Bytes;

constexpr const char* kJournalExtension = ".zjl";

[[nodiscard]] std::string last_error_text(DWORD code) {
    char* buffer = nullptr;
    const DWORD length = FormatMessageA(
        FORMAT_MESSAGE_ALLOCATE_BUFFER | FORMAT_MESSAGE_FROM_SYSTEM |
            FORMAT_MESSAGE_IGNORE_INSERTS,
        nullptr, code, MAKELANGID(LANG_NEUTRAL, SUBLANG_DEFAULT),
        reinterpret_cast<char*>(&buffer), 0, nullptr);

    std::string message =
        (length != 0 && buffer != nullptr)
            ? std::string{buffer, length}
            : std::string{"unknown error"};
    if (buffer != nullptr) {
        LocalFree(buffer);
    }
    while (!message.empty() && (message.back() == '\n' || message.back() == '\r')) {
        message.pop_back();
    }
    return message + " (0x" + [code] {
        char hex[16]{};
        std::snprintf(hex, sizeof(hex), "%08lX", static_cast<unsigned long>(code));
        return std::string{hex};
    }() + ")";
}

[[nodiscard]] HANDLE as_handle(void* pointer) {
    return pointer == nullptr ? INVALID_HANDLE_VALUE : static_cast<HANDLE>(pointer);
}

// A session id becomes a file name, so it must not be able to escape the
// journal directory. Only [A-Za-z0-9_-] survives; everything else becomes '_'.
//
// '.' is deliberately excluded even though it is a legal filename character.
// Replacing separators alone already prevents traversal -- "../../evil" would
// become ".._.._evil", which stays inside the directory -- but a name
// containing ".." is a smell that invites a second look at every layer that
// handles it later. Session ids are UUIDs; they never need a dot.
constexpr std::size_t kMaxSessionIdLength = 128;

[[nodiscard]] std::string sanitize(const std::string& session_id) {
    std::string safe;
    safe.reserve(std::min(session_id.size(), kMaxSessionIdLength));

    for (const char ch : session_id) {
        if (safe.size() >= kMaxSessionIdLength) {
            break;  // keep the final path well clear of MAX_PATH
        }
        const bool allowed = (ch >= 'a' && ch <= 'z') || (ch >= 'A' && ch <= 'Z') ||
                             (ch >= '0' && ch <= '9') || ch == '-' || ch == '_';
        safe.push_back(allowed ? ch : '_');
    }

    if (safe.empty()) {
        safe = "unnamed";
    }
    return safe;
}

[[nodiscard]] Bytes read_whole_file(const std::filesystem::path& path) {
    const HANDLE file =
        CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE,
                    nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (file == INVALID_HANDLE_VALUE) {
        return {};
    }

    Bytes contents;
    std::uint8_t buffer[64 * 1024];
    DWORD read = 0;
    while (ReadFile(file, buffer, sizeof(buffer), &read, nullptr) && read > 0) {
        contents.insert(contents.end(), buffer, buffer + read);
    }
    CloseHandle(file);
    return contents;
}

}  // namespace

std::filesystem::path default_journal_directory() {
    PWSTR raw = nullptr;
    // FOLDERID_ProgramData -- machine-wide, reachable by a LocalSystem service.
    if (SUCCEEDED(SHGetKnownFolderPath(FOLDERID_ProgramData, 0, nullptr, &raw))) {
        std::filesystem::path base{raw};
        CoTaskMemFree(raw);
        return base / "Zerphyx" / "journal";
    }
    if (raw != nullptr) {
        CoTaskMemFree(raw);
    }
    return std::filesystem::path{"C:\\ProgramData"} / "Zerphyx" / "journal";
}

FileJournal::FileJournal(std::filesystem::path directory)
    : directory_{std::move(directory)} {
    std::error_code ec;
    std::filesystem::create_directories(directory_, ec);
}

FileJournal::~FileJournal() { close(); }

void FileJournal::close() {
    if (handle_ != nullptr) {
        CloseHandle(as_handle(handle_));
        handle_ = nullptr;
    }
}

std::filesystem::path FileJournal::current_path() const {
    if (session_id_.empty()) {
        return {};
    }
    return directory_ / (sanitize(session_id_) + kJournalExtension);
}

ActionResult FileJournal::write_durable(const Bytes& bytes, const char* action) {
    if (handle_ == nullptr) {
        return ActionResult::fail(action, "journal is not open");
    }

    const std::uint8_t* cursor = bytes.data();
    std::size_t remaining = bytes.size();

    // WriteFile may write fewer bytes than asked. Looping is not optional.
    while (remaining > 0) {
        DWORD written = 0;
        const DWORD chunk =
            static_cast<DWORD>(std::min<std::size_t>(remaining, 1024U * 1024U));
        if (!WriteFile(as_handle(handle_), cursor, chunk, &written, nullptr)) {
            return ActionResult::fail(action,
                                      "WriteFile failed: " + last_error_text(GetLastError()));
        }
        if (written == 0) {
            return ActionResult::fail(action, "WriteFile wrote 0 bytes");
        }
        cursor += written;
        remaining -= written;
    }

    // The line between "written" and "durable". Without this the bytes may sit
    // in the OS cache and vanish on power loss -- which is precisely the
    // failure this journal exists to survive.
    if (!FlushFileBuffers(as_handle(handle_))) {
        return ActionResult::fail(action,
                                  "FlushFileBuffers failed: " +
                                      last_error_text(GetLastError()));
    }

    return ActionResult::ok(action, "durable");
}

ActionResult FileJournal::begin(const std::string& session_id,
                                const std::string& profile_name) {
    close();
    session_id_ = session_id;
    seq_ = 0;

    std::error_code ec;
    std::filesystem::create_directories(directory_, ec);

    const std::filesystem::path path = current_path();

    // CREATE_NEW, not CREATE_ALWAYS: silently truncating an existing journal
    // would destroy the pre-state of a session that may still need rollback.
    // FILE_FLAG_WRITE_THROUGH pairs with FlushFileBuffers to bypass the
    // write cache.
    const HANDLE file = CreateFileW(path.c_str(), GENERIC_WRITE, FILE_SHARE_READ, nullptr,
                                    CREATE_NEW,
                                    FILE_ATTRIBUTE_NORMAL | FILE_FLAG_WRITE_THROUGH,
                                    nullptr);
    if (file == INVALID_HANDLE_VALUE) {
        const DWORD error = GetLastError();
        return ActionResult::fail(
            "journal_begin",
            "could not create journal at " + path.string() + ": " + last_error_text(error));
    }
    handle_ = file;

    core::JournalHeader header;
    header.started_unix = 0;
    header.session_id = session_id;
    header.profile_name = profile_name;

    ActionResult result = write_durable(core::JournalCodec::encode_header(header),
                                        "journal_begin");
    if (!result.success()) {
        close();
        return result;
    }
    return ActionResult::ok("journal_begin", "journal opened at " + path.string())
        .with_new(path.string());
}

ActionResult FileJournal::append_all(const std::vector<core::Mutation>& mutations) {
    Bytes payload;
    for (const auto& mutation : mutations) {
        const Bytes record = core::JournalCodec::encode_mutation(seq_++, mutation);
        payload.insert(payload.end(), record.begin(), record.end());
    }

    // One write, one flush. Every pre-state becomes durable together, so
    // there is no window where half the plan is recoverable.
    ActionResult result = write_durable(payload, "journal_append");
    if (!result.success()) {
        return result;
    }
    return ActionResult::ok("journal_append",
                            std::to_string(mutations.size()) + " mutations are durable");
}

ActionResult FileJournal::mark(std::size_t index, core::MutationStatus status) {
    ActionResult result =
        write_durable(core::JournalCodec::encode_status_mark(seq_++, index, status),
                      "journal_mark");
    if (!result.success()) {
        return result;
    }
    return ActionResult::ok("journal_mark",
                            "mutation " + std::to_string(index) + " -> " +
                                core::to_string(status));
}

ActionResult FileJournal::resume(const std::string& session_id) {
    close();
    session_id_ = session_id;
    seq_ = 0;

    const std::filesystem::path path = current_path();

    std::error_code ec;
    if (!std::filesystem::exists(path, ec)) {
        session_id_.clear();
        return ActionResult::fail("journal_resume",
                                  "no journal at " + path.string() + " to resume");
    }

    // Decode before opening for write. We need two things from the existing
    // contents: where the readable records end, and how many there were.
    const core::DecodedJournal decoded = core::JournalCodec::decode(read_whole_file(path));
    if (decoded.header.session_id.empty()) {
        session_id_.clear();
        return ActionResult::fail("journal_resume",
                                  "journal at " + path.string() + " has no usable header");
    }
    if (decoded.committed) {
        session_id_.clear();
        return ActionResult::fail("journal_resume",
                                  "session " + session_id + " is already committed");
    }

    // OPEN_EXISTING, never CREATE_*: resuming a journal that is not there must
    // fail loudly rather than silently start an empty one, which would look
    // like a session with nothing to undo.
    const HANDLE file = CreateFileW(path.c_str(), GENERIC_WRITE, FILE_SHARE_READ, nullptr,
                                    OPEN_EXISTING,
                                    FILE_ATTRIBUTE_NORMAL | FILE_FLAG_WRITE_THROUGH,
                                    nullptr);
    if (file == INVALID_HANDLE_VALUE) {
        const DWORD error = GetLastError();
        session_id_.clear();
        return ActionResult::fail("journal_resume", "could not open " + path.string() + ": " +
                                                        last_error_text(error));
    }
    handle_ = file;

    // Cut the torn tail off before appending anything.
    //
    // A crash during a write leaves a partial record. Appending after it would
    // put the recovery marks and the commit record behind bytes the decoder
    // stops at -- so the next start would read the journal as uncommitted
    // again and replay the whole session a second time. Truncating here is
    // what makes recovery converge.
    LARGE_INTEGER position{};
    position.QuadPart = static_cast<LONGLONG>(decoded.valid_bytes);
    if (SetFilePointerEx(as_handle(handle_), position, nullptr, FILE_BEGIN) == 0 ||
        SetEndOfFile(as_handle(handle_)) == 0) {
        const DWORD error = GetLastError();
        close();
        session_id_.clear();
        return ActionResult::fail("journal_resume",
                                  "could not truncate " + path.string() + " to " +
                                      std::to_string(decoded.valid_bytes) +
                                      " bytes: " + last_error_text(error));
    }

    // Continue the sequence rather than restarting it, so a resumed journal
    // does not end up with two records numbered 0.
    seq_ = static_cast<std::uint16_t>(decoded.record_count);

    return ActionResult::ok("journal_resume",
                            "resumed " + path.string() + " at " +
                                std::to_string(decoded.valid_bytes) + " bytes" +
                                (decoded.truncated
                                     ? " (discarded torn tail: " + decoded.truncation_reason + ")"
                                     : ""));
}

ActionResult FileJournal::commit(core::SessionStatus final_status) {
    ActionResult result =
        write_durable(core::JournalCodec::encode_commit(seq_++, final_status),
                      "journal_commit");
    close();
    if (!result.success()) {
        return result;
    }
    return ActionResult::ok("journal_commit",
                            std::string{"session closed as "} +
                                core::to_string(final_status));
}

std::vector<core::OptimizationSession> FileJournal::load_incomplete() {
    std::vector<core::OptimizationSession> incomplete;

    std::error_code ec;
    if (!std::filesystem::exists(directory_, ec)) {
        return incomplete;
    }

    for (const auto& entry : std::filesystem::directory_iterator{directory_, ec}) {
        if (ec || !entry.is_regular_file(ec) ||
            entry.path().extension() != kJournalExtension) {
            continue;
        }

        // Skip the journal this instance currently holds open.
        if (handle_ != nullptr && entry.path() == current_path()) {
            continue;
        }

        const core::DecodedJournal decoded =
            core::JournalCodec::decode(read_whole_file(entry.path()));

        // A committed journal describes a finished session. Nothing to do.
        if (decoded.committed) {
            continue;
        }

        // No usable header means nothing actionable -- and, importantly, no
        // pre-state to restore. Leave the file for inspection rather than
        // pretending to recover from it.
        if (decoded.header.session_id.empty()) {
            continue;
        }

        core::OptimizationSession session;
        session.id = decoded.header.session_id;
        session.profile_name = decoded.header.profile_name;
        session.started_unix = decoded.header.started_unix;
        session.status = core::SessionStatus::Crashed;
        session.mutations = decoded.mutations;
        incomplete.push_back(std::move(session));
    }

    return incomplete;
}

std::size_t FileJournal::prune(std::size_t keep) {
    std::error_code ec;
    if (!std::filesystem::exists(directory_, ec)) {
        return 0;
    }

    struct Candidate {
        std::filesystem::path path;
        std::filesystem::file_time_type written;
    };
    std::vector<Candidate> candidates;

    for (const auto& entry : std::filesystem::directory_iterator{directory_, ec}) {
        if (ec || !entry.is_regular_file(ec) ||
            entry.path().extension() != kJournalExtension) {
            continue;
        }

        // Only committed journals are eligible. An uncommitted one still
        // describes a machine that may need rolling back; deleting it would
        // destroy the only record of how to undo the changes.
        const core::DecodedJournal decoded =
            core::JournalCodec::decode(read_whole_file(entry.path()));
        if (!decoded.committed) {
            continue;
        }

        candidates.push_back({entry.path(), std::filesystem::last_write_time(entry, ec)});
    }

    if (candidates.size() <= keep) {
        return 0;
    }

    std::sort(candidates.begin(), candidates.end(),
              [](const Candidate& a, const Candidate& b) { return a.written > b.written; });

    std::size_t removed = 0;
    for (std::size_t i = keep; i < candidates.size(); ++i) {
        if (std::filesystem::remove(candidates[i].path, ec)) {
            ++removed;
        }
    }
    return removed;
}

}  // namespace zerphyx::platform
