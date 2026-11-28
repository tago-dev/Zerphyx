//! Platform tier: the real journal, on a real disk.
//!
//! Port of `tests/platform/test_file_journal.cpp`. The codec is covered
//! exhaustively in the core's unit tier; what can only be tested here is that
//! bytes actually reach the file, that a fresh instance can read what another
//! one wrote, and that recovery works from disk contents alone.

#![cfg(windows)]

mod common;

use std::fs;

use common::{ScratchDir, shorten};
use zerphyx_core::{
    Journal, JournalCodec, Mutation, MutationKind, MutationStatus, MutationValue, SessionStatus,
};
use zerphyx_platform::FileJournal;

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

fn sample_plan() -> Vec<Mutation> {
    vec![
        make_mutation("reg:existing", 20.into(), 0.into(), true),
        make_mutation("reg:absent", MutationValue::Absent, 1.into(), false),
    ]
}

#[test]
fn a_journal_is_written_to_disk_and_reread() {
    let scratch = ScratchDir::new();
    let written;
    {
        let mut journal = FileJournal::new(scratch.path());
        assert!(journal.begin("session-disk-1", "standard").success());
        written = journal.current_path().unwrap();
        assert!(journal.append_all(&sample_plan()).success());
        assert!(journal.mark(0, MutationStatus::Applied).success());
        assert!(journal.commit(SessionStatus::Committed).success());
    }

    assert!(written.exists());
    let bytes = fs::read(&written).unwrap();
    assert!(!bytes.is_empty());

    // What reached the disk decodes to exactly what was written.
    let decoded = JournalCodec::decode(&bytes);
    assert!(decoded.committed);
    assert!(!decoded.truncated);
    assert_eq!(decoded.final_status, SessionStatus::Committed);
    assert_eq!(decoded.header.session_id, "session-disk-1");
    assert_eq!(decoded.mutations.len(), 2);

    // Reopened by a different instance holding no in-memory state -- exactly
    // the situation a service restart faces.
    let mut reader = FileJournal::new(scratch.path());
    assert!(reader.load_incomplete().is_empty());
}

#[test]
fn an_uncommitted_journal_is_found_as_incomplete() {
    let scratch = ScratchDir::new();
    {
        let mut journal = FileJournal::new(scratch.path());
        assert!(journal.begin("session-crash-1", "standard").success());
        assert!(journal.append_all(&sample_plan()).success());
        assert!(journal.mark(0, MutationStatus::Applied).success());
        // No commit: simulates the process dying here.
    }

    let mut reader = FileJournal::new(scratch.path());
    let incomplete = reader.load_incomplete();

    assert_eq!(incomplete.len(), 1);
    let session = &incomplete[0];
    assert_eq!(session.id, "session-crash-1");
    assert_eq!(session.status, SessionStatus::Crashed);
    assert_eq!(session.mutations.len(), 2);

    // The pre-state survived the process, which is the entire point.
    assert_eq!(session.mutations[0].before, MutationValue::Dword(20));
    assert_eq!(session.mutations[0].status, MutationStatus::Applied);
    assert_eq!(session.applied_count(), 1);

    // And the absent-vs-zero distinction rollback depends on.
    assert!(!session.mutations[1].existed_before);
}

#[test]
fn a_torn_tail_still_yields_the_records_before_it() {
    let scratch = ScratchDir::new();
    let path;
    {
        let mut journal = FileJournal::new(scratch.path());
        assert!(journal.begin("session-torn", "standard").success());
        path = journal.current_path().unwrap();
        assert!(journal.append_all(&sample_plan()).success());
        assert!(journal.mark(0, MutationStatus::Applied).success());
    }

    // Chop the last few bytes, as a power loss mid-write would.
    shorten(&path, 3);

    let mut reader = FileJournal::new(scratch.path());
    let incomplete = reader.load_incomplete();

    assert_eq!(incomplete.len(), 1);
    // The mutations were durable before the mark that got torn.
    assert_eq!(incomplete[0].mutations.len(), 2);
}

