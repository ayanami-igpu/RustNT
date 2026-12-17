//! Test helpers shared by RustNT crates. Use only as a dev-dependency.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A uniquely named temporary directory that is removed on drop.
#[derive(Debug)]
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// Creates a new empty directory under the system temporary directory.
    pub fn new(prefix: &str) -> io::Result<Self> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("{prefix}-{}-{nanos}-{unique}", std::process::id()));
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }

    /// Returns the directory path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes a file relative to the directory, creating parent directories.
    pub fn write(&self, relative: &str, contents: &str) -> io::Result<PathBuf> {
        let target = self.path.join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, contents)?;
        Ok(target)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_writes_and_cleans_up() {
        let path;
        {
            let dir = TempDir::new("rustnt-testutil").expect("create temp dir");
            path = dir.path().to_path_buf();
            let file = dir.write("a/b.txt", "hello").expect("write file");
            assert_eq!(fs::read_to_string(file).expect("read file"), "hello");
            assert!(path.exists());
        }
        assert!(!path.exists());
    }

    #[test]
    fn directories_are_unique() {
        let first = TempDir::new("rustnt-testutil").expect("create first");
        let second = TempDir::new("rustnt-testutil").expect("create second");
        assert_ne!(first.path(), second.path());
    }
}
