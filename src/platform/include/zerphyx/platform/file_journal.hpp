// Durable write-ahead journal on disk.
//
// Implements IJournal using the platform-free JournalCodec for framing and
// Win32 for the one thing that cannot be done portably: making a write
// actually reach stable storage.
//
// No std::ofstream anywhere. A buffered stream will happily report success
// for bytes that are still in user space, which would make the entire
// write-ahead guarantee a lie.
#pragma once

#include <filesystem>
#include <string>
#include <vector>

#include "zerphyx/core/ports/i_journal.hpp"
#include "zerphyx/core/services/journal_codec.hpp"

namespace zerphyx::platform {

// %ProgramData%\Zerphyx\journal by default.
//
// Not %APPDATA%: the service runs as LocalSystem and has no meaningful user
// profile. This is a breaking change from v1 and the installer migrates it.
[[nodiscard]] std::filesystem::path default_journal_directory();

class FileJournal final : public core::IJournal {
public:
    explicit FileJournal(std::filesystem::path directory = default_journal_directory());
    ~FileJournal() override;

    FileJournal(const FileJournal&) = delete;
    FileJournal& operator=(const FileJournal&) = delete;
    FileJournal(FileJournal&&) = delete;
    FileJournal& operator=(FileJournal&&) = delete;

    [[nodiscard]] core::ActionResult begin(const std::string& session_id,
                                           const std::string& profile_name) override;
    [[nodiscard]] core::ActionResult append_all(
        const std::vector<core::Mutation>& mutations) override;
    [[nodiscard]] core::ActionResult mark(std::size_t index,
                                          core::MutationStatus status) override;
    [[nodiscard]] core::ActionResult resume(const std::string& session_id) override;
    [[nodiscard]] core::ActionResult commit(core::SessionStatus final_status) override;
    [[nodiscard]] std::vector<core::OptimizationSession> load_incomplete() override;

    [[nodiscard]] const std::filesystem::path& directory() const noexcept {
        return directory_;
    }
    [[nodiscard]] std::filesystem::path current_path() const;

    // Retention: keeps the newest `keep` journals, deletes the rest. Only
    // committed journals are ever eligible -- an uncommitted one still
    // describes a machine that may need rolling back.
    [[nodiscard]] std::size_t prune(std::size_t keep = 20);

private:
    [[nodiscard]] core::ActionResult write_durable(const core::Bytes& bytes,
                                                   const char* action);
    void close();

    std::filesystem::path directory_;
    std::string session_id_;
    void* handle_{nullptr};  // HANDLE, kept opaque so this header stays Win32-free
    std::uint16_t seq_{0};
};

}  // namespace zerphyx::platform
