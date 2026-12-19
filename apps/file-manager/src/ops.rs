//! Copy, move, rename and create operations.
//!
//! Nothing here overwrites an existing file: when a name is taken, the new
//! item gets a free name such as `report (1).txt`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::error::FmError;

/// Checks that `name` is a single, usable path component.
pub fn validate_name(name: &str) -> Result<(), FmError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\0')
        || name.len() > 255
    {
        return Err(FmError::InvalidName(name.to_string()));
    }
    Ok(())
}

/// Returns `name` if it is free in `dir`, otherwise the first free
/// `stem (N).ext`.
pub fn unique_name(dir: &Path, name: &str) -> String {
    if fs::symlink_metadata(dir.join(name)).is_err() {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(index) if index > 0 => (&name[..index], &name[index..]),
        _ => (name, ""),
    };
    let mut counter = 1u32;
    loop {
        let candidate = format!("{stem} ({counter}){ext}");
        if fs::symlink_metadata(dir.join(&candidate)).is_err() {
            return candidate;
        }
        counter += 1;
    }
}

fn file_name(path: &Path) -> Result<String, FmError> {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| FmError::InvalidName(path.display().to_string()))
}

fn ensure_exists(path: &Path) -> Result<(), FmError> {
    if fs::symlink_metadata(path).is_err() {
        return Err(FmError::NotFound(path.to_path_buf()));
    }
    Ok(())
}

fn ensure_not_inside(source: &Path, dest_dir: &Path) -> Result<(), FmError> {
    let source_real = fs::canonicalize(source).map_err(|e| FmError::io("resolve", source, e))?;
    let dest_real = fs::canonicalize(dest_dir).map_err(|e| FmError::io("resolve", dest_dir, e))?;
    let source_is_dir = fs::symlink_metadata(source)
        .map(|m| m.is_dir())
        .unwrap_or(false);
    if source_is_dir && dest_real.starts_with(&source_real) {
        return Err(FmError::IntoItself(source.to_path_buf()));
    }
    Ok(())
}

fn copy_recursive(source: &Path, target: &Path) -> Result<(), FmError> {
    let metadata = fs::symlink_metadata(source).map_err(|e| FmError::io("read", source, e))?;
    let file_type = metadata.file_type();
    if file_type.is_symlink() {
        let link = fs::read_link(source).map_err(|e| FmError::io("read link", source, e))?;
        std::os::unix::fs::symlink(&link, target).map_err(|e| FmError::io("create link", target, e))
    } else if file_type.is_dir() {
        fs::create_dir(target).map_err(|e| FmError::io("create", target, e))?;
        let reader = fs::read_dir(source).map_err(|e| FmError::io("list", source, e))?;
        for item in reader {
            let item = item.map_err(|e| FmError::io("list", source, e))?;
            copy_recursive(&item.path(), &target.join(item.file_name()))?;
        }
        fs::set_permissions(target, metadata.permissions())
            .map_err(|e| FmError::io("set permissions on", target, e))
    } else if file_type.is_file() {
        fs::copy(source, target)
            .map(|_| ())
            .map_err(|e| FmError::io("copy", source, e))
    } else {
        Ok(()) // sockets, devices and pipes are not copied
    }
}

/// Copies a file or folder into `dest_dir` and returns the new path.
pub fn copy_into(source: &Path, dest_dir: &Path) -> Result<PathBuf, FmError> {
    ensure_exists(source)?;
    ensure_not_inside(source, dest_dir)?;
    let name = unique_name(dest_dir, &file_name(source)?);
    let target = dest_dir.join(name);
    if let Err(error) = copy_recursive(source, &target) {
        let _ = remove_any(&target); // do not leave a half-copied tree behind
        return Err(error);
    }
    Ok(target)
}

