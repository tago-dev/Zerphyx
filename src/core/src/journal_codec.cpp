#include "zerphyx/core/services/journal_codec.hpp"

#include <array>
#include <cstring>

namespace zerphyx::core {
namespace {

//------------------------------------------------------------------------------
// CRC-32C (Castagnoli), polynomial 0x1EDC6F41, reflected as 0x82F63B78.
//------------------------------------------------------------------------------
[[nodiscard]] std::array<std::uint32_t, 256> build_crc_table() {
    std::array<std::uint32_t, 256> table{};
    for (std::uint32_t i = 0; i < 256; ++i) {
        std::uint32_t value = i;
        for (int bit = 0; bit < 8; ++bit) {
            value = (value & 1U) ? ((value >> 1U) ^ 0x82F63B78U) : (value >> 1U);
        }
        table[i] = value;
    }
    return table;
}

//------------------------------------------------------------------------------
// Little-endian primitives
//------------------------------------------------------------------------------
void put_u8(Bytes& out, std::uint8_t value) { out.push_back(value); }

void put_u16(Bytes& out, std::uint16_t value) {
    out.push_back(static_cast<std::uint8_t>(value & 0xFFU));
    out.push_back(static_cast<std::uint8_t>((value >> 8U) & 0xFFU));
}

void put_u32(Bytes& out, std::uint32_t value) {
    for (int shift = 0; shift < 32; shift += 8) {
        out.push_back(static_cast<std::uint8_t>((value >> shift) & 0xFFU));
    }
}

void put_u64(Bytes& out, std::uint64_t value) {
    for (int shift = 0; shift < 64; shift += 8) {
        out.push_back(static_cast<std::uint8_t>((value >> shift) & 0xFFU));
    }
}

void put_string(Bytes& out, const std::string& value) {
    put_u32(out, static_cast<std::uint32_t>(value.size()));
    out.insert(out.end(), value.begin(), value.end());
}

// A bounds-checked cursor. Every read is validated against the end of the
// buffer, so a truncated file can never cause an out-of-range read -- the
// scan simply reports that it ran out of data.
class Cursor {
public:
    Cursor(const std::uint8_t* data, std::size_t size) : data_{data}, size_{size} {}

    [[nodiscard]] std::size_t offset() const noexcept { return offset_; }
    [[nodiscard]] std::size_t remaining() const noexcept { return size_ - offset_; }
    [[nodiscard]] bool ok() const noexcept { return ok_; }

    [[nodiscard]] bool has(std::size_t count) const noexcept { return remaining() >= count; }

    [[nodiscard]] std::uint8_t u8() {
        if (!has(1)) {
            ok_ = false;
            return 0;
        }
        return data_[offset_++];
    }

    [[nodiscard]] std::uint16_t u16() {
        if (!has(2)) {
            ok_ = false;
            return 0;
        }
        const auto value = static_cast<std::uint16_t>(
            static_cast<std::uint16_t>(data_[offset_]) |
            static_cast<std::uint16_t>(static_cast<std::uint16_t>(data_[offset_ + 1]) << 8U));
        offset_ += 2;
        return value;
    }

    [[nodiscard]] std::uint32_t u32() {
        if (!has(4)) {
            ok_ = false;
            return 0;
        }
        std::uint32_t value = 0;
        for (int i = 0; i < 4; ++i) {
            value |= static_cast<std::uint32_t>(data_[offset_ + static_cast<std::size_t>(i)])
                     << (8 * i);
        }
        offset_ += 4;
        return value;
    }

    [[nodiscard]] std::uint64_t u64() {
        if (!has(8)) {
            ok_ = false;
            return 0;
        }
        std::uint64_t value = 0;
        for (int i = 0; i < 8; ++i) {
            value |= static_cast<std::uint64_t>(data_[offset_ + static_cast<std::size_t>(i)])
                     << (8 * i);
        }
        offset_ += 8;
        return value;
    }

    [[nodiscard]] std::string str() {
        const std::uint32_t length = u32();
        if (!ok_ || !has(length)) {
            ok_ = false;
            return {};
        }
        std::string value(reinterpret_cast<const char*>(data_ + offset_), length);
        offset_ += length;
        return value;
    }

