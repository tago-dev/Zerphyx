//! Platform tier: the `%ProgramData%\Zerphyx` ACL against the real file
//! system.
//!
//! These never touch the real `%ProgramData%`: every test works in its own
//! temp folder. Unelevated (a developer shell) they apply the DACL without
//! changing the owner and check that a standard user is locked out;
//! elevated (the CI runner) they run the full preparation, owner included.
//! CI sets `ZERPHYX_EXPECT_ELEVATED=1`, so the elevated tests cannot pass
//! there by being skipped.

#![cfg(windows)]
// Helpers outside `#[test]` functions abort the test on a broken setup.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use zerphyx_core::Privilege;
use zerphyx_platform::data_directory::{directory_sddl, has_data_dacl, prepare_data_directory_at};
use zerphyx_platform::{Owner, PrivilegeAdapter, secure_directory};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "zerphyx-acl-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn dir(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Folders secured unelevated stay deletable: the temp parent grants
        // its owner the right to delete children.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn elevated() -> bool {
    let elevated = PrivilegeAdapter.is_elevated();
    if std::env::var_os("ZERPHYX_EXPECT_ELEVATED").is_some() {
        assert!(
            elevated,
            "ZERPHYX_EXPECT_ELEVATED is set but the tests are not elevated"
        );
    }
    elevated
}

/// The DACL entries of an SDDL string, sorted.
fn entries(sddl: &str) -> Vec<String> {
    let dacl = sddl.split_once("D:").map_or("", |(_, dacl)| dacl);
    let mut found: Vec<String> = dacl
        .split('(')
        .skip(1)
        .map(|entry| entry.trim_end_matches(')').to_owned())
        .collect();
    found.sort_unstable();
    found
}

fn can_create_a_file_in(dir: &Path) -> bool {
    std::fs::write(dir.join("probe.txt"), b"x").is_ok()
}

// ---------------------------------------------------------------------------
// Runs everywhere
// ---------------------------------------------------------------------------

#[test]
fn the_data_dacl_is_applied_and_reads_back_exactly() {
    let scratch = Scratch::new();
    let dir = scratch.dir("data");

    secure_directory(&dir, Owner::Keep).unwrap();

    let sddl = directory_sddl(&dir).unwrap();
    assert!(has_data_dacl(&sddl), "{sddl}");
}

#[test]
fn a_secured_folder_is_read_only_for_a_standard_user() {
    let elevated = elevated();
    let scratch = Scratch::new();
    let dir = scratch.dir("data");
    assert!(
        can_create_a_file_in(&dir),
        "the temp folder starts writable"
    );
    std::fs::remove_file(dir.join("probe.txt")).unwrap();

    secure_directory(&dir, Owner::Keep).unwrap();

    if elevated {
        // Administrators keep full control.
        assert!(can_create_a_file_in(&dir));
    } else {
        // The point of the whole ACL: a user process cannot forge a journal.
        let refused = std::fs::write(dir.join("forged.zjl"), b"x").unwrap_err();
        assert_eq!(
            refused.kind(),
            std::io::ErrorKind::PermissionDenied,
            "{refused}"
        );
        // Reading and listing still work, so the UI can show history.
        assert!(std::fs::read_dir(&dir).is_ok());
    }
}

#[test]
fn a_junction_is_refused_and_its_target_is_left_alone() {
    let scratch = Scratch::new();
    let target = scratch.dir("target");
    let link = scratch.0.join("Zerphyx");
    // Junctions need no elevation -- which is exactly why a user could plant
    // one at %ProgramData%\Zerphyx.
    let made = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&link)
        .arg(&target)
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let before = directory_sddl(&target).unwrap();

    let refused = secure_directory(&link, Owner::Keep).unwrap_err();
    assert!(refused.contains("junction"), "{refused}");
    assert_eq!(
        directory_sddl(&target).unwrap(),
        before,
        "the junction's target had its ACL changed"
    );
    // reading the ACL through a junction is refused too
    assert!(directory_sddl(&link).is_err());

    std::fs::remove_dir(&link).unwrap(); // removes the junction, not the target
    assert!(target.exists());
}

#[test]
fn files_and_missing_paths_are_refused() {
    let scratch = Scratch::new();
    let file = scratch.0.join("file.txt");
    std::fs::write(&file, b"x").unwrap();

    assert!(
        secure_directory(&file, Owner::Keep)
            .unwrap_err()
            .contains("not a directory")
    );
    assert!(secure_directory(&scratch.0.join("missing"), Owner::Keep).is_err());
}

// ---------------------------------------------------------------------------
// Elevated: the full preparation the service runs
// ---------------------------------------------------------------------------

#[test]
fn preparation_secures_the_root_and_the_journal_and_takes_ownership() {
    if !elevated() {
        // Unelevated, taking ownership for Administrators must fail -- not
        // silently leave the folder owned by whoever created it.
        let scratch = Scratch::new();
        let refused = prepare_data_directory_at(&scratch.0.join("Zerphyx")).unwrap_err();
        assert!(refused.contains("cannot"), "{refused}");
        return;
    }
    let scratch = Scratch::new();
    let root = scratch.0.join("Zerphyx");
    let journal = prepare_data_directory_at(&root).unwrap();
    assert_eq!(journal, root.join("journal"));

    for dir in [&root, &journal] {
        let sddl = directory_sddl(dir).unwrap();
        assert!(sddl.starts_with("O:BA"), "{}: {sddl}", dir.display());
        assert!(has_data_dacl(&sddl), "{}: {sddl}", dir.display());
    }

    // Whatever the service creates inside inherits exactly the three
    // entries -- nothing more permissive.
    let child = journal.join("child");
    std::fs::create_dir(&child).unwrap();
    assert_eq!(
        entries(&directory_sddl(&child).unwrap()),
        [
            "A;OICIID;0x1200a9;;;BU",
            "A;OICIID;FA;;;BA",
            "A;OICIID;FA;;;SY"
        ]
    );

    // Running it again on an already-prepared folder is harmless.
    assert_eq!(prepare_data_directory_at(&root).unwrap(), journal);
}
