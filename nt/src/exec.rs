//! Hybrid execution planning: native loader path vs Wine backend.
//!
//! **Original method.** This module ties the ported NT pieces together
//! into AyanamiOS's staged compatibility strategy:
//!
//! 1. Analyse the PE image (machine, subsystem, imports, checksum).
//! 2. Choose a backend: the native Rust loader path when the image can be
//!    served by the built-in environment, otherwise the Wine backend from
//!    [`rustnt_compat`].
//! 3. Wrap the launch in the sandbox profile from [`rustnt_security`].
//! 4. Emit an execution plan that both backends share, so the CLI and the
//!    future compositor can launch programs through one code path.

use std::path::{Path, PathBuf};

use rustnt_compat::runner::LaunchCommand;
use rustnt_security::sandbox::SandboxProfile;

use crate::loader::{machine_supported_natively, SymbolProvider};
use crate::paths::{MountTable, NtPath};
use crate::pe::{Machine, PeImage, Subsystem};
use crate::status::NtStatus;
use crate::NtError;

/// Which backend will run the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// The native Rust loader path (built-in environment).
    NativeLoader,
    /// The Wine backend (full Win32 emulation).
    Wine,
    /// The Proton backend (Wine with a graphics stack).
    Proton,
}

impl Backend {
    /// A short name used in reports and CLI output.
    pub fn name(self) -> &'static str {
        match self {
            Self::NativeLoader => "native-loader",
            Self::Wine => "wine",
            Self::Proton => "proton",
        }
    }
}

/// The analysis part of a plan.
#[derive(Debug, Clone)]
pub struct PeAnalysis {
    /// Target machine.
    pub machine: Machine,
    /// Subsystem.
    pub subsystem: Subsystem,
    /// Whether the file is a library.
    pub is_dll: bool,
    /// Whether the image is 64-bit.
    pub is_pe32_plus: bool,
    /// Entry point RVA.
    pub entry_point: u32,
    /// Imported libraries, in table order.
    pub imported_libraries: Vec<String>,
    /// Number of imported symbols.
    pub imported_symbols: usize,
    /// Whether the header checksum matches.
    pub checksum_ok: bool,
    /// Whether the native loader path can serve this image.
    pub native_capable: bool,
}

/// The launch part of a plan.
#[derive(Debug, Clone)]
pub struct ExecutionPlan {
    /// The chosen backend.
    pub backend: Backend,
    /// The analysis that led to the choice.
    pub analysis: PeAnalysis,
    /// Linux-side path of the image.
    pub linux_path: PathBuf,
    /// The translated NT path, kept for diagnostics.
    pub nt_path: String,
    /// Program arguments.
    pub arguments: Vec<String>,
    /// Sandbox to wrap the launch in.
    pub sandbox: SandboxProfile,
    /// The environment variables the backend needs.
    pub environment: Vec<(String, String)>,
    /// The full argv, sandbox wrapper included, ready to spawn.
    pub argv: Vec<String>,
}

/// Builds execution plans for Windows programs.
#[derive(Debug, Clone)]
pub struct ExecPlanner {
    mounts: MountTable,
    system_root: PathBuf,
    prefix_root: PathBuf,
    wine_path: Option<PathBuf>,
    sandbox: SandboxProfile,
}

impl ExecPlanner {
    /// Creates a planner with the default Wine-prefix layout.
    ///
    /// `prefix_root` is the Linux directory that holds `drive_c` and the
    /// rest of the Wine prefix; `system_root` is where the compatibility
    /// core keeps its Windows system files.
    pub fn new(prefix_root: &Path, system_root: &Path) -> Self {
        Self {
            mounts: MountTable::with_default_drives(prefix_root),
            system_root: system_root.to_path_buf(),
            prefix_root: prefix_root.to_path_buf(),
            wine_path: None,
            sandbox: SandboxProfile::minimal(),
        }
    }

    /// Adds a drive mapping.
    pub fn mount_drive(&mut self, drive: &str, target: &Path) {
        self.mounts.add(crate::paths::Mount {
            source: drive.to_owned(),
            target: target.to_path_buf(),
        });
    }

    /// Sets the sandbox profile applied to every plan.
    pub fn with_sandbox(&mut self, sandbox: SandboxProfile) {
        self.sandbox = sandbox;
    }

