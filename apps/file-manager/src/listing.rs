//! Directory listing and sorting.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::error::FmError;

/// What kind of item an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A folder.
    Directory,
    /// A regular file.
    File,
    /// A symbolic link (not followed).
    Symlink,
    /// Anything else (sockets, devices, pipes).
    Other,
}

/// One item of a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// File name.
    pub name: String,
    /// Full path.
    pub path: PathBuf,
    /// Kind of item.
    pub kind: Kind,
    /// Size in bytes (0 for folders).
    pub size: u64,
    /// Modification time in seconds since the Unix epoch, if known.
    pub modified: Option<u64>,
    /// Whether the name starts with a dot.
    pub hidden: bool,
}

/// Sort criterion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    /// Natural, case-insensitive name order.
    Name,
    /// Size, then name.
    Size,
    /// Modification time, then name.
    Modified,
    /// File extension, then name.
    Extension,
}

/// Sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    /// Smallest first.
    Ascending,
    /// Largest first.
    Descending,
}

/// Compares names in natural order: case-insensitive, with digit runs
/// compared as numbers, so `file2` sorts before `file10`.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let a: Vec<char> = a.chars().flat_map(char::to_lowercase).collect();
    let b: Vec<char> = b.chars().flat_map(char::to_lowercase).collect();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let start_a = i;
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            let start_b = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let digits_a: String = a[start_a..i].iter().collect();
            let digits_b: String = b[start_b..j].iter().collect();
            let trimmed_a = digits_a.trim_start_matches('0');
            let trimmed_b = digits_b.trim_start_matches('0');
            let order = trimmed_a
                .len()
                .cmp(&trimmed_b.len())
                .then_with(|| trimmed_a.cmp(trimmed_b))
                .then_with(|| digits_a.len().cmp(&digits_b.len()));
            if order != Ordering::Equal {
                return order;
            }
        } else {
            let order = a[i].cmp(&b[j]);
            if order != Ordering::Equal {
                return order;
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

fn extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(0) | None => "",
        Some(index) => &name[index + 1..],
    }
}

fn entry_for(path: &Path) -> Result<Entry, FmError> {
    let metadata = fs::symlink_metadata(path).map_err(|e| FmError::io("read", path, e))?;
    let file_type = metadata.file_type();
    let kind = if file_type.is_symlink() {
        Kind::Symlink
    } else if file_type.is_dir() {
        Kind::Directory
    } else if file_type.is_file() {
        Kind::File
    } else {
        Kind::Other
    };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(Entry {
        hidden: name.starts_with('.'),
        name,
        path: path.to_path_buf(),
        kind,
        size: if kind == Kind::File {
            metadata.len()
        } else {
            0
        },
        modified: metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs()),
    })
}

/// Lists a directory. Folders always come first; inside each group the
/// entries follow `key` and `order`.
pub fn list_dir(
    path: impl AsRef<Path>,
    show_hidden: bool,
    key: SortKey,
    order: SortOrder,
) -> Result<Vec<Entry>, FmError> {
    let path = path.as_ref();
    let reader = fs::read_dir(path).map_err(|e| FmError::io("list", path, e))?;
    let mut entries = Vec::new();
    for item in reader {
        let item = item.map_err(|e| FmError::io("list", path, e))?;
        // An entry can vanish between listing and inspection; skip it.
        if let Ok(entry) = entry_for(&item.path()) {
            if show_hidden || !entry.hidden {
                entries.push(entry);
            }
        }
    }
    entries.sort_by(|a, b| {
        let a_dir = a.kind == Kind::Directory;
        let b_dir = b.kind == Kind::Directory;
        if a_dir != b_dir {
            return b_dir.cmp(&a_dir);
        }
        let by_name = natural_cmp(&a.name, &b.name);
        let primary = match key {
            SortKey::Name => by_name,
            SortKey::Size => a.size.cmp(&b.size),
            SortKey::Modified => a.modified.cmp(&b.modified),
            SortKey::Extension => natural_cmp(extension(&a.name), extension(&b.name)),
        };
        let ordered = primary.then(by_name);
        match order {
            SortOrder::Ascending => ordered,
            SortOrder::Descending => ordered.reverse(),
        }
    });
    Ok(entries)
}

