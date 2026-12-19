//! Decides how to run a Windows program: Wine, Proton or a virtual machine.
//!
//! The advisor is deliberately honest. A program that is not in the
//! compatibility database gets a "may not work" warning, a program known not
//! to work goes to a VM, and when nothing suitable is installed the answer is
//! "unsupported" rather than a guess.

use crate::compatdb::{AppRecord, CompatDb, Rating};
use crate::pe::{Machine, PeInfo};
use crate::prefix::{Arch, PrefixSpec, RunnerKind};

/// What the host system offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostCaps {
    /// Wine is installed.
    pub wine: bool,
    /// Proton is installed.
    pub proton: bool,
    /// A Vulkan driver is available (needed for DXVK and VKD3D-Proton).
    pub vulkan: bool,
    /// A virtual machine manager is available.
    pub vm: bool,
}

/// The recommended way to run the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Run with a compatibility layer in a prefix with these settings.
    Run {
        /// Prefix settings (the name is chosen by the caller).
        spec: PrefixSpec,
        /// Winetricks verbs to install first.
        verbs: Vec<String>,
    },
    /// Run inside a virtual machine.
    Vm {
        /// Why.
        reason: String,
    },
    /// Cannot be run on this system.
    Unsupported {
        /// Why.
        reason: String,
    },
}

/// The advisor's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advice {
    /// What to do.
    pub plan: Plan,
    /// Known rating, if the program is in the database.
    pub rating: Option<Rating>,
    /// Things the user should know.
    pub warnings: Vec<String>,
}

/// Advises how to run the executable `exe` (file name or path).
pub fn advise(exe: &str, pe: Option<&PeInfo>, db: &CompatDb, host: HostCaps) -> Advice {
    let mut warnings = Vec::new();
    if let Some(info) = pe {
        if info.is_dll {
            return Advice {
                plan: Plan::Unsupported {
                    reason: "this file is a library (DLL), not a program".to_string(),
                },
                rating: None,
                warnings,
            };
        }
        if let Machine::Arm64 | Machine::Other(_) = info.machine {
            warnings.push(
                "This program is not built for x86 or x64; it only runs on a matching CPU or in a VM."
                    .to_string(),
            );
        }
    }

    let Some(record) = db.find_by_exe(exe) else {
        return advise_unknown(host, warnings);
    };
    advise_known(record, host, warnings)
}

fn advise_unknown(host: HostCaps, mut warnings: Vec<String>) -> Advice {
    if host.wine || host.proton {
        warnings.push(
            "No compatibility data for this program; it may not work. Try it, and report the result."
                .to_string(),
        );
        let mut spec = PrefixSpec::new("default");
        spec.runner = if host.wine {
            RunnerKind::Wine
        } else {
            RunnerKind::Proton
        };
        spec.dxvk = host.vulkan;
        return Advice {
            plan: Plan::Run {
                spec,
                verbs: Vec::new(),
            },
            rating: None,
            warnings,
        };
    }
    let plan = if host.vm {
        Plan::Vm {
            reason: "Wine and Proton are not installed".to_string(),
        }
    } else {
        Plan::Unsupported {
            reason: "Wine, Proton and a virtual machine manager are all missing".to_string(),
        }
    };
    Advice {
        plan,
        rating: None,
        warnings,
    }
}

