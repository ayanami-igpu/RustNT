//! Bounded recursive search by file name.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::FmError;
use crate::listing::natural_cmp;

/// Limits for a search.
#[derive(Debug, Clone, Copy)]
pub struct SearchOptions {
    /// Include hidden files and folders.
    pub include_hidden: bool,
    /// Deepest folder level to visit (0 is the root only).
    pub max_depth: usize,
    /// Stop after this many results.
    pub max_results: usize,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            include_hidden: false,
            max_depth: 8,
            max_results: 500,
        }
    }
}

/// Finds files and folders under `root` whose name contains `query`
/// (case-insensitive). Symlinked folders are not followed. Unreadable folders
/// are skipped. Results are sorted by path.
pub fn search(root: &Path, query: &str, options: SearchOptions) -> Result<Vec<PathBuf>, FmError> {
    if fs::symlink_metadata(root).is_err() {
        return Err(FmError::NotFound(root.to_path_buf()));
    }
    let needle = query.to_lowercase();
    let mut results = Vec::new();
    if needle.is_empty() {
        return Ok(results);
    }
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(reader) = fs::read_dir(&dir) else {
            continue;
        };
        for item in reader.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            if !options.include_hidden && name.starts_with('.') {
                continue;
            }
            let path = item.path();
            if name.to_lowercase().contains(&needle) {
                results.push(path.clone());
                if results.len() >= options.max_results {
                    results.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
                    return Ok(results);
                }
            }
            let is_dir = item.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir && depth < options.max_depth {
                stack.push((path, depth + 1));
            }
        }
    }
    results.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    fn tree() -> TempDir {
        let dir = TempDir::new("fm-search").expect("tempdir");
        for file in [
            "Report.txt",
            "notes/report-final.md",
            "notes/deep/old REPORT.txt",
            ".hidden/report.txt",
            "other.txt",
        ] {
            dir.write(file, "x").expect("write");
        }
        dir
    }

    fn relative(dir: &TempDir, found: &[PathBuf]) -> Vec<String> {
        found
            .iter()
            .map(|p| {
                p.strip_prefix(dir.path())
                    .expect("prefix")
                    .display()
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn matches_case_insensitively_and_skips_hidden() {
        let dir = tree();
        let found = search(dir.path(), "report", SearchOptions::default()).expect("search");
        assert_eq!(
            relative(&dir, &found),
            vec![
                "notes/deep/old REPORT.txt",
                "notes/report-final.md",
                "Report.txt"
            ]
        );
    }

    #[test]
    fn hidden_depth_and_result_limits() {
        let dir = tree();
        let with_hidden = SearchOptions {
            include_hidden: true,
            ..SearchOptions::default()
        };
        assert_eq!(
            search(dir.path(), "report", with_hidden)
                .expect("search")
                .len(),
            4
        );

        let shallow = SearchOptions {
            max_depth: 1,
            ..SearchOptions::default()
        };
        assert_eq!(
            search(dir.path(), "report", shallow).expect("search").len(),
            2
        );

        let capped = SearchOptions {
            max_results: 1,
            ..SearchOptions::default()
        };
        assert_eq!(
            search(dir.path(), "report", capped).expect("search").len(),
            1
        );
    }

    #[test]
    fn empty_query_and_missing_root() {
        let dir = tree();
        assert!(search(dir.path(), "", SearchOptions::default())
            .expect("search")
            .is_empty());
        assert!(matches!(
            search(&dir.path().join("nope"), "a", SearchOptions::default()),
            Err(FmError::NotFound(_))
        ));
    }

    #[test]
    fn symlinked_folders_are_not_followed() {
        let dir = tree();
        std::os::unix::fs::symlink(dir.path(), dir.path().join("notes/loop")).expect("link");
        let found = search(dir.path(), "report", SearchOptions::default()).expect("search");
        assert_eq!(found.len(), 3);
    }
}
