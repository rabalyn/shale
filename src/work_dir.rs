//! A temporary folder for one run of a program that works in files (a TeX compile, the unpacking of a
//! managed install): private to the user and removed when it is dropped. A core helper, so the git
//! service (managed git install) needs nothing from an add-on (EXT-093).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
static NEXT_IN: AtomicU64 = AtomicU64::new(0);

/// A temporary folder for one compile: private to the user, removed when it is dropped, so it is
/// also removed after a failure.
pub struct WorkDir(PathBuf);

impl WorkDir {
    pub fn new() -> std::io::Result<WorkDir> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = crate::fsutil::private_temp_root("shale-tex")?;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let dir = root.join(format!("{}-{}-{nanos}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
        crate::fsutil::create_private_dir_new(&dir)?;
        Ok(WorkDir(dir))
    }

    /// Tests: a work folder below `parent` (whose name may have spaces).
    #[cfg(test)]
    pub fn new_in(parent: &Path) -> std::io::Result<WorkDir> {
        std::fs::create_dir_all(parent)?;
        let dir = parent.join(format!("work-{}", NEXT_IN.fetch_add(1, Ordering::SeqCst)));
        crate::fsutil::create_private_dir_new(&dir)?;
        Ok(WorkDir(dir))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Put a file into the folder (a name without folders; an existing file is not replaced).
    pub fn write(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        crate::fsutil::create_new(&self.0.join(name), bytes)
    }

    /// Put new content into a file that is there.
    pub(crate) fn replace(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        crate::fsutil::write_atomic(&self.0.join(name), bytes)
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
