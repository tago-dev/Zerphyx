//! Durable write-ahead journal on disk.
//!
//! Implements [`Journal`] with the platform-free [`JournalCodec`] for framing.
//! The one thing that cannot be done portably -- making a write actually
//! reach stable storage -- is done here: the file is opened with
//! `FILE_FLAG_WRITE_THROUGH` and every record is followed by
//! [`File::sync_all`], which is `FlushFileBuffers` on Windows.
//!
//! No `BufWriter` anywhere. A buffered writer will happily report success for
//! bytes that are still in user space, which would make the entire
//! write-ahead guarantee a lie.

use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use windows::Win32::Storage::FileSystem::{FILE_FLAG_WRITE_THROUGH, FILE_SHARE_READ};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_ProgramData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use zerphyx_core::{
    ActionResult, DecodedJournal, Journal, JournalCodec, JournalHeader, Mutation, MutationStatus,
    OptimizationSession, SessionStatus,
};

use crate::win32_util::io_error_text;

const JOURNAL_EXTENSION: &str = "zjl";

/// Keeps the final path well clear of `MAX_PATH`.
const MAX_SESSION_ID_LENGTH: usize = 128;

/// `%ProgramData%\Zerphyx\journal`.
///
/// Not `%APPDATA%`: the service runs as LocalSystem and has no meaningful
/// user profile. This is a breaking change from v1 and the installer
/// migrates it.
///
/// The service secures it with
/// [`prepare_data_directory`](crate::data_directory::prepare_data_directory)
/// before using it; see `data_directory.rs`.
#[must_use]
pub fn default_journal_directory() -> PathBuf {
    program_data().join("Zerphyx").join("journal")
}

/// `%ProgramData%`, from the known-folder API, or its usual location if
/// that fails.
pub(crate) fn program_data() -> PathBuf {
    known_program_data().unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
}

fn known_program_data() -> Option<PathBuf> {
    // SAFETY: FOLDERID_ProgramData is a valid static KNOWNFOLDERID and no
    // token is passed (current user). On success the returned PWSTR is a
    // NUL-terminated string allocated with CoTaskMemAlloc, owned by us.
    let raw = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramData, KF_FLAG_DEFAULT, None) }.ok()?;
    // SAFETY: `raw` is the valid NUL-terminated string returned above.
    let path = unsafe { raw.to_string() }.ok().map(PathBuf::from);
    // SAFETY: `raw` was allocated by SHGetKnownFolderPath with CoTaskMemAlloc
    // and is freed exactly once, after its last use.
    unsafe { CoTaskMemFree(Some(raw.0.cast_const().cast())) };
    path
}

/// A session id becomes a file name, so it must not be able to escape the
/// journal directory. Only `[A-Za-z0-9_-]` survives; everything else becomes
/// `_`.
///
/// `.` is deliberately excluded even though it is a legal file-name
/// character. Replacing separators alone already prevents traversal --
/// `../../evil` would become `.._.._evil`, which stays inside the directory --
/// but a name containing `..` is a smell that invites a second look at every
/// layer that handles it later. Session ids are UUIDs; they never need a dot.
fn sanitize(session_id: &str) -> String {
    let safe: String = session_id
        .chars()
        .take(MAX_SESSION_ID_LENGTH)
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if safe.is_empty() {
        "unnamed".to_owned()
    } else {
        safe
    }
}

fn is_journal_file(path: &Path) -> bool {
    path.is_file() && path.extension().is_some_and(|ext| ext == JOURNAL_EXTENSION)
}

/// Decodes a journal file. An unreadable file decodes as empty, which every
/// caller treats as "nothing actionable".
fn decode_file(path: &Path) -> DecodedJournal {
    // std opens with FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
    // so a journal another instance holds open for writing is still readable.
    fs::read(path)
        .map(|bytes| JournalCodec::decode(&bytes))
        .unwrap_or_default()
}

fn journal_files(directory: &Path) -> Vec<PathBuf> {
    fs::read_dir(directory)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| is_journal_file(path))
                .collect()
        })
        .unwrap_or_default()
}

/// Opens a journal for durable writing. `create_new` maps to `CREATE_NEW`,
/// otherwise the file must already exist (`OPEN_EXISTING`).
fn open_for_write(path: &Path, create_new: bool) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options
        .write(true)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_WRITE_THROUGH.0);
    if create_new {
        options.create_new(true);
    }
    options.open(path)
}

/// The `.zjl` write-ahead journal, one file per session.
#[derive(Debug)]
pub struct FileJournal {
    directory: PathBuf,
    session_id: String,
    file: Option<File>,
    seq: u16,
}

impl Default for FileJournal {
    fn default() -> Self {
        Self::new(default_journal_directory())
    }
}

