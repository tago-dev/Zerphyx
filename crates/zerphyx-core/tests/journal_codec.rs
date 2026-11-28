//! The `.zjl` format: framing, CRC, truncation, corruption.
//! Port of `tests/unit/test_journal_codec.cpp`, plus property tests.
//!
//! A crashed process leaves a file cut at an arbitrary byte. The decoder must
//! salvage everything written before that point -- losing a whole journal to
//! one torn tail record would mean losing the ability to roll back at all.

use proptest::prelude::*;
use zerphyx_core::services::journal_codec::{JOURNAL_VERSION, crc32c};
use zerphyx_core::{
    JournalCodec, JournalHeader, Mutation, MutationKind, MutationStatus, MutationValue,
    SessionStatus,
};

fn make_mutation(
    target: &str,
    before: MutationValue,
    after: MutationValue,
    existed: bool,
) -> Mutation {
    Mutation {
        kind: MutationKind::RegistryValue,
        target: target.to_owned(),
        before,
        after,
        existed_before: existed,
        status: MutationStatus::Captured,
    }
}

fn header(session_id: &str, profile_name: &str) -> JournalHeader {
    JournalHeader {
        started_unix: 1_700_000_000,
        session_id: session_id.to_owned(),
        profile_name: profile_name.to_owned(),
        ..JournalHeader::default()
    }
}

/// A complete journal with three mutations, two marked Applied.
fn build_journal(commit: bool) -> Vec<u8> {
    let mut bytes = JournalCodec::encode_header(&header("session-abc", "standard"));
    bytes.extend(JournalCodec::encode_mutation(
        0,
        &make_mutation("reg:existing", 20_u32.into(), 0_u32.into(), true),
    ));
    bytes.extend(JournalCodec::encode_mutation(
        1,
        &make_mutation("reg:absent", MutationValue::Absent, 1_u32.into(), false),
    ));
    bytes.extend(JournalCodec::encode_mutation(
        2,
        &make_mutation("active_scheme", "balanced".into(), "high-perf".into(), true),
    ));
    bytes.extend(JournalCodec::encode_status_mark(
        3,
        0,
        MutationStatus::Applied,
    ));
    bytes.extend(JournalCodec::encode_status_mark(
        4,
        1,
        MutationStatus::Applied,
    ));
    if commit {
        bytes.extend(JournalCodec::encode_commit(5, SessionStatus::Committed));
    }
    bytes
}

/// Header length for `session-abc` / `standard`:
/// 4 magic + 2 version + 2 flags + 8 time + (4 + 11) + (4 + 8) = 43.
const HEADER_LEN: usize = 43;

#[test]
fn the_header_layout_matches_the_cpp_format() {
    let bytes = JournalCodec::encode_header(&header("session-abc", "standard"));
    assert_eq!(bytes.len(), HEADER_LEN);
    assert_eq!(&bytes[..4], b"ZRPX");
    assert_eq!(&bytes[4..6], &JOURNAL_VERSION.to_le_bytes());
}

#[test]
fn a_complete_journal_round_trips() {
    let decoded = JournalCodec::decode(&build_journal(true));

    assert!(!decoded.truncated, "{}", decoded.truncation_reason);
    assert!(decoded.committed);
    assert_eq!(decoded.final_status, SessionStatus::Committed);
    assert_eq!(decoded.header.session_id, "session-abc");
    assert_eq!(decoded.header.profile_name, "standard");
    assert_eq!(decoded.header.started_unix, 1_700_000_000);
    assert_eq!(decoded.mutations.len(), 3);
    assert_eq!(decoded.record_count, 6);
}

#[test]
fn captured_pre_state_survives_the_round_trip_exactly() {
    let decoded = JournalCodec::decode(&build_journal(true));

    assert_eq!(decoded.mutations[0].before, MutationValue::Dword(20));
    assert!(decoded.mutations[0].existed_before);

    // The distinction rollback depends on: absent is not the same as zero.
    assert_eq!(decoded.mutations[1].before, MutationValue::Absent);
    assert!(!decoded.mutations[1].existed_before);

    assert_eq!(decoded.mutations[2].before, "balanced".into());
    assert_eq!(decoded.mutations[2].after, "high-perf".into());
}