#[test]
fn begin_refuses_to_overwrite_an_existing_journal() {
    let scratch = ScratchDir::new();

    let mut first = FileJournal::new(scratch.path());
    assert!(first.begin("duplicate-id", "standard").success());
    assert!(first.append_all(&sample_plan()).success());
    let path = first.current_path().unwrap();
    let before = fs::read(&path).unwrap();

    // Truncating this file would destroy the pre-state of a session that may
    // still need rollback, so CREATE_NEW must fail rather than clobber.
    let mut second = FileJournal::new(scratch.path());
    assert!(!second.begin("duplicate-id", "standard").success());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn a_session_id_cannot_escape_the_journal_directory() {
    let scratch = ScratchDir::new();
    let mut journal = FileJournal::new(scratch.path());

    assert!(journal.begin("../../evil", "standard").success());
    let path = journal.current_path().unwrap();

    // The file must land inside the journal directory, not two levels up.
    assert_eq!(path.parent().unwrap(), scratch.path());
    assert!(!path.file_name().unwrap().to_string_lossy().contains(".."));
}

#[test]
fn a_crashed_journal_can_be_reopened_and_closed() {
    let scratch = ScratchDir::new();
    {
        let mut journal = FileJournal::new(scratch.path());
        assert!(journal.begin("session-resume", "standard").success());
        assert!(journal.append_all(&sample_plan()).success());
        assert!(journal.mark(0, MutationStatus::Applied).success());
    }

    // A fresh object, as a restarted service would have: no handle, no state.
    let mut restarted = FileJournal::new(scratch.path());
    assert_eq!(restarted.load_incomplete().len(), 1);

    assert!(restarted.resume("session-resume").success());
    assert!(restarted.mark(0, MutationStatus::Reverted).success());
    assert!(restarted.commit(SessionStatus::Recovered).success());

    // Convergence: a third start must find nothing left to do.
    let mut next_start = FileJournal::new(scratch.path());
    assert!(next_start.load_incomplete().is_empty());
}

#[test]
fn resume_discards_a_torn_tail_before_appending() {
    let scratch = ScratchDir::new();
    let path;
    {
        let mut journal = FileJournal::new(scratch.path());
        assert!(journal.begin("session-torn-resume", "standard").success());
        path = journal.current_path().unwrap();
        assert!(journal.append_all(&sample_plan()).success());
        assert!(journal.mark(0, MutationStatus::Applied).success());
    }

    // Cut the last mark in half, as a crash mid-write would.
    shorten(&path, 3);

    let mut restarted = FileJournal::new(scratch.path());
    let resumed = restarted.resume("session-torn-resume");
    assert!(resumed.success());
    assert!(resumed.message().contains("torn tail"), "{resumed}");
    assert!(restarted.commit(SessionStatus::Recovered).success());

    // Appending after the torn bytes instead of truncating them would leave
    // the commit record behind a stop point the decoder never gets past, so
    // the session would look uncommitted forever.
    let mut next_start = FileJournal::new(scratch.path());
    assert!(next_start.load_incomplete().is_empty());

    let decoded = JournalCodec::decode(&fs::read(&path).unwrap());
    assert!(!decoded.truncated, "{}", decoded.truncation_reason);
    assert_eq!(decoded.final_status, SessionStatus::Recovered);
}

#[test]
fn resume_refuses_a_journal_that_is_missing_or_already_closed() {
    let scratch = ScratchDir::new();

    let mut journal = FileJournal::new(scratch.path());
    assert!(!journal.resume("never-existed").success());
    assert!(journal.current_path().is_none());

    // Every final status but Committed ends a session; reopening one would
    // append to a finished history.
    for status in [
        SessionStatus::Restored,
        SessionStatus::Recovered,
        SessionStatus::Failed,
    ] {
        let id = format!("already-done-{status}");
        assert!(journal.begin(&id, "standard").success());
        assert!(journal.append_all(&sample_plan()).success());
        assert!(journal.commit(status).success());

        let mut reopener = FileJournal::new(scratch.path());
        let refused = reopener.resume(&id);
        assert!(!refused.success(), "{status} reopened");
        assert!(refused.message().contains("closed"), "{refused}");
    }
}

#[test]
fn an_active_session_is_listed_and_can_be_closed_out() {
    let scratch = ScratchDir::new();
    {
        let mut journal = FileJournal::new(scratch.path());
        assert!(journal.begin("active", "ultra").success());
        assert!(journal.append_all(&sample_plan()).success());
        assert!(journal.mark(0, MutationStatus::Applied).success());
        assert!(journal.mark(1, MutationStatus::Applied).success());
        assert!(journal.commit(SessionStatus::Committed).success());

        assert!(journal.begin("finished", "standard").success());
        assert!(journal.commit(SessionStatus::Restored).success());
        assert!(journal.begin("crashed", "standard").success());
    }

    // A restarted service sees one active session -- not the finished one,
    // not the crashed one (that is `load_incomplete`'s).
    let mut restarted = FileJournal::new(scratch.path());
    let active = restarted.load_active();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, "active");
    assert_eq!(active[0].profile_name, "ultra");
    assert_eq!(active[0].status, SessionStatus::Committed);
    assert_eq!(active[0].applied_count(), 2);
    assert_eq!(restarted.load_incomplete().len(), 1);

    // Turning it off: reopen, mark, close as Restored. The later commit
    // record wins, so the session is no longer active.
    assert!(restarted.resume("active").success());
    assert!(restarted.mark(1, MutationStatus::Reverted).success());
    assert!(restarted.mark(0, MutationStatus::Reverted).success());
    assert!(restarted.commit(SessionStatus::Restored).success());
    assert!(FileJournal::new(scratch.path()).load_active().is_empty());

    let path = scratch.path().join("active.zjl");
    let decoded = JournalCodec::decode(&fs::read(path).unwrap());
    assert!(!decoded.truncated, "{}", decoded.truncation_reason);
    assert_eq!(decoded.final_status, SessionStatus::Restored);
}