impl FileJournal {
    /// A journal stored in `directory`, which is created if missing.
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        let directory = directory.into();
        // A failure here surfaces on the first `begin`, with the path in the
        // message; there is nothing more useful to do with it now.
        let _ = fs::create_dir_all(&directory);
        Self {
            directory,
            session_id: String::new(),
            file: None,
            seq: 0,
        }
    }

    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Path of the current session's journal, if a session was begun or
    /// resumed.
    #[must_use]
    pub fn current_path(&self) -> Option<PathBuf> {
        (!self.session_id.is_empty()).then(|| self.path_for(&self.session_id))
    }

    fn path_for(&self, session_id: &str) -> PathBuf {
        self.directory
            .join(format!("{}.{JOURNAL_EXTENSION}", sanitize(session_id)))
    }

    fn close(&mut self) {
        self.file = None;
    }

    fn next_seq(&mut self) -> u16 {
        let seq = self.seq;
        // The codec's sequence field is 16 bits; wrapping matches the C++
        // journal and is harmless, as records are read in file order.
        self.seq = self.seq.wrapping_add(1);
        seq
    }

    fn write_durable(&mut self, bytes: &[u8], action: &str) -> ActionResult {
        let Some(file) = self.file.as_mut() else {
            return ActionResult::fail(action, "journal is not open");
        };

        // write_all loops over short writes; looping is not optional.
        if let Err(error) = file.write_all(bytes) {
            return ActionResult::fail(action, format!("write failed: {}", io_error_text(&error)));
        }

        // The line between "written" and "durable". Without this the bytes
        // may sit in the OS cache and vanish on power loss -- which is
        // precisely the failure this journal exists to survive.
        if let Err(error) = file.sync_all() {
            return ActionResult::fail(
                action,
                format!("FlushFileBuffers failed: {}", io_error_text(&error)),
            );
        }

        ActionResult::ok(action, "durable")
    }

    /// Retention: keeps the newest `keep` journals and deletes the rest.
    /// Returns how many were removed.
    ///
    /// Only committed journals are ever eligible. An uncommitted one still
    /// describes a machine that may need rolling back; deleting it would
    /// destroy the only record of how to undo the changes.
    pub fn prune(&mut self, keep: usize) -> usize {
        let mut candidates: Vec<(PathBuf, SystemTime)> = journal_files(&self.directory)
            .into_iter()
            .filter(|path| decode_file(path).committed)
            .map(|path| {
                let written = fs::metadata(&path)
                    .and_then(|meta| meta.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                (path, written)
            })
            .collect();

        if candidates.len() <= keep {
            return 0;
        }

        // Newest first.
        candidates.sort_by_key(|(_, written)| std::cmp::Reverse(*written));
        candidates
            .iter()
            .skip(keep)
            .filter(|(path, _)| fs::remove_file(path).is_ok())
            .count()
    }
}

impl Journal for FileJournal {
    fn begin(&mut self, session_id: &str, profile_name: &str) -> ActionResult {
        self.close();
        session_id.clone_into(&mut self.session_id);
        self.seq = 0;

        let _ = fs::create_dir_all(&self.directory);
        let path = self.path_for(session_id);

        // CREATE_NEW, not CREATE_ALWAYS: silently truncating an existing
        // journal would destroy the pre-state of a session that may still
        // need rollback.
        match open_for_write(&path, true) {
            Ok(file) => self.file = Some(file),
            Err(error) => {
                return ActionResult::fail(
                    "journal_begin",
                    format!(
                        "could not create journal at {}: {}",
                        path.display(),
                        io_error_text(&error)
                    ),
                );
            }
        }

        let header = JournalHeader {
            started_unix: 0,
            session_id: session_id.to_owned(),
            profile_name: profile_name.to_owned(),
            ..JournalHeader::default()
        };
        let result = self.write_durable(&JournalCodec::encode_header(&header), "journal_begin");
        if !result.success() {
            self.close();
            return result;
        }

        let shown = path.display().to_string();
        ActionResult::ok("journal_begin", format!("journal opened at {shown}")).with_new(shown)
    }

    fn append_all(&mut self, mutations: &[Mutation]) -> ActionResult {
        let mut payload = Vec::new();
        for mutation in mutations {
            let seq = self.next_seq();
            payload.extend(JournalCodec::encode_mutation(seq, mutation));
        }

        // One write, one flush. Every pre-state becomes durable together, so
        // there is no window where half the plan is recoverable.
        let result = self.write_durable(&payload, "journal_append");
        if !result.success() {
            return result;
        }
        ActionResult::ok(
            "journal_append",
            format!("{} mutations are durable", mutations.len()),
        )
    }

    fn mark(&mut self, index: usize, status: MutationStatus) -> ActionResult {
        let seq = self.next_seq();
        let record = JournalCodec::encode_status_mark(seq, index, status);
        let result = self.write_durable(&record, "journal_mark");
        if !result.success() {
            return result;
        }
        ActionResult::ok("journal_mark", format!("mutation {index} -> {status}"))
    }

