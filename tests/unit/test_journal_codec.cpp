// The .zjl format: framing, CRC, truncation, corruption.
//
// A crashed process leaves a file cut at an arbitrary byte. The decoder must
// salvage everything written before that point -- losing a whole journal to
// one torn tail record would mean losing the ability to roll back at all.
#include <catch2/catch_test_macros.hpp>

#include "zerphyx/core/services/journal_codec.hpp"

using namespace zerphyx::core;

namespace {

[[nodiscard]] Mutation make_mutation(std::string target, MutationValue before,
                                     MutationValue after, bool existed) {
    Mutation mutation;
    mutation.kind = MutationKind::RegistryValue;
    mutation.target = std::move(target);
    mutation.before = std::move(before);
    mutation.after = std::move(after);
    mutation.existed_before = existed;
    mutation.status = MutationStatus::Captured;
    return mutation;
}

void append(Bytes& target, const Bytes& source) {
    target.insert(target.end(), source.begin(), source.end());
}

// A complete, committed journal with three mutations.
[[nodiscard]] Bytes build_journal(bool commit = true) {
    JournalHeader header;
    header.started_unix = 1'700'000'000;
    header.session_id = "session-abc";
    header.profile_name = "standard";

    Bytes bytes = JournalCodec::encode_header(header);
    append(bytes, JournalCodec::encode_mutation(
                      0, make_mutation("reg:existing", std::uint32_t{20},
                                       std::uint32_t{0}, true)));
    append(bytes, JournalCodec::encode_mutation(
                      1, make_mutation("reg:absent", MutationValue{},
                                       std::uint32_t{1}, false)));
    append(bytes, JournalCodec::encode_mutation(
                      2, make_mutation("active_scheme", std::string{"balanced"},
                                       std::string{"high-perf"}, true)));
    append(bytes, JournalCodec::encode_status_mark(3, 0, MutationStatus::Applied));
    append(bytes, JournalCodec::encode_status_mark(4, 1, MutationStatus::Applied));
    if (commit) {
        append(bytes, JournalCodec::encode_commit(5, SessionStatus::Committed));
    }
    return bytes;
}

}  // namespace