    /// Sets the Wine binary to use for backend launches.
    pub fn with_wine(&mut self, wine: PathBuf) {
        self.wine_path = Some(wine);
    }

    /// Analyses a PE image without planning a launch.
    pub fn analyze(&self, image: &PeImage, provider: &dyn SymbolProvider) -> PeAnalysis {
        let libraries = image
            .parse_imports()
            .unwrap_or_default()
            .into_iter()
            .map(|descriptor| descriptor.name)
            .collect::<Vec<_>>();
        let symbol_count = image
            .parse_imports()
            .unwrap_or_default()
            .iter()
            .map(|descriptor| descriptor.symbols.len())
            .sum();
        // Native is only an option when the machine is supported and
        // every imported library resolves in the built-in environment.
        let native_capable = machine_supported_natively(image.file_header.machine)
            && libraries
                .iter()
                .all(|library| provider.resolve(library, "any").is_some());
        PeAnalysis {
            machine: image.file_header.machine,
            subsystem: image.optional_header.subsystem,
            is_dll: image.file_header.is_dll(),
            is_pe32_plus: image.optional_header.is_pe32_plus,
            entry_point: image.optional_header.address_of_entry_point,
            imported_libraries: libraries,
            imported_symbols: symbol_count,
            checksum_ok: image.checksum_matches(),
            native_capable,
        }
    }

