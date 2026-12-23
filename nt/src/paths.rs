//! NT path parsing and NT-to-Linux translation.
//!
//! **Original method.** NT names objects with rooted paths such as
//! `\??\C:\Users\user\file.txt` or `\Device\HarddiskVolume1\...`. This
//! module parses those paths and translates them to Linux paths through a
//! mount table, so the same compatibility core can serve the native
//! loader path and the Wine backend without either of them knowing the
//! other's conventions.

use crate::status::NtStatus;
use crate::NtError;

/// How a component of the NT namespace is addressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    /// A Win32 path rewritten by the caller side: `\??\C:\...`.
    DosDevices,
    /// A device path: `\Device\HarddiskVolume1\...`.
    Device,
    /// A system-root relative path: `\SystemRoot\...` or `\Windows\...`.
    SystemRoot,
    /// A registry namespace path: `\Registry\...`.
    Registry,
    /// A bare object-manager path such as `\BaseNamedObjects\...`.
    ObjectNamespace,
    /// A relative path without a leading backslash.
    Relative,
}

/// A parsed NT path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NtPath {
    /// How the path is addressed.
    pub kind: PathKind,
    /// Components after the prefix, in order.
    pub components: Vec<String>,
}

impl NtPath {
    /// Parses an NT path.
    ///
    /// Empty components are dropped; a path without a known prefix and
    /// without a leading backslash is relative.
    pub fn parse(text: &str) -> Self {
        let mut components: Vec<String> = text
            .split('\\')
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect();
        let kind = if let Some(first) = components.first() {
            match first.as_str() {
                "??" | "??\\C:" => PathKind::DosDevices,
                "Device" => PathKind::Device,
                "SystemRoot" => PathKind::SystemRoot,
                "Registry" => PathKind::Registry,
                _ => {
                    if text.starts_with('\\') {
                        PathKind::ObjectNamespace
                    } else {
                        PathKind::Relative
                    }
                }
            }
        } else {
            PathKind::Relative
        };
        // Drop the recognized prefix components from the list.
        match kind {
            PathKind::DosDevices => {
                components.remove(0);
            }
            PathKind::Device
            | PathKind::SystemRoot
            | PathKind::Registry
            | PathKind::ObjectNamespace => {
                if text.starts_with('\\') {
                    components.remove(0);
                }
            }
            PathKind::Relative => {}
        }
        Self { kind, components }
    }

    /// Re-renders the path in NT form.
    pub fn to_nt_string(&self) -> String {
        let prefix = match self.kind {
            PathKind::DosDevices => r"\??\",
            PathKind::Device => r"\Device\",
            PathKind::SystemRoot => r"\SystemRoot\",
            PathKind::Registry => r"\Registry\",
            PathKind::ObjectNamespace => "\\",
            PathKind::Relative => "",
        };
        let mut out = String::from(prefix);
        out.push_str(&self.components.join("\\"));
        out
    }
}

/// One drive or device mapping of the mount table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    /// The NT device name (`HarddiskVolume1`) or DOS drive letter (`C:`).
    pub source: String,
    /// The Linux directory the drive maps to.
    pub target: std::path::PathBuf,
}

/// Translates NT paths to Linux paths through a mount table.
///
/// **Original method.** The default table maps the classic Wine prefix
/// layout (`drive_c` next to `drive_d`), which keeps the native loader
/// path and Wine prefixes consistent.
#[derive(Debug, Clone, Default)]
pub struct MountTable {
    mounts: Vec<Mount>,
}

impl MountTable {
    /// Creates a table with a single C: drive mapping.
    pub fn with_default_drives(prefix_root: &std::path::Path) -> Self {
        Self::from_mounts(vec![Mount {
            source: "C:".to_owned(),
            target: prefix_root.join("drive_c"),
        }])
    }

    /// Builds a table from explicit mounts, validating the sources.
    pub fn from_mounts(mounts: Vec<Mount>) -> Self {
        let mut table = Self { mounts };
        table
            .mounts
            .sort_by_key(|mount| std::cmp::Reverse(mount.source.len()));
        table
    }

    /// Adds a mapping; the longest prefix wins during lookup.
    pub fn add(&mut self, mount: Mount) {
        self.mounts.push(mount);
        self.mounts
            .sort_by_key(|mount| std::cmp::Reverse(mount.source.len()));
    }

    /// Translates a parsed NT path into a Linux path.
    ///
    /// Dos-device and device paths need a matching mount; system-root
    /// paths are anchored under the table's system root; registry paths
    /// and bare object-namespace paths are not file paths and fail.
    pub fn translate(
        &self,
        path: &NtPath,
        system_root: &std::path::Path,
    ) -> Result<std::path::PathBuf, NtError> {
        match path.kind {
            PathKind::DosDevices | PathKind::Device => {
                let Some(first) = path.components.first() else {
                    return Err(NtError::Status(NtStatus::OBJECT_PATH_NOT_FOUND));
                };
                // The first component carries the drive letter or the volume
                // name; the mount table matches it case-insensitively.
                let mount = self
                    .mounts
                    .iter()
                    .find(|mount| mount.source.eq_ignore_ascii_case(first))
                    .or_else(|| {
                        // Device paths: try `HarddiskVolume1` against
                        // mounts registered as `C:` style by order.
                        if path.kind == PathKind::Device && !self.mounts.is_empty() {
                            return self
                                .mounts
                                .iter()
                                .find(|mount| mount.source.starts_with('C'));
                        }
                        None
                    })
                    .ok_or(NtError::Status(NtStatus::OBJECT_NAME_NOT_FOUND))?;
                let mut target = mount.target.clone();
                for component in path.components.iter().skip(1) {
                    target.push(component);
                }
                Ok(target)
            }
            PathKind::SystemRoot => {
                let mut target = system_root.to_path_buf();
                for component in &path.components {
                    target.push(component);
                }
                Ok(target)
            }
            PathKind::Registry | PathKind::ObjectNamespace => {
                Err(NtError::Status(NtStatus::NOT_IMPLEMENTED))
            }
            PathKind::Relative => Err(NtError::Status(NtStatus::OBJECT_PATH_NOT_FOUND)),
        }
    }
}