    [[nodiscard]] const std::uint8_t* raw(std::size_t count) {
        if (!has(count)) {
            ok_ = false;
            return nullptr;
        }
        const std::uint8_t* pointer = data_ + offset_;
        offset_ += count;
        return pointer;
    }

private:
    const std::uint8_t* data_;
    std::size_t size_;
    std::size_t offset_{0};
    bool ok_{true};
};

//------------------------------------------------------------------------------
// MutationValue: tag byte + payload
//------------------------------------------------------------------------------
constexpr std::uint8_t kTagAbsent = 0;
constexpr std::uint8_t kTagU32 = 1;
constexpr std::uint8_t kTagString = 2;
constexpr std::uint8_t kTagStringList = 3;

void put_value(Bytes& out, const MutationValue& value) {
    if (std::holds_alternative<std::monostate>(value)) {
        put_u8(out, kTagAbsent);
    } else if (const auto* number = std::get_if<std::uint32_t>(&value)) {
        put_u8(out, kTagU32);
        put_u32(out, *number);
    } else if (const auto* text = std::get_if<std::string>(&value)) {
        put_u8(out, kTagString);
        put_string(out, *text);
    } else {
        const auto& list = std::get<std::vector<std::string>>(value);
        put_u8(out, kTagStringList);
        put_u32(out, static_cast<std::uint32_t>(list.size()));
        for (const auto& item : list) {
            put_string(out, item);
        }
    }
}

[[nodiscard]] MutationValue read_value(Cursor& cursor) {
    switch (cursor.u8()) {
        case kTagAbsent:
            return MutationValue{};
        case kTagU32:
            return MutationValue{cursor.u32()};
        case kTagString:
            return MutationValue{cursor.str()};
        case kTagStringList: {
            const std::uint32_t count = cursor.u32();
            std::vector<std::string> list;
            for (std::uint32_t i = 0; i < count && cursor.ok(); ++i) {
                list.push_back(cursor.str());
            }
            return MutationValue{list};
        }
        default:
            return MutationValue{};
    }
}

//------------------------------------------------------------------------------
// Record framing
//------------------------------------------------------------------------------
[[nodiscard]] Bytes frame(RecordType type, std::uint16_t seq, const Bytes& payload) {
    Bytes body;
    put_u16(body, static_cast<std::uint16_t>(type));
    put_u16(body, seq);
    body.insert(body.end(), payload.begin(), payload.end());

    Bytes record;
    put_u32(record, static_cast<std::uint32_t>(body.size()));
    record.insert(record.end(), body.begin(), body.end());
    put_u32(record, crc32c(body.data(), body.size()));
    return record;
}

[[nodiscard]] bool is_known_kind(std::uint16_t raw) {
    return raw >= 1 && raw <= kMaxMutationKind;
}

[[nodiscard]] bool is_known_status(std::uint16_t raw) { return raw <= 5; }

}  // namespace

//------------------------------------------------------------------------------
std::uint32_t crc32c(const std::uint8_t* data, std::size_t length, std::uint32_t seed) {
    static const std::array<std::uint32_t, 256> table = build_crc_table();

    std::uint32_t crc = ~seed;
    for (std::size_t i = 0; i < length; ++i) {
        crc = table[(crc ^ data[i]) & 0xFFU] ^ (crc >> 8U);
    }
    return ~crc;
}

Bytes JournalCodec::encode_header(const JournalHeader& header) {
    Bytes out;
    put_u32(out, kJournalMagic);
    put_u16(out, header.version);
    put_u16(out, header.flags);
    put_u64(out, static_cast<std::uint64_t>(header.started_unix));
    put_string(out, header.session_id);
    put_string(out, header.profile_name);
    return out;
}

Bytes JournalCodec::encode_mutation(std::uint16_t seq, const Mutation& mutation) {
    Bytes payload;
    put_u16(payload, static_cast<std::uint16_t>(mutation.kind));
    put_u16(payload, static_cast<std::uint16_t>(mutation.status));
    put_u8(payload, mutation.existed_before ? 1U : 0U);
    put_string(payload, mutation.target);
    put_value(payload, mutation.before);
    put_value(payload, mutation.after);
    return frame(RecordType::Mutation, seq, payload);
}

Bytes JournalCodec::encode_status_mark(std::uint16_t seq, std::size_t index,
                                       MutationStatus status) {
    Bytes payload;
    put_u32(payload, static_cast<std::uint32_t>(index));
    put_u16(payload, static_cast<std::uint16_t>(status));
    return frame(RecordType::StatusMark, seq, payload);
}

Bytes JournalCodec::encode_commit(std::uint16_t seq, SessionStatus status) {
    Bytes payload;
    put_u16(payload, static_cast<std::uint16_t>(status));
    return frame(RecordType::Commit, seq, payload);
}

DecodedJournal JournalCodec::decode(const Bytes& bytes) {
    DecodedJournal decoded;
    Cursor cursor{bytes.data(), bytes.size()};

    if (cursor.u32() != kJournalMagic) {
        decoded.truncated = true;
        decoded.truncation_reason = "bad magic: not a Zerphyx journal";
        return decoded;
    }

    decoded.header.version = cursor.u16();
    decoded.header.flags = cursor.u16();
    decoded.header.started_unix = static_cast<std::int64_t>(cursor.u64());
    decoded.header.session_id = cursor.str();
    decoded.header.profile_name = cursor.str();

    if (!cursor.ok()) {
        decoded.truncated = true;
        decoded.truncation_reason = "header is incomplete";
        return decoded;
    }

    if (decoded.header.version != kJournalVersion) {
        decoded.truncated = true;
        decoded.truncation_reason =
            "unsupported journal version " + std::to_string(decoded.header.version);
        return decoded;
    }

    decoded.valid_bytes = cursor.offset();

    // Scan records until one fails to read or fails its CRC. Everything before
    // that point stays usable.
    while (cursor.remaining() > 0) {
        const std::size_t record_start = cursor.offset();

        const std::uint32_t body_length = cursor.u32();
        if (!cursor.ok()) {
            decoded.truncated = true;
            decoded.truncation_reason = "torn length prefix";
            break;
        }

        const std::uint8_t* body = cursor.raw(body_length);
        if (body == nullptr) {
            decoded.truncated = true;
            decoded.truncation_reason = "record body extends past end of file";
            break;
        }

        const std::uint32_t stored_crc = cursor.u32();
        if (!cursor.ok()) {
            decoded.truncated = true;
            decoded.truncation_reason = "torn CRC";
            break;
        }

        if (crc32c(body, body_length) != stored_crc) {
            decoded.truncated = true;
            decoded.truncation_reason = "CRC mismatch at offset " +
                                        std::to_string(record_start);
            break;
        }

        Cursor body_cursor{body, body_length};
        const auto type = static_cast<RecordType>(body_cursor.u16());
        static_cast<void>(body_cursor.u16());  // seq: diagnostic only

        if (type == RecordType::Mutation) {
            Mutation mutation;
            const std::uint16_t raw_kind = body_cursor.u16();
            const std::uint16_t raw_status = body_cursor.u16();

            if (!is_known_kind(raw_kind) || !is_known_status(raw_status)) {
                decoded.truncated = true;
                decoded.truncation_reason = "unknown mutation kind or status";
                break;
            }

            mutation.kind = static_cast<MutationKind>(raw_kind);
            mutation.status = static_cast<MutationStatus>(raw_status);
            mutation.existed_before = body_cursor.u8() != 0;
            mutation.target = body_cursor.str();
            mutation.before = read_value(body_cursor);
            mutation.after = read_value(body_cursor);

            if (!body_cursor.ok()) {
                decoded.truncated = true;
                decoded.truncation_reason = "malformed mutation payload";
                break;
            }
            decoded.mutations.push_back(std::move(mutation));

        } else if (type == RecordType::StatusMark) {
            const std::uint32_t index = body_cursor.u32();
            const std::uint16_t raw_status = body_cursor.u16();

            if (!body_cursor.ok() || !is_known_status(raw_status)) {
                decoded.truncated = true;
                decoded.truncation_reason = "malformed status mark";
                break;
            }
            if (index < decoded.mutations.size()) {
                decoded.mutations[index].status = static_cast<MutationStatus>(raw_status);
            }
            // An out-of-range index is ignored rather than fatal: it can only
            // come from a mark for a mutation record that was itself lost to
            // truncation, and dropping the whole journal over it would be worse.

        } else if (type == RecordType::Commit) {
            const std::uint16_t raw_status = body_cursor.u16();
            if (!body_cursor.ok() || raw_status > 5) {
                decoded.truncated = true;
                decoded.truncation_reason = "malformed commit record";
                break;
            }
            decoded.committed = true;
            decoded.final_status = static_cast<SessionStatus>(raw_status);

        } else {
            decoded.truncated = true;
            decoded.truncation_reason = "unknown record type";
            break;
        }

        ++decoded.record_count;
        decoded.valid_bytes = cursor.offset();
    }

    return decoded;
}

}  // namespace zerphyx::core