fn advise_known(record: &AppRecord, host: HostCaps, mut warnings: Vec<String>) -> Advice {
    let rating = Some(record.rating);
    if !record.notes.is_empty() {
        warnings.push(record.notes.clone());
    }
    if record.vm_required || record.rating == Rating::Borked {
        let reason = if record.vm_required {
            format!("{} must run in a virtual machine", record.name)
        } else {
            format!("{} is rated borked on Wine and Proton", record.name)
        };
        let plan = if host.vm {
            Plan::Vm { reason }
        } else {
            Plan::Unsupported {
                reason: format!("{reason}, but no virtual machine manager is installed"),
            }
        };
        return Advice {
            plan,
            rating,
            warnings,
        };
    }

    let runner = match (record.runner, host.wine, host.proton) {
        (RunnerKind::Wine, true, _) | (RunnerKind::Proton, _, true) => Some(record.runner),
        (RunnerKind::Wine, false, true) => {
            warnings.push("Wine is not installed; using Proton instead.".to_string());
            Some(RunnerKind::Proton)
        }
        (RunnerKind::Proton, true, false) => {
            warnings.push("Proton is not installed; using Wine instead.".to_string());
            Some(RunnerKind::Wine)
        }
        _ => None,
    };
    let Some(runner) = runner else {
        let plan = if host.vm {
            Plan::Vm {
                reason: "Wine and Proton are not installed".to_string(),
            }
        } else {
            Plan::Unsupported {
                reason: "Wine, Proton and a virtual machine manager are all missing".to_string(),
            }
        };
        return Advice {
            plan,
            rating,
            warnings,
        };
    };

    let wants_vulkan = record.dxvk || record.vkd3d;
    if wants_vulkan && !host.vulkan {
        warnings.push("No Vulkan driver found; DXVK and VKD3D-Proton are disabled, graphics may be slow or broken.".to_string());
    }
    let mut spec = PrefixSpec::new(&record.id);
    spec.arch = Arch::Win64;
    spec.windows_version = record.windows_version;
    spec.runner = runner;
    spec.dxvk = record.dxvk && host.vulkan;
    spec.vkd3d = record.vkd3d && host.vulkan;
    Advice {
        plan: Plan::Run {
            spec,
            verbs: record.verbs.clone(),
        },
        rating,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compatdb::SAMPLE;
    use crate::pe::{self, Subsystem};
    use crate::prefix::WindowsVersion;

    const FULL: HostCaps = HostCaps {
        wine: true,
        proton: true,
        vulkan: true,
        vm: true,
    };

    fn db() -> CompatDb {
        CompatDb::parse(SAMPLE).expect("db")
    }

    #[test]
    fn known_programs_use_their_recorded_settings() {
        let advice = advise("C:\\Apps\\Editor.exe", None, &db(), FULL);
        assert_eq!(advice.rating, Some(Rating::Gold));
        let Plan::Run { spec, verbs } = advice.plan else {
            panic!("expected a run plan")
        };
        assert_eq!(spec.windows_version, WindowsVersion::Win7);
        assert_eq!(spec.runner, RunnerKind::Wine);
        assert_eq!(verbs, vec!["corefonts", "vcrun2019"]);
        assert!(advice.warnings.iter().any(|w| w.contains("corefonts")));
    }

    #[test]
    fn graphics_layers_need_vulkan() {
        let with = advise("game.exe", None, &db(), FULL);
        let Plan::Run { spec, .. } = with.plan else {
            panic!("expected a run plan")
        };
        assert!(spec.dxvk && spec.vkd3d);

        let host = HostCaps {
            vulkan: false,
            ..FULL
        };
        let without = advise("game.exe", None, &db(), host);
        let Plan::Run { spec, .. } = without.plan else {
            panic!("expected a run plan")
        };
        assert!(!spec.dxvk && !spec.vkd3d);
        assert!(without.warnings.iter().any(|w| w.contains("Vulkan")));
    }

    #[test]
    fn runner_falls_back_with_a_warning() {
        let host = HostCaps {
            proton: false,
            ..FULL
        };
        let advice = advise("game.exe", None, &db(), host);
        let Plan::Run { spec, .. } = advice.plan else {
            panic!("expected a run plan")
        };
        assert_eq!(spec.runner, RunnerKind::Wine);
        assert!(advice
            .warnings
            .iter()
            .any(|w| w.contains("Proton is not installed")));
    }

    #[test]
    fn programs_that_cannot_work_go_to_a_vm_or_are_unsupported() {
        let advice = advise("drivertool.exe", None, &db(), FULL);
        assert!(matches!(advice.plan, Plan::Vm { .. }));
        assert_eq!(advice.rating, Some(Rating::Borked));

        let no_vm = HostCaps { vm: false, ..FULL };
        let advice = advise("drivertool.exe", None, &db(), no_vm);
        assert!(matches!(advice.plan, Plan::Unsupported { .. }));
    }

    #[test]
    fn unknown_programs_get_an_honest_warning() {
        let advice = advise("mystery.exe", None, &db(), FULL);
        assert_eq!(advice.rating, None);
        assert!(matches!(advice.plan, Plan::Run { .. }));
        assert!(advice.warnings.iter().any(|w| w.contains("may not work")));

        let nothing = HostCaps {
            wine: false,
            proton: false,
            vulkan: false,
            vm: false,
        };
        assert!(matches!(
            advise("mystery.exe", None, &db(), nothing).plan,
            Plan::Unsupported { .. }
        ));
        let only_vm = HostCaps {
            vm: true,
            ..nothing
        };
        assert!(matches!(
            advise("mystery.exe", None, &db(), only_vm).plan,
            Plan::Vm { .. }
        ));
        assert!(matches!(
            advise("editor.exe", None, &db(), only_vm).plan,
            Plan::Vm { .. }
        ));
    }

    #[test]
    fn dlls_and_foreign_architectures_are_flagged() {
        let dll = PeInfo {
            machine: Machine::Amd64,
            subsystem: Subsystem::Gui,
            is_dll: true,
        };
        assert!(matches!(
            advise("x.dll", Some(&dll), &db(), FULL).plan,
            Plan::Unsupported { .. }
        ));

        let arm = pe::parse(&pe::sample(0xaa64, 2, 0x22, 0x20b)).expect("arm");
        let advice = advise("mystery.exe", Some(&arm), &db(), FULL);
        assert!(advice
            .warnings
            .iter()
            .any(|w| w.contains("not built for x86")));
    }
}
