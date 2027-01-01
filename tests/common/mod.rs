/*
 * Helpers shared by the integration test suites. A directory module, so cargo
 * does not build it as a test suite of its own.
 */

use std::path::{Path, PathBuf};

// Deletes its directory on drop, so it may only ever hold one the test created.
pub struct TempDirectory(PathBuf);

impl TempDirectory {
    pub fn path(&self) -> &Path {
        &self.0
    }

    // Skips names already taken: the cleanup may only delete what the test created.
    pub fn create(prefix: &str) -> Self {
        let process_id = std::process::id();
        let mut attempt = 0;
        loop {
            let root = std::env::temp_dir().join(format!("{prefix}-{process_id}-{attempt}"));
            match std::fs::create_dir(&root) {
                Ok(()) => return Self(root),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => attempt += 1,
                Err(error) => panic!("cannot create {}: {error}", root.display()),
            }
        }
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