#[test]
fn a_rollback_that_died_half_way_is_still_active() {
    // Reopened and partly reverted, then the process died before its own
    // commit record: the session must still be found, or the half-reverted
    // machine would never be finished at the next start.
    let scratch = ScratchDir::new();
    {
        let mut journal = FileJournal::new(scratch.path());
        assert!(journal.begin("half", "standard").success());
        assert!(journal.append_all(&sample_plan()).success());
        assert!(journal.mark(0, MutationStatus::Applied).success());
        assert!(journal.commit(SessionStatus::Committed).success());
        assert!(journal.resume("half").success());
        assert!(journal.mark(0, MutationStatus::Reverted).success());
    }
    let active = FileJournal::new(scratch.path()).load_active();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].mutations[0].status, MutationStatus::Reverted);
}

#[test]
fn writes_after_commit_fail_instead_of_vanishing() {
    let scratch = ScratchDir::new();
    let mut journal = FileJournal::new(scratch.path());
    assert!(journal.begin("closed", "standard").success());
    assert!(journal.commit(SessionStatus::Committed).success());

    // A mark the journal cannot persist must be reported, never swallowed.
    assert!(!journal.mark(0, MutationStatus::Applied).success());
    assert!(!journal.append_all(&sample_plan()).success());
}

#[test]
fn the_journal_being_written_is_not_reported_as_incomplete() {
    let scratch = ScratchDir::new();
    let mut journal = FileJournal::new(scratch.path());
    assert!(journal.begin("live", "standard").success());
    assert!(journal.append_all(&sample_plan()).success());

    // Recovering the session that is in flight in this very process would
    // revert it under the transaction's feet.
    assert!(journal.load_incomplete().is_empty());

    // Another instance (a restarted service) does see it.
    assert_eq!(FileJournal::new(scratch.path()).load_incomplete().len(), 1);
}

#[test]
fn prune_keeps_committed_journals_and_never_deletes_incomplete_ones() {
    let scratch = ScratchDir::new();

    for i in 0..5 {
        let mut journal = FileJournal::new(scratch.path());
        assert!(
            journal
                .begin(&format!("committed-{i}"), "standard")
                .success()
        );
        assert!(journal.append_all(&sample_plan()).success());
        assert!(journal.commit(SessionStatus::Committed).success());
    }
    {
        let mut journal = FileJournal::new(scratch.path());
        assert!(journal.begin("still-open", "standard").success());
        assert!(journal.append_all(&sample_plan()).success());
        // never committed
    }

    let mut pruner = FileJournal::new(scratch.path());
    assert_eq!(pruner.prune(2), 3); // 5 committed, keep 2

    // The uncommitted one describes a machine that may still need rolling
    // back. Deleting it would destroy the only record of how to undo it.
    assert!(scratch.path().join("still-open.zjl").exists());
    assert_eq!(pruner.load_incomplete().len(), 1);
    assert_eq!(pruner.prune(2), 0);
}

#[test]
fn files_that_are_not_journals_are_ignored() {
    let scratch = ScratchDir::new();
    fs::write(scratch.path().join("notes.txt"), b"hello").unwrap();
    fs::write(scratch.path().join("garbage.zjl"), b"not a journal").unwrap();
    fs::create_dir(scratch.path().join("dir.zjl")).unwrap();

    // Garbage with the right extension has no usable header, so it has no
    // pre-state to restore. It is left alone rather than "recovered".
    let mut journal = FileJournal::new(scratch.path());
    assert!(journal.load_incomplete().is_empty());
    assert_eq!(journal.prune(0), 0);
    assert!(scratch.path().join("garbage.zjl").exists());
}