#[test]
fn status_marks_are_replayed_onto_their_mutations() {
    let decoded = JournalCodec::decode(&build_journal(true));

    assert_eq!(decoded.mutations[0].status, MutationStatus::Applied);
    assert_eq!(decoded.mutations[1].status, MutationStatus::Applied);
    assert_eq!(decoded.mutations[2].status, MutationStatus::Captured);
}

#[test]
fn an_uncommitted_journal_is_reported_as_such() {
    let decoded = JournalCodec::decode(&build_journal(false));

    assert!(!decoded.committed);
    assert!(!decoded.truncated);
    assert_eq!(decoded.mutations.len(), 3);
    assert_eq!(decoded.mutations[0].status, MutationStatus::Applied);
}

#[test]
fn a_string_list_round_trips() {
    let mut bytes = JournalCodec::encode_header(&header("s", ""));
    let list = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
    bytes.extend(JournalCodec::encode_mutation(
        0,
        &make_mutation("multi", MutationValue::Absent, list.clone().into(), false),
    ));

    let decoded = JournalCodec::decode(&bytes);
    assert_eq!(decoded.mutations.len(), 1);
    assert_eq!(decoded.mutations[0].after, MutationValue::MultiStr(list));
}

#[test]
fn an_empty_file_is_rejected_cleanly() {
    let decoded = JournalCodec::decode(&[]);
    assert!(decoded.truncated);
    assert!(decoded.mutations.is_empty());
}

#[test]
fn a_foreign_file_is_rejected_cleanly() {
    let decoded = JournalCodec::decode(b"hello world");
    assert!(decoded.truncated);
    assert!(decoded.truncation_reason.contains("magic"));
}

#[test]
fn an_unsupported_version_is_refused_rather_than_misread() {
    let bytes = JournalCodec::encode_header(&JournalHeader {
        version: 99,
        session_id: "s".to_owned(),
        ..JournalHeader::default()
    });

    let decoded = JournalCodec::decode(&bytes);

    assert!(decoded.truncated);
    assert!(decoded.truncation_reason.contains("version"));
}

/// The one that matters: a file cut at an arbitrary byte.
#[test]
fn truncation_at_every_byte_offset_is_survivable() {
    let complete = build_journal(true);

    for cut in 0..complete.len() {
        let partial = &complete[..cut];
        let decoded = JournalCodec::decode(partial);

        // Never panics, never reads out of bounds, never reports more valid
        // bytes than it was given.
        assert!(decoded.valid_bytes <= partial.len(), "cut at {cut}");

        // A truncated file can lose records off the end, but never invent one.
        assert!(decoded.mutations.len() <= 3, "cut at {cut}");

        // Every cut removes at least the last byte, so the commit record is
        // always incomplete. Reporting it as committed would make recovery
        // skip a session that still needs rolling back.
        assert!(!decoded.committed, "cut at {cut}");
    }
}

#[test]
fn a_corrupted_byte_is_caught_by_the_crc() {
    let mut corrupted = build_journal(true);
    // Inside the first mutation record's payload.
    corrupted[60] ^= 0xFF;

    let decoded = JournalCodec::decode(&corrupted);

    assert!(decoded.truncated);
    assert!(decoded.truncation_reason.contains("CRC"));

    // It did not accept a mutation with a corrupted pre-state, which would
    // make rollback restore the wrong value.
    assert!(decoded.mutations.is_empty());
    assert!(!decoded.committed);
}

#[test]
fn corruption_late_in_the_file_preserves_earlier_records() {
    let mut corrupted = build_journal(true);
    let index = corrupted.len() - 3; // inside the commit record
    corrupted[index] ^= 0xFF;

    let decoded = JournalCodec::decode(&corrupted);

    assert!(decoded.truncated);
    assert_eq!(decoded.mutations.len(), 3);
    assert_eq!(decoded.mutations[0].status, MutationStatus::Applied);
    assert!(!decoded.committed);
}

#[test]
fn a_bogus_length_prefix_cannot_cause_an_over_read() {
    let mut bytes = build_journal(true);
    // The 4 bytes after the header are the first record's length. Claim 1 GiB.
    bytes[HEADER_LEN..HEADER_LEN + 4].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0x3F]);

    let decoded = JournalCodec::decode(&bytes);

    assert!(decoded.truncated);
    assert!(decoded.mutations.is_empty());
}