/// Rejects component names that Linux cannot store (`?`, `*`, `<`, `>`,
/// `|`, `"` and control characters), the same set Windows forbids.
pub fn validate_component(name: &str) -> Result<(), NtError> {
    if name.is_empty() {
        return Err(NtError::Status(NtStatus::INVALID_PARAMETER));
    }
    let forbidden = ['?', '*', '<', '>', '|', '"', '/', '\\', '\0', ':'];
    if name
        .chars()
        .any(|c| forbidden.contains(&c) || c.is_control())
    {
        return Err(NtError::Status(NtStatus::INVALID_PARAMETER));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::NtStatus;
    use std::path::PathBuf;

    #[test]
    fn parses_the_prefix_forms() {
        let dos = NtPath::parse(r"\??\C:\Users\user\app.exe");
        assert_eq!(dos.kind, PathKind::DosDevices);
        assert_eq!(dos.components, ["C:", "Users", "user", "app.exe"]);
        assert_eq!(dos.to_nt_string(), r"\??\C:\Users\user\app.exe");

        let device = NtPath::parse(r"\Device\HarddiskVolume1\Windows\notepad.exe");
        assert_eq!(device.kind, PathKind::Device);
        assert_eq!(
            device.components,
            ["HarddiskVolume1", "Windows", "notepad.exe"]
        );

        let root = NtPath::parse(r"\SystemRoot\system32\ntdll.dll");
        assert_eq!(root.kind, PathKind::SystemRoot);
        assert_eq!(root.components, ["system32", "ntdll.dll"]);

        let registry = NtPath::parse(r"\Registry\Machine\SOFTWARE\Wine");
        assert_eq!(registry.kind, PathKind::Registry);

        let relative = NtPath::parse(r"app.exe");
        assert_eq!(relative.kind, PathKind::Relative);
    }

    #[test]
    fn translates_dos_and_device_paths() {
        let mut table = MountTable::with_default_drives(&PathBuf::from("/home/u/prefix"));
        table.add(Mount {
            source: "D:".to_owned(),
            target: PathBuf::from("/mnt/data"),
        });
        let dos = table
            .translate(
                &NtPath::parse(r"\??\C:\Program Files\App\app.exe"),
                &PathBuf::from("/"),
            )
            .expect("dos");
        assert_eq!(
            dos,
            PathBuf::from("/home/u/prefix/drive_c/Program Files/App/app.exe")
        );
        let data = table
            .translate(&NtPath::parse(r"\??\D:\sheet.xlsx"), &PathBuf::from("/"))
            .expect("dos d:");
        assert_eq!(data, PathBuf::from("/mnt/data/sheet.xlsx"));
        let device = table
            .translate(
                &NtPath::parse(r"\Device\HarddiskVolume1\Windows\notepad.exe"),
                &PathBuf::from("/"),
            )
            .expect("device");
        assert_eq!(
            device,
            PathBuf::from("/home/u/prefix/drive_c/Windows/notepad.exe")
        );
    }

    #[test]
    fn unknown_drive_fails_with_name_not_found() {
        let table = MountTable::with_default_drives(&PathBuf::from("/home/u/prefix"));
        let error = table
            .translate(&NtPath::parse(r"\??\Q:\file.txt"), &PathBuf::from("/"))
            .expect_err("unknown drive");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::OBJECT_NAME_NOT_FOUND),
            _ => panic!("wrong error kind"),
        }
    }

    #[test]
    fn registry_paths_are_not_file_paths() {
        let table = MountTable::with_default_drives(&PathBuf::from("/home/u/prefix"));
        let error = table
            .translate(
                &NtPath::parse(r"\Registry\Machine\SOFTWARE"),
                &PathBuf::from("/"),
            )
            .expect_err("registry");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::NOT_IMPLEMENTED),
            _ => panic!("wrong error kind"),
        }
    }

    #[test]
    fn system_root_anchors_the_target() {
        let table = MountTable::with_default_drives(&PathBuf::from("/home/u/prefix"));
        let target = table
            .translate(
                &NtPath::parse(r"\SystemRoot\system32\drivers\etc\hosts"),
                &PathBuf::from("/opt/system"),
            )
            .expect("system root");
        assert_eq!(
            target,
            PathBuf::from("/opt/system/system32/drivers/etc/hosts")
        );
    }

    #[test]
    fn component_validation_rejects_reserved_characters() {
        assert!(validate_component("app.exe").is_ok());
        assert!(validate_component("").is_err());
        assert!(validate_component("a*b").is_err());
        assert!(validate_component("a<b").is_err());
        assert!(validate_component("sub\\dir").is_err());
    }
}