    fn resume(&mut self, session_id: &str) -> ActionResult {
        self.close();
        self.session_id.clear();
        self.seq = 0;

        let path = self.path_for(session_id);
        if !path.exists() {
            return ActionResult::fail(
                "journal_resume",
                format!("no journal at {} to resume", path.display()),
            );
        }

        // Decode before opening for write. Two things are needed from the
        // existing contents: where the readable records end, and how many
        // there were.
        let decoded = decode_file(&path);
        if decoded.header.session_id.is_empty() {
            return ActionResult::fail(
                "journal_resume",
                format!("journal at {} has no usable header", path.display()),
            );
        }
        // A session committed as `Committed` is active, and is reopened to
        // turn it off. Any other final status is a finished session.
        if decoded.committed && decoded.final_status != SessionStatus::Committed {
            return ActionResult::fail(
                "journal_resume",
                format!(
                    "session {session_id} is already closed as {}",
                    decoded.final_status
                ),
            );
        }

        // OPEN_EXISTING, never CREATE_*: resuming a journal that is not there
        // must fail loudly rather than silently start an empty one, which
        // would look like a session with nothing to undo.
        let mut file = match open_for_write(&path, false) {
            Ok(file) => file,
            Err(error) => {
                return ActionResult::fail(
                    "journal_resume",
                    format!(
                        "could not open {}: {}",
                        path.display(),
                        io_error_text(&error)
                    ),
                );
            }
        };

        // Cut the torn tail off before appending anything.
        //
        // A crash during a write leaves a partial record. Appending after it
        // would put the recovery marks and the commit record behind bytes the
        // decoder stops at -- so the next start would read the journal as
        // uncommitted again and replay the whole session a second time.
        // Truncating here is what makes recovery converge.
        let valid = decoded.valid_bytes as u64;
        let truncated = file
            .set_len(valid)
            .and_then(|()| file.seek(SeekFrom::Start(valid)).map(drop))
            .and_then(|()| file.sync_all());
        if let Err(error) = truncated {
            return ActionResult::fail(
                "journal_resume",
                format!(
                    "could not truncate {} to {valid} bytes: {}",
                    path.display(),
                    io_error_text(&error)
                ),
            );
        }

        self.file = Some(file);
        session_id.clone_into(&mut self.session_id);
        // Continue the sequence rather than restarting it, so a resumed
        // journal does not end up with two records numbered 0. Truncating to
        // 16 bits matches the wrap in `next_seq`.
        self.seq = (decoded.record_count & usize::from(u16::MAX)) as u16;

        let torn = if decoded.truncated {
            format!(" (discarded torn tail: {})", decoded.truncation_reason)
        } else {
            String::new()
        };
        ActionResult::ok(
            "journal_resume",
            format!("resumed {} at {valid} bytes{torn}", path.display()),
        )
    }

    fn commit(&mut self, final_status: SessionStatus) -> ActionResult {
        let seq = self.next_seq();
        let result = self.write_durable(
            &JournalCodec::encode_commit(seq, final_status),
            "journal_commit",
        );
        self.close();
        if !result.success() {
            return result;
        }
        ActionResult::ok(
            "journal_commit",
            format!("session closed as {final_status}"),
        )
    }

    fn load_incomplete(&mut self) -> Vec<OptimizationSession> {
        let open_path = self.file.as_ref().and_then(|_| self.current_path());

        journal_files(&self.directory)
            .into_iter()
            // Skip the journal this instance currently holds open.
            .filter(|path| open_path.as_deref() != Some(path.as_path()))
            .map(|path| decode_file(&path))
            // A committed journal describes a finished session. A journal with
            // no usable header has no pre-state to restore: it is left on disk
            // for inspection rather than "recovered" from.
            .filter(|decoded| !decoded.committed && !decoded.header.session_id.is_empty())
            .map(|decoded| OptimizationSession {
                id: decoded.header.session_id,
                profile_name: decoded.header.profile_name,
                started_unix: decoded.header.started_unix,
                status: SessionStatus::Crashed,
                mutations: decoded.mutations,
            })
            .collect()
    }

    fn load_active(&mut self) -> Vec<OptimizationSession> {
        let open_path = self.file.as_ref().and_then(|_| self.current_path());

        journal_files(&self.directory)
            .into_iter()
            .filter(|path| open_path.as_deref() != Some(path.as_path()))
            .map(|path| decode_file(&path))
            .filter(|decoded| {
                decoded.committed
                    && decoded.final_status == SessionStatus::Committed
                    && !decoded.header.session_id.is_empty()
            })
            .map(|decoded| OptimizationSession {
                id: decoded.header.session_id,
                profile_name: decoded.header.profile_name,
                started_unix: decoded.header.started_unix,
                status: SessionStatus::Committed,
                mutations: decoded.mutations,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_keeps_safe_characters_only() {
        assert_eq!(sanitize("abc-DEF_123"), "abc-DEF_123");
        assert_eq!(sanitize("../../evil"), "______evil");
        assert_eq!(sanitize("a.b"), "a_b");
        assert_eq!(sanitize(""), "unnamed");
        assert_eq!(sanitize("é"), "_");
        assert_eq!(sanitize(&"x".repeat(500)).len(), MAX_SESSION_ID_LENGTH);
    }

    #[test]
    fn the_default_directory_is_under_program_data() {
        let directory = default_journal_directory();
        assert!(
            directory.ends_with(r"Zerphyx\journal"),
            "{}",
            directory.display()
        );
        assert!(directory.is_absolute());
    }
}