/// Moves a file or folder into `dest_dir` and returns the new path.
///
/// Uses a rename when possible and falls back to copy and delete across file
/// systems; the source is removed only after the copy succeeded.
pub fn move_into(source: &Path, dest_dir: &Path) -> Result<PathBuf, FmError> {
    ensure_exists(source)?;
    ensure_not_inside(source, dest_dir)?;
    let name = unique_name(dest_dir, &file_name(source)?);
    let target = dest_dir.join(name);
    match fs::rename(source, &target) {
        Ok(()) => Ok(target),
        Err(error)
            if error.kind() == io::ErrorKind::CrossesDevices
                || error.raw_os_error() == Some(18) =>
        {
            if let Err(copy_error) = copy_recursive(source, &target) {
                let _ = remove_any(&target);
                return Err(copy_error);
            }
            remove_any(source)?;
            Ok(target)
        }
        Err(error) => Err(FmError::io("move", source, error)),
    }
}

/// Renames an item inside its folder. Fails if the new name is taken.
pub fn rename(path: &Path, new_name: &str) -> Result<PathBuf, FmError> {
    validate_name(new_name)?;
    ensure_exists(path)?;
    let parent = path
        .parent()
        .ok_or_else(|| FmError::InvalidName(path.display().to_string()))?;
    let target = parent.join(new_name);
    if target == path {
        return Ok(target);
    }
    if fs::symlink_metadata(&target).is_ok() {
        return Err(FmError::AlreadyExists(target));
    }
    fs::rename(path, &target).map_err(|e| FmError::io("rename", path, e))?;
    Ok(target)
}

/// Creates a new folder, using a free name if `name` is taken.
pub fn create_dir(dir: &Path, name: &str) -> Result<PathBuf, FmError> {
    validate_name(name)?;
    let target = dir.join(unique_name(dir, name));
    fs::create_dir(&target).map_err(|e| FmError::io("create", &target, e))?;
    Ok(target)
}

/// Creates a new empty file, using a free name if `name` is taken.
pub fn create_file(dir: &Path, name: &str) -> Result<PathBuf, FmError> {
    validate_name(name)?;
    let target = dir.join(unique_name(dir, name));
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(|e| FmError::io("create", &target, e))?;
    Ok(target)
}

/// Deletes a file or folder permanently. Symlinks are removed, not followed.
pub fn remove_any(path: &Path) -> Result<(), FmError> {
    let metadata = fs::symlink_metadata(path).map_err(|e| FmError::io("read", path, e))?;
    let result = if metadata.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    result.map_err(|e| FmError::io("delete", path, e))
}

