//! The `.zjl` wire format -- pure, no I/O.
//!
//! Deliberately split from the file journal. Durability can only be tested on
//! a real machine, but the *format* -- framing, CRC, truncation, corruption
//! handling -- is where the subtle bugs live. Keeping it here makes it
//! testable in the unit tier, on any OS, in milliseconds.
//!
//! ```text
//! Header  : "ZRPX" | u16 version | u16 flags | u64 started_unix
//!           | str session_id | str profile_name
//! Record* : u32 payload_len | u16 type | u16 seq | payload | u32 crc32c
//! (commit is just a record with type == Commit)
//! ```
//!
//! All integers little-endian. Strings are a u32 length plus UTF-8 bytes.
//! The CRC covers type, seq and payload -- not the length prefix, which is
//! what lets a torn write be detected rather than trusted.
//!
//! Byte-compatible with the C++ implementation (tag `cpp-reference`; pinned by
//! the golden files in `tests/fixtures/cpp_journals/`)
//! with two deliberate tightenings, both of which can only reject input the
//! C++ decoder would have misread:
//!
//! - an unknown value tag ends the scan; C++ decoded it as `Absent`, which
//!   would make rollback *delete* a value it should have restored;
//! - a string that is not valid UTF-8 ends the scan.

use crate::{Mutation, MutationKind, MutationStatus, MutationValue, SessionStatus};

/// `"ZRPX"` read as a little-endian u32.
pub const JOURNAL_MAGIC: u32 = 0x5850_525A;
pub const JOURNAL_VERSION: u16 = 1;

/// Record type tag. Discriminants are part of the format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum RecordType {
    /// A planned mutation with its captured pre-state.
    Mutation = 1,
    /// Mutation `index` moved to `status`.
    StatusMark = 2,
    /// Session closed with a final status.
    Commit = 3,
}

impl RecordType {
    const fn from_u16(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::Mutation),
            2 => Some(Self::StatusMark),
            3 => Some(Self::Commit),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// CRC-32C (Castagnoli), polynomial 0x1EDC6F41, reflected as 0x82F63B78.
// Table-driven and portable: no SSE4.2 dependency, same result everywhere.
// ---------------------------------------------------------------------------
const CRC_TABLE: [u32; 256] = build_crc_table();

const fn build_crc_table() -> [u32; 256] {
    let mut table = [0_u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut value = i as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 == 1 {
                (value >> 1) ^ 0x82F6_3B78
            } else {
                value >> 1
            };
            bit += 1;
        }
        table[i] = value;
        i += 1;
    }
    table
}

