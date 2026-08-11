// The .zjl wire format -- pure, no I/O.
//
// Deliberately split from the file journal. The durability primitive
// (WriteFile + FlushFileBuffers) is Win32 and can only be tested on a real
// machine, but the *format* -- framing, CRC, truncation, corruption handling
// -- is where the subtle bugs live. Keeping it here makes it testable in the
// unit tier, on any OS, in milliseconds.
//
// Layout:
//   Header  : "ZRPX" | u16 version | u16 flags | u64 started_unix
//             | str session_id | str profile_name
//   Record* : u32 payload_len | u16 type | u16 seq | payload | u32 crc32c
//   (commit is just a record with type == Commit)
//
// All integers little-endian. Strings are u32 length + UTF-8 bytes.
// The CRC covers type, seq and payload -- not the length prefix, which is
// what lets a torn write be detected rather than trusted.
#pragma once

#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <vector>

#include "zerphyx/core/domain/mutation.hpp"
#include "zerphyx/core/domain/optimization_session.hpp"

namespace zerphyx::core {

using Bytes = std::vector<std::uint8_t>;

inline constexpr std::uint32_t kJournalMagic = 0x5850525A;  // "ZRPX" LE
inline constexpr std::uint16_t kJournalVersion = 1;

enum class RecordType : std::uint16_t {
    Mutation = 1,   // a planned mutation with its captured pre-state
    StatusMark = 2, // mutation `index` moved to `status`
    Commit = 3,     // session closed with a final status
};

// CRC-32C (Castagnoli). Table-driven and portable -- no SSE4.2 dependency, so
// the same implementation runs in CI on any architecture.
[[nodiscard]] std::uint32_t crc32c(const std::uint8_t* data, std::size_t length,
                                   std::uint32_t seed = 0);

struct JournalHeader {
    std::uint16_t version{kJournalVersion};
    std::uint16_t flags{0};
    std::int64_t started_unix{0};
    std::string session_id;
    std::string profile_name;
};

// Outcome of scanning a journal file.
struct DecodedJournal {
    JournalHeader header;
    std::vector<Mutation> mutations;
    bool committed{false};
    SessionStatus final_status{SessionStatus::Crashed};

    // Bytes consumed before the first unreadable record. A file that was cut
    // mid-write decodes everything up to that point and reports where it
    // stopped, rather than being rejected wholesale -- losing a whole journal
    // to one torn tail record would mean losing the ability to roll back.
    std::size_t valid_bytes{0};

    // Records successfully decoded, of every type. Used by a journal that
    // reopens a crashed file to continue its sequence numbering instead of
    // restarting at zero and producing duplicate seq values in one file.
    std::size_t record_count{0};
    bool truncated{false};
    std::string truncation_reason;
};

class JournalCodec {
public:
    [[nodiscard]] static Bytes encode_header(const JournalHeader& header);
    [[nodiscard]] static Bytes encode_mutation(std::uint16_t seq, const Mutation& mutation);
    [[nodiscard]] static Bytes encode_status_mark(std::uint16_t seq, std::size_t index,
                                                  MutationStatus status);
    [[nodiscard]] static Bytes encode_commit(std::uint16_t seq, SessionStatus status);

    // Scans a whole journal. Never throws and never reads past `bytes`.
    // A malformed or CRC-failing record ends the scan; everything before it
    // is returned intact.
    [[nodiscard]] static DecodedJournal decode(const Bytes& bytes);
};

}  // namespace zerphyx::core