/// Total size in bytes of the files under `path` (symlinks are not followed).
pub fn total_size(path: &Path) -> Result<u64, FmError> {
    let metadata = fs::symlink_metadata(path).map_err(|e| FmError::io("read", path, e))?;
    if !metadata.is_dir() {
        return Ok(if metadata.is_file() {
            metadata.len()
        } else {
            0
        });
    }
    let mut total = 0;
    for item in fs::read_dir(path).map_err(|e| FmError::io("list", path, e))? {
        let item = item.map_err(|e| FmError::io("list", path, e))?;
        total += total_size(&item.path())?;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    #[test]
    fn unique_names_count_up_and_keep_extensions() {
        let dir = TempDir::new("fm-unique").expect("tempdir");
        assert_eq!(unique_name(dir.path(), "a.txt"), "a.txt");
        dir.write("a.txt", "").expect("write");
        assert_eq!(unique_name(dir.path(), "a.txt"), "a (1).txt");
        dir.write("a (1).txt", "").expect("write");
        assert_eq!(unique_name(dir.path(), "a.txt"), "a (2).txt");
        dir.write(".env", "").expect("write");
        assert_eq!(unique_name(dir.path(), ".env"), ".env (1)");
    }

    #[test]
    fn names_are_validated() {
        for bad in ["", ".", "..", "a/b", "a\0b"] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
        assert!(validate_name(&"x".repeat(256)).is_err());
        assert!(validate_name("ok name.txt").is_ok());
    }

    #[test]
    fn copy_duplicates_trees_and_never_overwrites() {
        let dir = TempDir::new("fm-copy").expect("tempdir");
        dir.write("src/a.txt", "alpha").expect("write");
        dir.write("src/sub/b.txt", "beta").expect("write");
        std::os::unix::fs::symlink("a.txt", dir.path().join("src/link")).expect("link");
        fs::create_dir(dir.path().join("dest")).expect("dest");

        let copied = copy_into(&dir.path().join("src"), &dir.path().join("dest")).expect("copy");
        assert_eq!(copied, dir.path().join("dest/src"));
        assert_eq!(
            fs::read_to_string(copied.join("sub/b.txt")).expect("read"),
            "beta"
        );
        assert_eq!(
            fs::read_link(copied.join("link")).expect("link"),
            Path::new("a.txt")
        );

        let again = copy_into(&dir.path().join("src"), &dir.path().join("dest")).expect("copy 2");
        assert_eq!(again, dir.path().join("dest/src (1)"));
        assert_eq!(
            fs::read_to_string(dir.path().join("src/a.txt")).expect("read"),
            "alpha"
        );
    }

    #[test]
    fn a_folder_cannot_be_copied_or_moved_into_itself() {
        let dir = TempDir::new("fm-self").expect("tempdir");
        dir.write("a/b/c.txt", "x").expect("write");
        let inside = dir.path().join("a/b");
        assert!(matches!(
            copy_into(&dir.path().join("a"), &inside),
            Err(FmError::IntoItself(_))
        ));
        assert!(matches!(
            move_into(&dir.path().join("a"), &inside),
            Err(FmError::IntoItself(_))
        ));
        assert!(matches!(
            copy_into(&dir.path().join("a"), &dir.path().join("a")),
            Err(FmError::IntoItself(_))
        ));
        assert!(inside.join("c.txt").exists());
    }

    #[test]
    fn move_relocates_and_avoids_collisions() {
        let dir = TempDir::new("fm-move").expect("tempdir");
        dir.write("one/f.txt", "1").expect("write");
        dir.write("two/f.txt", "2").expect("write");
        let moved =
            move_into(&dir.path().join("one/f.txt"), &dir.path().join("two")).expect("move");
        assert_eq!(moved, dir.path().join("two/f (1).txt"));
        assert!(!dir.path().join("one/f.txt").exists());
        assert_eq!(
            fs::read_to_string(dir.path().join("two/f.txt")).expect("read"),
            "2"
        );
        assert!(matches!(
            move_into(&dir.path().join("nope"), &dir.path().join("two")),
            Err(FmError::NotFound(_))
        ));
    }

    #[test]
    fn rename_refuses_to_overwrite_and_bad_names() {
        let dir = TempDir::new("fm-rename").expect("tempdir");
        let a = dir.write("a.txt", "a").expect("write");
        dir.write("b.txt", "b").expect("write");
        assert!(matches!(
            rename(&a, "b.txt"),
            Err(FmError::AlreadyExists(_))
        ));
        assert!(matches!(rename(&a, "x/y"), Err(FmError::InvalidName(_))));
        assert_eq!(rename(&a, "a.txt").expect("same name"), a);
        let renamed = rename(&a, "c.txt").expect("rename");
        assert!(renamed.exists() && !a.exists());
    }

    #[test]
    fn create_remove_and_measure() {
        let dir = TempDir::new("fm-create").expect("tempdir");
        let folder = create_dir(dir.path(), "New Folder").expect("dir");
        let second = create_dir(dir.path(), "New Folder").expect("dir 2");
        assert_eq!(
            second.file_name().and_then(|n| n.to_str()),
            Some("New Folder (1)")
        );
        let file = create_file(&folder, "n.txt").expect("file");
        fs::write(&file, "12345").expect("write");
        dir.write("New Folder/deep/m.txt", "123").expect("write");
        assert_eq!(total_size(&folder).expect("size"), 8);

        std::os::unix::fs::symlink(&folder, dir.path().join("l")).expect("link");
        remove_any(&dir.path().join("l")).expect("remove link");
        assert!(folder.exists(), "removing a link keeps the target");
        remove_any(&folder).expect("remove tree");
        assert!(!folder.exists());
    }
}