    /// Builds a full execution plan for an image given its NT path.
    ///
    /// The plan always includes the sandbox; the backend choice follows
    /// the staged strategy: native loader when capable, Wine otherwise,
    /// and an error when neither is available.
    pub fn plan(
        &self,
        image: &PeImage,
        nt_path: &str,
        arguments: Vec<String>,
        provider: &dyn SymbolProvider,
    ) -> Result<ExecutionPlan, NtError> {
        // Security audit first: a profile that would expose the system
        // never reaches the launch stage.
        self.sandbox
            .audit_for_nt_process(&self.prefix_root)
            .map_err(|error| NtError::Invalid(error.to_string()))?;
        let analysis = self.analyze(image, provider);
        let parsed = NtPath::parse(nt_path);
        let linux_path = self.mounts.translate(&parsed, &self.system_root)?;
        if analysis.is_dll {
            return Err(NtError::Status(NtStatus::INVALID_PARAMETER));
        }

        let backend = if analysis.native_capable && analysis.checksum_ok {
            Backend::NativeLoader
        } else {
            let Some(wine) = self.wine_path.as_ref() else {
                return Err(NtError::Status(NtStatus::DLL_NOT_FOUND));
            };
            let _ = wine; // consumed below through LaunchCommand
            Backend::Wine
        };

        let mut argv = Vec::new();
        let mut environment = Vec::new();
        match backend {
            Backend::NativeLoader => {
                // The native loader path runs the image through the
                // compatibility launcher; argv starts with the path.
                argv.push(linux_path.display().to_string());
            }
            Backend::Wine | Backend::Proton => {
                let wine = self
                    .wine_path
                    .as_ref()
                    .ok_or(NtError::Status(NtStatus::DLL_NOT_FOUND))?;
                let prefix = rustnt_compat::prefix::Prefix {
                    spec: rustnt_compat::prefix::PrefixSpec::new("default"),
                    path: self.prefix_root.clone(),
                };
                let launch = LaunchCommand::wine(wine, &prefix, &linux_path, &arguments);
                argv.push(launch.program.display().to_string());
                argv.extend(launch.args.iter().cloned());
                environment = launch.env.clone();
            }
        }

        // Wrap everything in the sandbox command line.
        let mut wrapped = vec!["bwrap".to_owned()];
        wrapped.extend(
            self.sandbox
                .to_bubblewrap_args()
                .map_err(|error| NtError::Invalid(error.to_string()))?,
        );
        wrapped.extend(argv);

        Ok(ExecutionPlan {
            backend,
            analysis,
            linux_path,
            nt_path: nt_path.to_owned(),
            arguments,
            sandbox: self.sandbox.clone(),
            environment,
            argv: wrapped,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loader::EmptyProvider;

    struct Fixed(u64);

    impl SymbolProvider for Fixed {
        fn resolve(&self, _library: &str, _symbol: &str) -> Option<u64> {
            Some(self.0)
        }
    }

    use crate::pe::{build_checksummed_image, build_test_image};
    use rustnt_testutil::TempDir;

    fn planner_with_wine(dir: &TempDir) -> ExecPlanner {
        let mut planner = ExecPlanner::new(dir.path(), &dir.path().join("system"));
        planner.with_wine(PathBuf::from("/usr/bin/wine"));
        planner
    }

    #[test]
    fn native_plan_for_a_self_contained_image() {
        let dir = TempDir::new("exec-native").expect("tempdir");
        let planner = planner_with_wine(&dir);
        let image = PeImage::parse(&build_checksummed_image()).expect("image");
        // The Fixed provider resolves everything, so the image is native
        // capable and the checksum matches: native loader wins.
        let plan = planner
            .plan(
                &image,
                r"\??\C:\app.exe",
                vec!["/verbose".to_owned()],
                &Fixed(0x1000),
            )
            .expect("plan");
        assert_eq!(plan.backend, Backend::NativeLoader);
        assert_eq!(plan.analysis.machine, Machine::Amd64);
        assert!(plan.analysis.checksum_ok);
        assert_eq!(plan.linux_path, dir.path().join("drive_c/app.exe"));
        assert_eq!(plan.argv[0], "bwrap", "sandbox wraps every launch");
    }

    #[test]
    fn wine_plan_when_imports_cannot_resolve() {
        let dir = TempDir::new("exec-wine").expect("tempdir");
        let planner = planner_with_wine(&dir);
        let image = PeImage::parse(&build_checksummed_image()).expect("image");
        let plan = planner
            .plan(&image, r"\??\C:\app.exe", vec![], &EmptyProvider)
            .expect("plan");
        assert_eq!(plan.backend, Backend::Wine);
        assert!(plan.argv.iter().any(|word| word.contains("wine")));
        assert!(plan.argv.first().map(|w| w == "bwrap").unwrap_or(false));
    }

    #[test]
    fn no_wine_means_dll_not_found_for_foreign_images() {
        let dir = TempDir::new("exec-nowine").expect("tempdir");
        let planner = ExecPlanner::new(dir.path(), &dir.path().join("system"));
        let image = PeImage::parse(&build_test_image()).expect("image");
        let error = planner
            .plan(&image, r"\??\C:\app.exe", vec![], &EmptyProvider)
            .expect_err("no backend");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::DLL_NOT_FOUND),
            _ => panic!("wrong error kind"),
        }
    }

    #[test]
    fn dll_images_are_rejected_for_launch() {
        let dir = TempDir::new("exec-dll").expect("tempdir");
        let mut data = build_test_image();
        data[0x96..0x98].copy_from_slice(&0x2022u16.to_le_bytes()); // DLL flag
        let planner = planner_with_wine(&dir);
        let image = PeImage::parse(&data).expect("image");
        let error = planner
            .plan(&image, r"\??\C:\lib.dll", vec![], &Fixed(0x1000))
            .expect_err("dll");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::INVALID_PARAMETER),
            _ => panic!("wrong error kind"),
        }
    }

    #[test]
    fn an_unaudited_sandbox_profile_blocks_planning() {
        let dir = TempDir::new("exec-audit").expect("tempdir");
        let mut planner = planner_with_wine(&dir);
        let mut sandbox = SandboxProfile::minimal();
        sandbox.rules.push(rustnt_security::sandbox::PathRule {
            path: PathBuf::from("/"),
            mode: rustnt_security::sandbox::AccessMode::ReadWrite,
        });
        planner.with_sandbox(sandbox);
        let image = PeImage::parse(&build_test_image()).expect("image");
        let error = planner
            .plan(&image, r"\??\C:\app.exe", vec![], &Fixed(0x1000))
            .expect_err("audited");
        match error {
            NtError::Invalid(_) => {}
            _ => panic!("expected an invalid-profile error"),
        }
    }

    #[test]
    fn sandbox_settings_flow_into_the_plan() {
        let dir = TempDir::new("exec-sandbox").expect("tempdir");
        let mut planner = planner_with_wine(&dir);
        let mut sandbox = SandboxProfile::minimal();
        sandbox.allow_network = true;
        planner.with_sandbox(sandbox);
        let image = PeImage::parse(&build_checksummed_image()).expect("image");
        let plan = planner
            .plan(&image, r"\??\C:\app.exe", vec![], &EmptyProvider)
            .expect("plan");
        assert!(plan.sandbox.allow_network);
        assert!(plan.argv.iter().any(|word| word == "--share-net"));
    }
}
