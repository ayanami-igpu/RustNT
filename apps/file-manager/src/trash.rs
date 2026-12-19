//! Trash following the freedesktop.org Trash specification layout:
//! `files/` holds the items and `info/<name>.trashinfo` records where each
//! one came from, so it can be restored.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::FmError;
use crate::ops::{move_into, remove_any, unique_name};

/// One item in the trash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashItem {
    /// Name inside the trash (unique there).
    pub trash_name: String,
    /// Where the item was before it was trashed.
    pub original_path: PathBuf,
    /// Deletion time, `YYYY-MM-DDThh:mm:ss`.
    pub deletion_date: String,
}

/// A trash directory.
#[derive(Debug, Clone)]
pub struct Trash {
    root: PathBuf,
}

impl Trash {
    /// Opens (and creates, if needed) a trash at `root`.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, FmError> {
        let root = root.into();
        for sub in ["files", "info"] {
            let dir = root.join(sub);
            fs::create_dir_all(&dir).map_err(|e| FmError::io("create", &dir, e))?;
        }
        Ok(Self { root })
    }

    /// The user's trash: `$XDG_DATA_HOME/Trash` or `~/.local/share/Trash`.
    pub fn user_default() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_DATA_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })?;
        Some(base.join("Trash"))
    }

    fn files_dir(&self) -> PathBuf {
        self.root.join("files")
    }

    fn info_path(&self, trash_name: &str) -> PathBuf {
        self.root
            .join("info")
            .join(format!("{trash_name}.trashinfo"))
    }

    /// Moves `path` into the trash. `now` is the current time in seconds
    /// since the Unix epoch.
    pub fn trash(&self, path: &Path, now: u64) -> Result<TrashItem, FmError> {
        let original = fs::canonicalize(path.parent().unwrap_or(Path::new(".")))
            .map_err(|e| FmError::io("resolve", path, e))?
            .join(
                path.file_name()
                    .ok_or_else(|| FmError::InvalidName(path.display().to_string()))?,
            );
        if fs::symlink_metadata(&original).is_err() {
            return Err(FmError::NotFound(original));
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let trash_name = unique_name(&self.files_dir(), &name);
        let deletion_date = format_timestamp(now);
        let info = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            percent_encode(&original.to_string_lossy()),
            deletion_date
        );
        // Write the info file first: an info file without an item is harmless,
        // an item without an info file could never be restored.
        let info_path = self.info_path(&trash_name);
        fs::write(&info_path, info).map_err(|e| FmError::io("write", &info_path, e))?;

        // `move_into` picks the final name itself; make sure it matches by
        // moving under the unique name via a staging rename.
        let target = self.files_dir().join(&trash_name);
        if let Err(error) = fs::rename(&original, &target) {
            // Cross-device: move into the trash with its own naming, then rename.
            if let Ok(moved) = move_into(&original, &self.files_dir()) {
                if moved != target {
                    fs::rename(&moved, &target).map_err(|e| FmError::io("rename", &moved, e))?;
                }
            } else {
                let _ = fs::remove_file(&info_path);
                return Err(FmError::io("move to trash", &original, error));
            }
        }
        Ok(TrashItem {
            trash_name,
            original_path: original,
            deletion_date,
        })
    }

    /// Lists the items in the trash, sorted by trash name. Items whose info
    /// file is missing or unreadable are skipped.
    pub fn list(&self) -> Result<Vec<TrashItem>, FmError> {
        let dir = self.root.join("info");
        let mut items = Vec::new();
        for entry in fs::read_dir(&dir).map_err(|e| FmError::io("list", &dir, e))? {
            let entry = entry.map_err(|e| FmError::io("list", &dir, e))?;
            let file_name = entry.file_name().to_string_lossy().into_owned();
            let Some(trash_name) = file_name.strip_suffix(".trashinfo") else {
                continue;
            };
            if fs::symlink_metadata(self.files_dir().join(trash_name)).is_err() {
                continue;
            }
            let Ok(text) = fs::read_to_string(entry.path()) else {
                continue;
            };
            if let Some((original_path, deletion_date)) = parse_info(&text) {
                items.push(TrashItem {
                    trash_name: trash_name.to_string(),
                    original_path,
                    deletion_date,
                });
            }
        }
        items.sort_by(|a, b| a.trash_name.cmp(&b.trash_name));
        Ok(items)
    }

    /// Restores an item to its original folder. If the original name is
    /// taken, a free name is used. The original folder is recreated if gone.
    pub fn restore(&self, trash_name: &str) -> Result<PathBuf, FmError> {
        let item = self
            .list()?
            .into_iter()
            .find(|item| item.trash_name == trash_name)
            .ok_or_else(|| FmError::NotInTrash(trash_name.to_string()))?;
        let parent = item
            .original_path
            .parent()
            .ok_or_else(|| FmError::InvalidName(item.original_path.display().to_string()))?;
        fs::create_dir_all(parent).map_err(|e| FmError::io("create", parent, e))?;

        let original_name = item
            .original_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let target = parent.join(unique_name(parent, &original_name));
        let source = self.files_dir().join(trash_name);
        fs::rename(&source, &target).map_err(|e| FmError::io("restore", &source, e))?;
        let info = self.info_path(trash_name);
        fs::remove_file(&info).map_err(|e| FmError::io("delete", &info, e))?;
        Ok(target)
    }

    /// Permanently deletes one item from the trash.
    pub fn delete(&self, trash_name: &str) -> Result<(), FmError> {
        let source = self.files_dir().join(trash_name);
        if fs::symlink_metadata(&source).is_err() {
            return Err(FmError::NotInTrash(trash_name.to_string()));
        }
        remove_any(&source)?;
        let info = self.info_path(trash_name);
        if info.exists() {
            fs::remove_file(&info).map_err(|e| FmError::io("delete", &info, e))?;
        }
        Ok(())
    }

    /// Permanently deletes everything; returns how many items were removed.
    pub fn empty(&self) -> Result<usize, FmError> {
        let mut removed = 0;
        for sub in ["files", "info"] {
            let dir = self.root.join(sub);
            for entry in fs::read_dir(&dir).map_err(|e| FmError::io("list", &dir, e))? {
                let entry = entry.map_err(|e| FmError::io("list", &dir, e))?;
                remove_any(&entry.path())?;
                if sub == "files" {
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }
}

fn parse_info(text: &str) -> Option<(PathBuf, String)> {
    let mut lines = text.lines();
    if lines.next()?.trim() != "[Trash Info]" {
        return None;
    }
    let mut path = None;
    let mut date = None;
    for line in lines {
        if let Some(value) = line.strip_prefix("Path=") {
            path = percent_decode(value.trim());
        } else if let Some(value) = line.strip_prefix("DeletionDate=") {
            date = Some(value.trim().to_string());
        }
    }
    Some((PathBuf::from(path?), date?))
}

/// Percent-encodes everything except unreserved characters and `/`.
fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Formats Unix seconds as `YYYY-MM-DDThh:mm:ss` (UTC).
fn format_timestamp(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    // Civil-from-days algorithm (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    #[test]
    fn timestamps_are_formatted_in_utc() {
        assert_eq!(format_timestamp(0), "1970-01-01T00:00:00");
        assert_eq!(format_timestamp(951_782_400), "2000-02-29T00:00:00");
        assert_eq!(format_timestamp(1_700_000_000), "2023-11-14T22:13:20");
    }

    #[test]
    fn percent_coding_round_trips() {
        let text = "/home/u/My Files/100% café #1.txt";
        let encoded = percent_encode(text);
        assert!(!encoded.contains(' ') && !encoded.contains('#'));
        assert_eq!(percent_decode(&encoded).as_deref(), Some(text));
        assert_eq!(percent_decode("%zz"), None);
        assert_eq!(percent_decode("%4"), None);
    }

    #[test]
    fn trash_then_restore_round_trips() {
        let dir = TempDir::new("fm-trash").expect("tempdir");
        let file = dir.write("docs/my report.txt", "contents").expect("write");
        let trash = Trash::open(dir.path().join("trash")).expect("open");

        let item = trash.trash(&file, 1_700_000_000).expect("trash");
        assert!(!file.exists());
        assert_eq!(item.deletion_date, "2023-11-14T22:13:20");
        assert_eq!(item.trash_name, "my report.txt");
        let listed = trash.list().expect("list");
        assert_eq!(listed, vec![item.clone()]);
        assert!(item.original_path.ends_with("docs/my report.txt"));

        let restored = trash.restore("my report.txt").expect("restore");
        assert_eq!(fs::read_to_string(&restored).expect("read"), "contents");
        assert!(trash.list().expect("list").is_empty());
    }

    #[test]
    fn same_names_do_not_collide_in_the_trash() {
        let dir = TempDir::new("fm-trash-dup").expect("tempdir");
        let trash = Trash::open(dir.path().join("trash")).expect("open");
        let first = dir.write("a/f.txt", "1").expect("write");
        let second = dir.write("b/f.txt", "2").expect("write");
        let one = trash.trash(&first, 10).expect("trash 1");
        let two = trash.trash(&second, 20).expect("trash 2");
        assert_eq!(one.trash_name, "f.txt");
        assert_eq!(two.trash_name, "f (1).txt");
        assert_eq!(trash.list().expect("list").len(), 2);
    }

    #[test]
    fn restore_picks_a_free_name_and_recreates_folders() {
        let dir = TempDir::new("fm-trash-restore").expect("tempdir");
        let trash = Trash::open(dir.path().join("trash")).expect("open");
        let file = dir.write("gone/x.txt", "old").expect("write");
        trash.trash(&file, 5).expect("trash");
        fs::remove_dir(dir.path().join("gone")).expect("remove folder");
        let restored = trash.restore("x.txt").expect("restore");
        assert_eq!(
            restored,
            fs::canonicalize(dir.path())
                .expect("canon")
                .join("gone/x.txt")
        );

        trash.trash(&restored, 6).expect("trash again");
        dir.write("gone/x.txt", "new").expect("write new");
        let second = trash.restore("x.txt").expect("restore");
        assert!(second.ends_with("gone/x (1).txt"));
        assert_eq!(
            fs::read_to_string(dir.path().join("gone/x.txt")).expect("read"),
            "new"
        );
    }

    #[test]
    fn delete_and_empty_are_permanent() {
        let dir = TempDir::new("fm-trash-empty").expect("tempdir");
        let trash = Trash::open(dir.path().join("trash")).expect("open");
        for name in ["a.txt", "b.txt", "c.txt"] {
            let file = dir.write(name, "x").expect("write");
            trash.trash(&file, 1).expect("trash");
        }
        trash.delete("a.txt").expect("delete");
        assert!(matches!(trash.delete("a.txt"), Err(FmError::NotInTrash(_))));
        assert!(matches!(trash.restore("zzz"), Err(FmError::NotInTrash(_))));
        assert_eq!(trash.empty().expect("empty"), 2);
        assert!(trash.list().expect("list").is_empty());
    }

    #[test]
    fn trashing_a_missing_path_fails() {
        let dir = TempDir::new("fm-trash-missing").expect("tempdir");
        let trash = Trash::open(dir.path().join("trash")).expect("open");
        assert!(matches!(
            trash.trash(&dir.path().join("nope"), 1),
            Err(FmError::NotFound(_))
        ));
    }

    #[test]
    fn broken_info_files_are_skipped() {
        let dir = TempDir::new("fm-trash-broken").expect("tempdir");
        let trash = Trash::open(dir.path().join("trash")).expect("open");
        dir.write("trash/files/orphan", "x").expect("write");
        dir.write("trash/info/orphan.trashinfo", "garbage")
            .expect("write");
        assert!(trash.list().expect("list").is_empty());
    }
}