TEST_CASE("a complete journal round-trips", "[journal][codec]") {
    const DecodedJournal decoded = JournalCodec::decode(build_journal());

    REQUIRE_FALSE(decoded.truncated);
    REQUIRE(decoded.committed);
    REQUIRE(decoded.final_status == SessionStatus::Committed);
    REQUIRE(decoded.header.session_id == "session-abc");
    REQUIRE(decoded.header.profile_name == "standard");
    REQUIRE(decoded.header.started_unix == 1'700'000'000);
    REQUIRE(decoded.mutations.size() == 3);
}

TEST_CASE("captured pre-state survives the round trip exactly", "[journal][codec]") {
    const DecodedJournal decoded = JournalCodec::decode(build_journal());

    REQUIRE(decoded.mutations[0].before == MutationValue{std::uint32_t{20}});
    REQUIRE(decoded.mutations[0].existed_before);

    // The distinction rollback depends on: absent is not the same as zero.
    REQUIRE(decoded.mutations[1].before == MutationValue{});
    REQUIRE_FALSE(decoded.mutations[1].existed_before);

    REQUIRE(decoded.mutations[2].before == MutationValue{std::string{"balanced"}});
    REQUIRE(decoded.mutations[2].after == MutationValue{std::string{"high-perf"}});
}

TEST_CASE("status marks are replayed onto their mutations", "[journal][codec]") {
    const DecodedJournal decoded = JournalCodec::decode(build_journal());

    REQUIRE(decoded.mutations[0].status == MutationStatus::Applied);
    REQUIRE(decoded.mutations[1].status == MutationStatus::Applied);
    REQUIRE(decoded.mutations[2].status == MutationStatus::Captured);
}

TEST_CASE("an uncommitted journal is reported as such", "[journal][codec]") {
    const DecodedJournal decoded = JournalCodec::decode(build_journal(false));

    REQUIRE_FALSE(decoded.committed);
    REQUIRE_FALSE(decoded.truncated);
    REQUIRE(decoded.mutations.size() == 3);
    REQUIRE(decoded.mutations[0].status == MutationStatus::Applied);
}

TEST_CASE("a string list round-trips", "[journal][codec]") {
    JournalHeader header;
    header.session_id = "s";
    Bytes bytes = JournalCodec::encode_header(header);
    append(bytes, JournalCodec::encode_mutation(
                      0, make_mutation("multi", MutationValue{},
                                       std::vector<std::string>{"a", "b", "c"}, false)));

    const DecodedJournal decoded = JournalCodec::decode(bytes);
    REQUIRE(decoded.mutations.size() == 1);
    REQUIRE(decoded.mutations[0].after ==
            MutationValue{std::vector<std::string>{"a", "b", "c"}});
}

TEST_CASE("an empty or foreign file is rejected cleanly", "[journal][codec]") {
    SECTION("empty") {
        const DecodedJournal decoded = JournalCodec::decode({});
        REQUIRE(decoded.truncated);
        REQUIRE(decoded.mutations.empty());
    }

    SECTION("not a journal") {
        const Bytes junk{'h', 'e', 'l', 'l', 'o', ' ', 'w', 'o', 'r', 'l', 'd'};
        const DecodedJournal decoded = JournalCodec::decode(junk);
        REQUIRE(decoded.truncated);
        REQUIRE(decoded.truncation_reason.find("magic") != std::string::npos);
    }
}

TEST_CASE("an unsupported version is refused rather than misread",
          "[journal][codec]") {
    JournalHeader header;
    header.version = 99;
    header.session_id = "s";

    const DecodedJournal decoded = JournalCodec::decode(
        JournalCodec::encode_header(header));

    REQUIRE(decoded.truncated);
    REQUIRE(decoded.truncation_reason.find("version") != std::string::npos);
}

// ---------------------------------------------------------------------------
// The one that matters: a file cut at an arbitrary byte.
// ---------------------------------------------------------------------------
TEST_CASE("truncation at every byte offset is survivable", "[journal][codec][crash]") {
    const Bytes complete = build_journal();

    for (std::size_t cut = 0; cut < complete.size(); ++cut) {
        const Bytes partial{complete.begin(), complete.begin() + static_cast<long>(cut)};
        const DecodedJournal decoded = JournalCodec::decode(partial);

        INFO("cut at byte " << cut << " of " << complete.size());

        // Never crashes, never reads out of bounds, never reports more valid
        // bytes than it was given.
        REQUIRE(decoded.valid_bytes <= partial.size());

        // Whatever it did decode must be internally coherent: a truncated file
        // can lose records off the end, but never invent one.
        REQUIRE(decoded.mutations.size() <= 3);

        // Every cut in this loop removes at least the last byte, so the commit
        // record is always incomplete. It must never be reported as committed:
        // that would make recovery skip a session that still needs rolling
        // back, silently leaving the machine optimized.
        REQUIRE_FALSE(decoded.committed);
    }
}

TEST_CASE("a corrupted byte is caught by the CRC", "[journal][codec][crash]") {
    const Bytes complete = build_journal();

    // Flip a bit inside the first mutation record's payload. The header is
    // 4+2+2+8+4+11+4+8 = 43 bytes, so this lands well inside record one.
    Bytes corrupted = complete;
    corrupted[60] ^= 0xFF;

    const DecodedJournal decoded = JournalCodec::decode(corrupted);

    REQUIRE(decoded.truncated);
    REQUIRE(decoded.truncation_reason.find("CRC") != std::string::npos);

    // And crucially: it did not silently accept a mutation with a corrupted
    // pre-state, which would make rollback restore the wrong value.
    REQUIRE(decoded.mutations.empty());
    REQUIRE_FALSE(decoded.committed);
}

TEST_CASE("corruption late in the file preserves earlier records",
          "[journal][codec][crash]") {
    Bytes corrupted = build_journal();
    corrupted[corrupted.size() - 3] ^= 0xFF;  // inside the commit record

    const DecodedJournal decoded = JournalCodec::decode(corrupted);

    REQUIRE(decoded.truncated);
    // Everything before the damage is still usable -- which is the whole point.
    REQUIRE(decoded.mutations.size() == 3);
    REQUIRE(decoded.mutations[0].status == MutationStatus::Applied);
    REQUIRE_FALSE(decoded.committed);
}

TEST_CASE("a bogus length prefix cannot cause an over-read",
          "[journal][codec][crash]") {
    Bytes bytes = build_journal();

    // Header is 43 bytes; the next 4 are the first record's length prefix.
    // Claim a gigabyte.
    bytes[43] = 0xFF;
    bytes[44] = 0xFF;
    bytes[45] = 0xFF;
    bytes[46] = 0x3F;

    const DecodedJournal decoded = JournalCodec::decode(bytes);

    REQUIRE(decoded.truncated);
    REQUIRE(decoded.mutations.empty());
}

TEST_CASE("crc32c matches known vectors", "[journal][codec]") {
    // Castagnoli check value: CRC-32C("123456789") == 0xE3069283.
    const std::string check = "123456789";
    REQUIRE(crc32c(reinterpret_cast<const std::uint8_t*>(check.data()), check.size()) ==
            0xE3069283U);

    REQUIRE(crc32c(nullptr, 0) == 0U);
}