/// CRC-32C of `data`, continuing from `seed` (0 for a fresh checksum).
#[must_use]
pub fn crc32c(data: &[u8], seed: u32) -> u32 {
    let mut crc = !seed;
    for &byte in data {
        crc = CRC_TABLE[((crc ^ u32::from(byte)) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

/// Fixed fields at the start of every journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalHeader {
    pub version: u16,
    pub flags: u16,
    pub started_unix: i64,
    pub session_id: String,
    pub profile_name: String,
}

impl Default for JournalHeader {
    fn default() -> Self {
        Self {
            version: JOURNAL_VERSION,
            flags: 0,
            started_unix: 0,
            session_id: String::new(),
            profile_name: String::new(),
        }
    }
}

/// Outcome of scanning a journal file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedJournal {
    pub header: JournalHeader,
    pub mutations: Vec<Mutation>,
    pub committed: bool,
    pub final_status: SessionStatus,

    /// Bytes consumed before the first unreadable record. A file cut
    /// mid-write decodes everything up to that point and reports where it
    /// stopped, rather than being rejected wholesale -- losing a whole journal
    /// to one torn tail record would mean losing the ability to roll back.
    pub valid_bytes: usize,

    /// Records successfully decoded, of every type. Lets a journal that
    /// reopens a crashed file continue its sequence numbering.
    pub record_count: usize,
    pub truncated: bool,
    pub truncation_reason: String,
}

impl Default for DecodedJournal {
    fn default() -> Self {
        Self {
            header: JournalHeader::default(),
            mutations: Vec::new(),
            committed: false,
            final_status: SessionStatus::Crashed,
            valid_bytes: 0,
            record_count: 0,
            truncated: false,
            truncation_reason: String::new(),
        }
    }
}

impl DecodedJournal {
    fn stop(&mut self, reason: impl Into<String>) {
        self.truncated = true;
        self.truncation_reason = reason.into();
    }
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------
fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Length as a u32. Strings, lists and records longer than 4 GiB cannot be
/// represented; they are clamped rather than wrapped, so the CRC of the
/// resulting record fails instead of the decoder misreading a short length.
fn len_u32(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

fn put_str(out: &mut Vec<u8>, value: &str) {
    put_u32(out, len_u32(value.len()));
    out.extend_from_slice(value.as_bytes());
}

const TAG_ABSENT: u8 = 0;
const TAG_DWORD: u8 = 1;
const TAG_STR: u8 = 2;
const TAG_MULTI_STR: u8 = 3;

fn put_value(out: &mut Vec<u8>, value: &MutationValue) {
    match value {
        MutationValue::Absent => out.push(TAG_ABSENT),
        MutationValue::Dword(number) => {
            out.push(TAG_DWORD);
            put_u32(out, *number);
        }
        MutationValue::Str(text) => {
            out.push(TAG_STR);
            put_str(out, text);
        }
        MutationValue::MultiStr(list) => {
            out.push(TAG_MULTI_STR);
            put_u32(out, len_u32(list.len()));
            for item in list {
                put_str(out, item);
            }
        }
    }
}

fn frame(record_type: RecordType, seq: u16, payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(4 + payload.len());
    put_u16(&mut body, record_type as u16);
    put_u16(&mut body, seq);
    body.extend_from_slice(payload);

    let mut record = Vec::with_capacity(8 + body.len());
    put_u32(&mut record, len_u32(body.len()));
    record.extend_from_slice(&body);
    put_u32(&mut record, crc32c(&body, 0));
    record
}

// ---------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------

/// A bounds-checked reader. Every read is validated against the end of the
/// buffer, so a truncated file can never cause an out-of-range read -- the
/// scan just reports that it ran out of data.
struct Cursor<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    const fn new(data: &'a [u8]) -> Self {
        Self { data, offset: 0 }
    }

    const fn remaining(&self) -> usize {
        self.data.len() - self.offset
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.offset.checked_add(count)?;
        let slice = self.data.get(self.offset..end)?;
        self.offset = end;
        Some(slice)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn u8(&mut self) -> Option<u8> {
        self.array::<1>().map(|[b]| b)
    }

    fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    fn len(&mut self) -> Option<usize> {
        usize::try_from(self.u32()?).ok()
    }

    fn str(&mut self) -> Option<String> {
        let len = self.len()?;
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).ok()
    }

    fn value(&mut self) -> Option<MutationValue> {
        match self.u8()? {
            TAG_ABSENT => Some(MutationValue::Absent),
            TAG_DWORD => Some(MutationValue::Dword(self.u32()?)),
            TAG_STR => Some(MutationValue::Str(self.str()?)),
            TAG_MULTI_STR => {
                let count = self.u32()?;
                // No `with_capacity(count)`: the count is untrusted, and every
                // element costs at least four bytes, so the loop runs out of
                // data long before it could allocate anything absurd.
                let mut list = Vec::new();
                for _ in 0..count {
                    list.push(self.str()?);
                }
                Some(MutationValue::MultiStr(list))
            }
            _ => None,
        }
    }
}

fn read_header(cursor: &mut Cursor<'_>) -> Option<JournalHeader> {
    Some(JournalHeader {
        version: cursor.u16()?,
        flags: cursor.u16()?,
        started_unix: i64::from_le_bytes(cursor.u64()?.to_le_bytes()),
        session_id: cursor.str()?,
        profile_name: cursor.str()?,
    })
}

fn read_mutation(body: &mut Cursor<'_>) -> Option<Mutation> {
    let kind = MutationKind::from_u16(body.u16()?)?;
    let status = MutationStatus::from_u16(body.u16()?)?;
    let existed_before = body.u8()? != 0;
    let target = body.str()?;
    let before = body.value()?;
    let after = body.value()?;
    Some(Mutation {
        kind,
        target,
        before,
        after,
        existed_before,
        status,
    })
}

/// Pure encoder/decoder for the journal format.
#[derive(Debug, Clone, Copy)]
pub struct JournalCodec;

impl JournalCodec {
    #[must_use]
    pub fn encode_header(header: &JournalHeader) -> Vec<u8> {
        let mut out = Vec::new();
        put_u32(&mut out, JOURNAL_MAGIC);
        put_u16(&mut out, header.version);
        put_u16(&mut out, header.flags);
        put_u64(
            &mut out,
            u64::from_le_bytes(header.started_unix.to_le_bytes()),
        );
        put_str(&mut out, &header.session_id);
        put_str(&mut out, &header.profile_name);
        out
    }

    #[must_use]
    pub fn encode_mutation(seq: u16, mutation: &Mutation) -> Vec<u8> {
        let mut payload = Vec::new();
        put_u16(&mut payload, mutation.kind.as_u16());
        put_u16(&mut payload, mutation.status.as_u16());
        payload.push(u8::from(mutation.existed_before));
        put_str(&mut payload, &mutation.target);
        put_value(&mut payload, &mutation.before);
        put_value(&mut payload, &mutation.after);
        frame(RecordType::Mutation, seq, &payload)
    }

    #[must_use]
    pub fn encode_status_mark(seq: u16, index: usize, status: MutationStatus) -> Vec<u8> {
        let mut payload = Vec::new();
        put_u32(&mut payload, len_u32(index));
        put_u16(&mut payload, status.as_u16());
        frame(RecordType::StatusMark, seq, &payload)
    }

    #[must_use]
    pub fn encode_commit(seq: u16, status: SessionStatus) -> Vec<u8> {
        let mut payload = Vec::new();
        put_u16(&mut payload, status.as_u16());
        frame(RecordType::Commit, seq, &payload)
    }

    /// Scans a whole journal. Never panics and never reads past `bytes`.
    /// A malformed or CRC-failing record ends the scan; everything before it
    /// is returned intact.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> DecodedJournal {
        let mut decoded = DecodedJournal::default();
        let mut cursor = Cursor::new(bytes);

        if cursor.u32() != Some(JOURNAL_MAGIC) {
            decoded.stop("bad magic: not a Zerphyx journal");
            return decoded;
        }

        let Some(header) = read_header(&mut cursor) else {
            decoded.stop("header is incomplete");
            return decoded;
        };
        let version = header.version;
        decoded.header = header;

        if version != JOURNAL_VERSION {
            decoded.stop(format!("unsupported journal version {version}"));
            return decoded;
        }

        decoded.valid_bytes = cursor.offset;

        // Scan records until one fails to read or fails its CRC. Everything
        // before that point stays usable.
        while cursor.remaining() > 0 {
            let record_start = cursor.offset;

            let Some(body_len) = cursor.len() else {
                decoded.stop("torn length prefix");
                break;
            };
            let Some(body) = cursor.take(body_len) else {
                decoded.stop("record body extends past end of file");
                break;
            };
            let Some(stored_crc) = cursor.u32() else {
                decoded.stop("torn CRC");
                break;
            };
            if crc32c(body, 0) != stored_crc {
                decoded.stop(format!("CRC mismatch at offset {record_start}"));
                break;
            }

            let mut body = Cursor::new(body);
            let (Some(raw_type), Some(_seq)) = (body.u16(), body.u16()) else {
                decoded.stop("record too short for its type");
                break;
            };

            match RecordType::from_u16(raw_type) {
                Some(RecordType::Mutation) => {
                    let Some(mutation) = read_mutation(&mut body) else {
                        decoded.stop("malformed mutation payload");
                        break;
                    };
                    decoded.mutations.push(mutation);
                }
                Some(RecordType::StatusMark) => {
                    let (Some(index), Some(status)) =
                        (body.len(), body.u16().and_then(MutationStatus::from_u16))
                    else {
                        decoded.stop("malformed status mark");
                        break;
                    };
                    // An out-of-range index is ignored rather than fatal: it
                    // can only come from a mark for a mutation record lost to
                    // truncation, and dropping the whole journal over it
                    // would be worse.
                    if let Some(mutation) = decoded.mutations.get_mut(index) {
                        mutation.status = status;
                    }
                }
                Some(RecordType::Commit) => {
                    let Some(status) = body.u16().and_then(SessionStatus::from_u16) else {
                        decoded.stop("malformed commit record");
                        break;
                    };
                    decoded.committed = true;
                    decoded.final_status = status;
                }
                None => {
                    decoded.stop("unknown record type");
                    break;
                }
            }

            decoded.record_count += 1;
            decoded.valid_bytes = cursor.offset;
        }

        decoded
    }
}