#[test]
fn an_unknown_value_tag_ends_the_scan_instead_of_reading_as_absent() {
    // The C++ decoder mapped an unknown tag to Absent. For a `before` value
    // that turns "restore 20" into "delete", so Rust refuses the record.
    let mutation = make_mutation("reg:existing", 20_u32.into(), 0_u32.into(), true);
    let record = JournalCodec::encode_mutation(0, &mutation);

    // Rebuild the record with the `before` tag replaced by 9, and a valid CRC,
    // so only the tag check can reject it.
    // body = type(2) seq(2) kind(2) status(2) existed(1) target(4 + 12) before_tag ...
    let mut body = record[4..record.len() - 4].to_vec();
    let tag_offset = 2 + 2 + 2 + 2 + 1 + 4 + "reg:existing".len();
    assert_eq!(body[tag_offset], 1, "expected the Dword tag");
    body[tag_offset] = 9;

    let mut forged = JournalCodec::encode_header(&header("s", "standard"));
    forged.extend((u32::try_from(body.len()).unwrap()).to_le_bytes());
    forged.extend(&body);
    forged.extend(crc32c(&body, 0).to_le_bytes());

    let decoded = JournalCodec::decode(&forged);
    assert!(decoded.truncated);
    assert!(decoded.mutations.is_empty());
}

#[test]
fn crc32c_matches_known_vectors() {
    // Castagnoli check value: CRC-32C("123456789") == 0xE3069283.
    assert_eq!(crc32c(b"123456789", 0), 0xE306_9283);
    assert_eq!(crc32c(&[], 0), 0);
}

// ---------------------------------------------------------------------------
// Property tests
// ---------------------------------------------------------------------------

fn value_strategy() -> impl Strategy<Value = MutationValue> {
    prop_oneof![
        Just(MutationValue::Absent),
        any::<u32>().prop_map(MutationValue::Dword),
        ".{0,24}".prop_map(MutationValue::Str),
        prop::collection::vec(".{0,8}", 0..4).prop_map(MutationValue::MultiStr),
    ]
}

fn mutation_strategy() -> impl Strategy<Value = Mutation> {
    (
        prop::sample::select(MutationKind::ALL.to_vec()),
        ".{0,40}",
        value_strategy(),
        value_strategy(),
        any::<bool>(),
        0_u16..=5,
    )
        .prop_map(
            |(kind, target, before, after, existed_before, status)| Mutation {
                kind,
                target,
                before,
                after,
                existed_before,
                status: MutationStatus::from_u16(status).unwrap_or_default(),
            },
        )
}

proptest! {
    #[test]
    fn any_journal_round_trips(
        session_id in ".{0,32}",
        profile in ".{0,16}",
        started in any::<i64>(),
        mutations in prop::collection::vec(mutation_strategy(), 0..8),
    ) {
        let mut bytes = JournalCodec::encode_header(&JournalHeader {
            started_unix: started,
            session_id: session_id.clone(),
            profile_name: profile.clone(),
            ..JournalHeader::default()
        });
        for (seq, mutation) in mutations.iter().enumerate() {
            bytes.extend(JournalCodec::encode_mutation(u16::try_from(seq).unwrap(), mutation));
        }
        bytes.extend(JournalCodec::encode_commit(99, SessionStatus::Committed));

        let decoded = JournalCodec::decode(&bytes);
        prop_assert!(!decoded.truncated, "{}", decoded.truncation_reason);
        prop_assert!(decoded.committed);
        prop_assert_eq!(decoded.header.session_id, session_id);
        prop_assert_eq!(decoded.header.profile_name, profile);
        prop_assert_eq!(decoded.header.started_unix, started);
        prop_assert_eq!(decoded.mutations, mutations);
        prop_assert_eq!(decoded.valid_bytes, bytes.len());
    }

    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        let decoded = JournalCodec::decode(&bytes);
        prop_assert!(decoded.valid_bytes <= bytes.len());
    }

    #[test]
    fn any_single_byte_corruption_never_yields_a_wrong_commit(
        index_seed in any::<usize>(),
        flip in 1_u8..=255,
    ) {
        let mut bytes = build_journal(true);
        // Skip the header: corruption there is a different failure (bad magic
        // or version) already covered above.
        let index = HEADER_LEN + index_seed % (bytes.len() - HEADER_LEN);
        bytes[index] ^= flip;

        let decoded = JournalCodec::decode(&bytes);
        // The commit record is the last one. Any flip before or inside it
        // must stop the scan before a commit is accepted.
        prop_assert!(!decoded.committed);
        prop_assert!(decoded.truncated);
    }
}