/// Formats a size for display, for example `1.5 KiB`.
pub fn display_size(entry: &Entry) -> String {
    match entry.kind {
        Kind::File => rustnt_memory::format_bytes(entry.size),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    #[test]
    fn natural_order_compares_numbers_numerically() {
        let mut names = vec!["file10", "File2", "file1", "file02", "alpha", "file"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            vec!["alpha", "file", "file1", "File2", "file02", "file10"]
        );
        assert_eq!(natural_cmp("a", "A"), Ordering::Equal);
        assert_eq!(natural_cmp("x9", "x10"), Ordering::Less);
        assert_eq!(natural_cmp("", "a"), Ordering::Less);
    }

    #[test]
    fn extension_ignores_leading_dot() {
        assert_eq!(extension("a.txt"), "txt");
        assert_eq!(extension(".bashrc"), "");
        assert_eq!(extension("archive.tar.gz"), "gz");
        assert_eq!(extension("noext"), "");
    }

    fn sample() -> TempDir {
        let dir = TempDir::new("fm-list").expect("tempdir");
        dir.write("b.txt", "bb").expect("write");
        dir.write("a.md", "a").expect("write");
        dir.write("c10.txt", "cccccccccc").expect("write");
        dir.write("c2.txt", "ccc").expect("write");
        dir.write(".hidden", "h").expect("write");
        dir.write("zdir/inner.txt", "x").expect("write");
        dir
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn folders_come_first_and_hidden_files_are_optional() {
        let dir = sample();
        let shown = list_dir(dir.path(), false, SortKey::Name, SortOrder::Ascending).expect("list");
        assert_eq!(
            names(&shown),
            vec!["zdir", "a.md", "b.txt", "c2.txt", "c10.txt"]
        );
        let all = list_dir(dir.path(), true, SortKey::Name, SortOrder::Ascending).expect("list");
        assert_eq!(names(&all)[1], ".hidden");
        assert!(all[1].hidden);
    }

    #[test]
    fn sorting_by_size_extension_and_direction() {
        let dir = sample();
        let by_size =
            list_dir(dir.path(), false, SortKey::Size, SortOrder::Descending).expect("list");
        assert_eq!(
            names(&by_size),
            vec!["zdir", "c10.txt", "c2.txt", "b.txt", "a.md"]
        );
        let by_ext =
            list_dir(dir.path(), false, SortKey::Extension, SortOrder::Ascending).expect("list");
        assert_eq!(
            names(&by_ext),
            vec!["zdir", "a.md", "b.txt", "c2.txt", "c10.txt"]
        );
        assert_eq!(by_size[0].kind, Kind::Directory);
        assert_eq!(by_size[1].size, 10);
        assert_eq!(display_size(&by_size[1]), "10 B");
        assert_eq!(display_size(&by_size[0]), "");
    }

    #[test]
    fn symlinks_are_reported_without_following() {
        let dir = sample();
        std::os::unix::fs::symlink(dir.path().join("zdir"), dir.path().join("link")).expect("link");
        let entries =
            list_dir(dir.path(), false, SortKey::Name, SortOrder::Ascending).expect("list");
        let link = entries
            .iter()
            .find(|e| e.name == "link")
            .expect("link entry");
        assert_eq!(link.kind, Kind::Symlink);
    }

    #[test]
    fn listing_a_missing_directory_fails_with_context() {
        let error = list_dir(
            "/definitely/not/here",
            false,
            SortKey::Name,
            SortOrder::Ascending,
        )
        .expect_err("must fail");
        assert!(error.to_string().contains("/definitely/not/here"));
    }
}
