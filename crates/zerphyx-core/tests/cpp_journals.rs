//! Journals written by the C++ codec, read and reproduced by the Rust one.
//!
//! MIGRATION.md (R1) asked for a cross-check before the C++ tree is removed:
//! a journal written by the C++ codec must decode identically in Rust, and
//! vice versa. A `.zjl` left on a user's machine is read by whichever
//! implementation starts next, so the format must not drift by one byte.
//!
//! `fixtures/cpp_journals/*.zjl` were produced by the C++ `JournalCodec`
//! (MSVC, the last C++ build, November 2026), and each `*.cpp.txt` is how the
//! C++ decoder rendered that file. These tests check both directions:
//!
//! * decode: Rust renders each C++ file exactly as C++ did;
//! * encode: Rust, fed the same records, writes the same bytes -- so C++
//!   reads Rust's journals exactly as it reads its own.
//!
//! The fixtures stay after the C++ tree is gone: they pin the format.

use zerphyx_core::{
    DecodedJournal, JournalCodec, JournalHeader, Mutation, MutationKind, MutationStatus,
    MutationValue, SessionStatus,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cpp_journals");

// Outside `#[test]` functions, where the clippy.toml exemption does not
// reach; a missing fixture must abort the test.
#[allow(clippy::unwrap_used)]
fn fixture(name: &str) -> (Vec<u8>, String) {
    let bytes = std::fs::read(format!("{FIXTURES}/{name}.zjl")).unwrap();
    let rendered = std::fs::read_to_string(format!("{FIXTURES}/{name}.cpp.txt")).unwrap();
    (bytes, rendered)
}

// ---------------------------------------------------------------------------
// The C++ tool's canonical rendering, reproduced exactly.
// ---------------------------------------------------------------------------

fn hex(text: &str) -> String {
    text.bytes().map(|b| format!("{b:02x}")).collect()
}

fn render_value(value: &MutationValue) -> String {
    match value {
        MutationValue::Absent => "absent".to_owned(),
        MutationValue::Dword(n) => format!("dword:{n}"),
        MutationValue::Str(s) => format!("str:{}", hex(s)),
        MutationValue::MultiStr(items) => format!(
            "multi:[{}]",
            items.iter().map(|s| hex(s)).collect::<Vec<_>>().join(",")
        ),
    }
}

fn render(d: &DecodedJournal) -> String {
    let mut out = format!(
        "header version={} flags={} started={} session={} profile={}\n",
        d.header.version,
        d.header.flags,
        d.header.started_unix,
        hex(&d.header.session_id),
        hex(&d.header.profile_name)
    );
    for m in &d.mutations {
        out += &format!(
            "mutation kind={} target={} before={} after={} existed={} status={}\n",
            m.kind.as_u16(),
            hex(&m.target),
            render_value(&m.before),
            render_value(&m.after),
            u8::from(m.existed_before),
            m.status.as_u16()
        );
    }
    out += &format!(
        "committed={} final={} valid_bytes={} records={} truncated={}\n",
        u8::from(d.committed),
        d.final_status.as_u16(),
        d.valid_bytes,
        d.record_count,
        u8::from(d.truncated)
    );
    out
}

// ---------------------------------------------------------------------------
// The same records the C++ tool wrote, built with the Rust encoder.
// ---------------------------------------------------------------------------

fn make(
    kind: MutationKind,
    target: &str,
    before: MutationValue,
    after: MutationValue,
    existed: bool,
) -> Mutation {
    Mutation {
        kind,
        target: target.to_owned(),
        before,
        after,
        existed_before: existed,
        status: MutationStatus::Captured,
    }
}

/// Every kind, every value tag, absent vs present, empty and non-ASCII text.
/// Mirrors `full_plan()` in the C++ tool.
fn full_plan() -> Vec<Mutation> {
    use MutationKind as K;
    use MutationValue as V;
    vec![
        make(
            K::ServiceRunState,
            "SysMain",
            V::from("running"),
            V::from("stopped"),
            true,
        ),
        make(
            K::ServiceStartType,
            "SysMain",
            V::Dword(2),
            V::Dword(4),
            true,
        ),
        make(
            K::RegistryValue,
            r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile|NetworkThrottlingIndex",
            V::Dword(10),
            V::Dword(u32::MAX),
            true,
        ),
        make(
            K::RegistryValue,
            r"HKEY_CURRENT_USER\Software\Zerphyx|Absent",
            V::Absent,
            V::Dword(1),
            false,
        ),
        make(
            K::RegistryValue,
            "HKEY_CURRENT_USER\\Software\\Zerphyx|Categoria ç✓",
            V::from(""),
            V::from("High ✓"),
            true,
        ),
        make(
            K::RegistryValue,
            r"HKEY_CURRENT_USER\Software\Zerphyx|Multi",
            V::MultiStr(vec!["a".into(), "ção".into(), String::new()]),
            V::MultiStr(Vec::new()),
            true,
        ),
        make(
            K::PowerPlan,
            "active_scheme",
            V::from("381b4222-f694-41f0-9685-ff5bb260df2e"),
            V::from("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"),
            true,
        ),
        make(
            K::ProcessPriority,
            "4242|cs2.exe|133456789012345678",
            V::Dword(0x20),
            V::from("high"),
            true,
        ),
        make(
            K::TimerResolution,
            "system",
            V::Absent,
            V::Dword(10_000),
            false,
        ),
    ]
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    seq: u16,
}

impl Writer {
    fn header(&mut self, session: &str, profile: &str, started: i64) {
        self.bytes
            .extend(JournalCodec::encode_header(&JournalHeader {
                session_id: session.to_owned(),
                profile_name: profile.to_owned(),
                started_unix: started,
                ..JournalHeader::default()
            }));
    }

    fn next(&mut self) -> u16 {
        let seq = self.seq;
        self.seq += 1;
        seq
    }

    fn mutations(&mut self, plan: &[Mutation]) {
        for m in plan {
            let seq = self.next();
            self.bytes.extend(JournalCodec::encode_mutation(seq, m));
        }
    }

    fn mark(&mut self, index: usize, status: MutationStatus) {
        let seq = self.next();
        self.bytes
            .extend(JournalCodec::encode_status_mark(seq, index, status));
    }

    fn commit(&mut self, status: SessionStatus) {
        let seq = self.next();
        self.bytes.extend(JournalCodec::encode_commit(seq, status));
    }
}

fn crashed() -> Writer {
    let plan = full_plan();
    let mut w = Writer::default();
    w.header("cross-crashed", "standard", -1);
    w.mutations(&plan);
    w.mark(0, MutationStatus::Applied);
    w.mark(0, MutationStatus::Verified);
    w.mark(1, MutationStatus::Applied);
    w
}

fn rust_encoding(name: &str) -> Vec<u8> {
    let plan = full_plan();
    match name {
        "committed" => {
            let mut w = Writer::default();
            w.header("cross-committed", "competitive", 1_700_000_000);
            w.mutations(&plan);
            for i in 0..plan.len() {
                w.mark(i, MutationStatus::Applied);
                w.mark(i, MutationStatus::Verified);
            }
            w.commit(SessionStatus::Committed);
            w.bytes
        }
        "crashed" => crashed().bytes,
        "recovered" => {
            // Resumed after the crash: the sequence continues past the 12
            // records already in the file.
            let mut w = crashed();
            w.mark(1, MutationStatus::Reverted);
            w.mark(0, MutationStatus::Reverted);
            w.commit(SessionStatus::Recovered);
            w.bytes
        }
        "torn" => {
            let mut bytes = crashed().bytes;
            bytes.truncate(bytes.len() - 3);
            bytes
        }
        "empty" => {
            let mut w = Writer::default();
            w.header("", "", 0);
            w.commit(SessionStatus::Failed);
            w.bytes
        }
        other => unreachable!("no fixture {other}"),
    }
}

const NAMES: [&str; 5] = ["committed", "crashed", "recovered", "torn", "empty"];

#[test]
fn rust_decodes_every_cpp_journal_exactly_as_cpp_did() {
    for name in NAMES {
        let (bytes, cpp_rendering) = fixture(name);
        assert_eq!(
            render(&JournalCodec::decode(&bytes)),
            cpp_rendering,
            "{name}: Rust and C++ decode this journal differently"
        );
    }
}

#[test]
fn rust_writes_the_same_bytes_as_cpp() {
    for name in NAMES {
        let (cpp_bytes, _) = fixture(name);
        let rust_bytes = rust_encoding(name);
        assert_eq!(
            rust_bytes.len(),
            cpp_bytes.len(),
            "{name}: Rust wrote {} bytes, C++ wrote {}",
            rust_bytes.len(),
            cpp_bytes.len()
        );
        let first_difference = rust_bytes.iter().zip(&cpp_bytes).position(|(r, c)| r != c);
        assert_eq!(
            first_difference, None,
            "{name}: bytes differ from offset {first_difference:?}"
        );
    }
}

#[test]
fn the_fixtures_say_what_they_are_meant_to_say() {
    // Guards against a fixture silently regenerated into something weaker.
    let decode = |name| JournalCodec::decode(&fixture(name).0);

    let committed = decode("committed");
    assert!(committed.committed && !committed.truncated);
    assert_eq!(committed.final_status, SessionStatus::Committed);
    assert_eq!(committed.mutations.len(), 9);
    assert!(
        committed
            .mutations
            .iter()
            .all(|m| m.status == MutationStatus::Verified)
    );
    let kinds: std::collections::BTreeSet<_> = committed.mutations.iter().map(|m| m.kind).collect();
    assert_eq!(
        kinds.len(),
        MutationKind::ALL.len(),
        "every kind is covered"
    );

    let crashed = decode("crashed");
    assert!(!crashed.committed);
    assert_eq!(crashed.header.started_unix, -1);
    assert_eq!(crashed.mutations[0].status, MutationStatus::Verified);
    assert_eq!(crashed.mutations[1].status, MutationStatus::Applied);
    assert_eq!(crashed.mutations[2].status, MutationStatus::Captured);

    let recovered = decode("recovered");
    assert_eq!(recovered.final_status, SessionStatus::Recovered);
    assert_eq!(recovered.mutations[0].status, MutationStatus::Reverted);

    let torn = decode("torn");
    assert!(torn.truncated && !torn.committed);
    // The torn mark is lost; everything before it survives.
    assert_eq!(torn.mutations.len(), 9);
    assert_eq!(torn.mutations[1].status, MutationStatus::Captured);

    let empty = decode("empty");
    assert!(empty.committed && empty.mutations.is_empty());
    assert_eq!(empty.final_status, SessionStatus::Failed);
}
