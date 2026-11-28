//! Shared helpers for the platform tier.

// Test helpers sit outside `#[test]` functions, where clippy.toml's
// allow-unwrap-in-tests does not reach; a failed setup should abort the test.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// A scratch directory under the OS temp dir, removed on drop.
///
/// The platform tier never touches the real `%ProgramData%` journal -- a test
/// run must not be able to delete a live session's rollback data.
#[derive(Debug)]
pub struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    pub fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = format!(
            "zerphyx-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Cuts `by` bytes off the end of a file, as a power loss mid-write would.
#[allow(dead_code)] // not every test binary that includes this module uses it
pub fn shorten(path: &Path, by: u64) {
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    let size = file.metadata().unwrap().len();
    file.set_len(size - by).unwrap();
}
