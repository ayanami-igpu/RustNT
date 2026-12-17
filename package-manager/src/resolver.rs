//! Dependency resolution.
//!
//! Backtracking search: requirements are handled in declaration order and
//! versions are tried newest first. An installed version is tried first when
//! it satisfies the requirement, so installs do not upgrade packages
//! needlessly; pass an empty `installed` map to always prefer the newest.
//!
//! Worst-case running time is exponential in the number of packages with
//! several candidate versions. Resolution aborts with
//! [`PkgError::ResolutionTooComplex`] after [`MAX_STEPS`] attempts.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::dependency::Dependency;
use crate::error::PkgError;
use crate::index::{Index, IndexEntry};
use crate::version::Version;

/// Maximum number of selection steps before giving up.
pub const MAX_STEPS: usize = 100_000;

type Chosen<'a> = BTreeMap<String, &'a IndexEntry>;

struct Context<'a, 'c> {
    index: &'a Index,
    architecture: &'c str,
    installed: &'c BTreeMap<String, Version>,
    steps: Cell<usize>,
}

/// Resolves requests into a list of package versions to use, ordered so that
/// every package comes after its dependencies. Packages that are already
/// installed at the selected version are included; callers skip them.
pub fn resolve<'a>(
    index: &'a Index,
    requests: &[Dependency],
    architecture: &str,
    installed: &BTreeMap<String, Version>,
) -> Result<Vec<&'a IndexEntry>, PkgError> {
    let context = Context {
        index,
        architecture,
        installed,
        steps: Cell::new(0),
    };
    let pending: VecDeque<Dependency> = requests.iter().cloned().collect();
    let chosen = solve(&context, pending, BTreeMap::new())?;
    Ok(install_order(requests, &chosen))
}

fn solve<'a>(
    context: &Context<'a, '_>,
    mut pending: VecDeque<Dependency>,
    chosen: Chosen<'a>,
) -> Result<Chosen<'a>, PkgError> {
    let steps = context.steps.get() + 1;
    if steps > MAX_STEPS {
        return Err(PkgError::ResolutionTooComplex);
    }
    context.steps.set(steps);

    let Some(request) = pending.pop_front() else {
        return Ok(chosen);
    };

    if let Some(existing) = chosen.get(&request.name) {
        if request.requirement.matches(&existing.version) {
            return solve(context, pending, chosen);
        }
        return Err(PkgError::Conflict {
            name: request.name,
            selected: existing.version,
            requirement: request.requirement.to_string(),
        });
    }

    let mut candidates: Vec<&'a IndexEntry> = context
        .index
        .versions(&request.name)
        .into_iter()
        .filter(|entry| {
            request.requirement.matches(&entry.version)
                && (entry.architecture == "any" || entry.architecture == context.architecture)
        })
        .collect();

    if candidates.is_empty() {
        return Err(if context.index.has_package(&request.name) {
            PkgError::NoMatchingVersion {
                name: request.name,
                requirement: request.requirement.to_string(),
            }
        } else {
            PkgError::UnknownPackage(request.name)
        });
    }

    if let Some(installed_version) = context.installed.get(&request.name) {
        if let Some(position) = candidates
            .iter()
            .position(|entry| entry.version == *installed_version)
        {
            let preferred = candidates.remove(position);
            candidates.insert(0, preferred);
        }
    }

    let mut last_error = None;
    for candidate in candidates {
        let mut next_chosen = chosen.clone();
        next_chosen.insert(request.name.clone(), candidate);
        let mut next_pending = pending.clone();
        next_pending.extend(candidate.depends.iter().cloned());
        match solve(context, next_pending, next_chosen) {
            Ok(result) => return Ok(result),
            Err(PkgError::ResolutionTooComplex) => return Err(PkgError::ResolutionTooComplex),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or(PkgError::UnknownPackage(request.name)))
}

fn install_order<'a>(requests: &[Dependency], chosen: &Chosen<'a>) -> Vec<&'a IndexEntry> {
    fn visit<'a>(
        name: &str,
        chosen: &Chosen<'a>,
        visited: &mut BTreeSet<String>,
        order: &mut Vec<&'a IndexEntry>,
    ) {
        if !visited.insert(name.to_string()) {
            return;
        }
        let Some(entry) = chosen.get(name) else {
            return;
        };
        for dependency in &entry.depends {
            visit(&dependency.name, chosen, visited, order);
        }
        order.push(entry);
    }

    let mut visited = BTreeSet::new();
    let mut order = Vec::with_capacity(chosen.len());
    for request in requests {
        visit(&request.name, chosen, &mut visited, &mut order);
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::tests::entry;

    fn request(text: &str) -> Dependency {
        text.parse().expect("valid dependency")
    }

    fn ids(plan: &[&IndexEntry]) -> Vec<String> {
        plan.iter().map(|entry| entry.id()).collect()
    }

    fn no_installed() -> BTreeMap<String, Version> {
        BTreeMap::new()
    }

    #[test]
    fn dependencies_come_first() {
        let index = Index::from_entries(vec![
            entry("app", "1.0.0", &["lib-a", "lib-b"]),
            entry("lib-a", "1.0.0", &["lib-c"]),
            entry("lib-b", "1.0.0", &["lib-c"]),
            entry("lib-c", "1.0.0", &[]),
        ])
        .expect("index");
        let plan = resolve(&index, &[request("app")], "x86_64", &no_installed()).expect("resolves");
        assert_eq!(
            ids(&plan),
            vec!["lib-c@1.0.0", "lib-a@1.0.0", "lib-b@1.0.0", "app@1.0.0"]
        );
    }

    #[test]
    fn prefers_the_newest_matching_version() {
        let index = Index::from_entries(vec![
            entry("lib", "1.0.0", &[]),
            entry("lib", "1.5.0", &[]),
            entry("lib", "2.0.0", &[]),
        ])
        .expect("index");
        let plan =
            resolve(&index, &[request("lib <2.0.0")], "x86_64", &no_installed()).expect("resolves");
        assert_eq!(ids(&plan), vec!["lib@1.5.0"]);
        let plan = resolve(&index, &[request("lib")], "x86_64", &no_installed()).expect("resolves");
        assert_eq!(ids(&plan), vec!["lib@2.0.0"]);
    }

    #[test]
    fn keeps_a_satisfying_installed_version() {
        let index =
            Index::from_entries(vec![entry("lib", "1.0.0", &[]), entry("lib", "1.5.0", &[])])
                .expect("index");
        let installed = BTreeMap::from([("lib".to_string(), Version::new(1, 0, 0))]);
        let plan = resolve(&index, &[request("lib")], "x86_64", &installed).expect("resolves");
        assert_eq!(ids(&plan), vec!["lib@1.0.0"]);
        let plan =
            resolve(&index, &[request("lib >=1.2.0")], "x86_64", &installed).expect("resolves");
        assert_eq!(ids(&plan), vec!["lib@1.5.0"]);
    }

    #[test]
    fn backtracks_to_satisfy_shared_dependencies() {
        // app needs lib-a and lib-b. The newest lib-a (2.0.0) wants lib-c 2.x,
        // but lib-b only works with lib-c 1.x, so lib-a 1.0.0 must be chosen.
        let index = Index::from_entries(vec![
            entry("app", "1.0.0", &["lib-a", "lib-b"]),
            entry("lib-a", "1.0.0", &["lib-c ^1.0.0"]),
            entry("lib-a", "2.0.0", &["lib-c ^2.0.0"]),
            entry("lib-b", "1.0.0", &["lib-c ^1.0.0"]),
            entry("lib-c", "1.0.0", &[]),
            entry("lib-c", "2.0.0", &[]),
        ])
        .expect("index");
        let plan = resolve(&index, &[request("app")], "x86_64", &no_installed()).expect("resolves");
        let selected = ids(&plan);
        assert!(
            selected.contains(&"lib-a@1.0.0".to_string()),
            "{selected:?}"
        );
        assert!(
            selected.contains(&"lib-c@1.0.0".to_string()),
            "{selected:?}"
        );
        assert_eq!(selected.last().map(String::as_str), Some("app@1.0.0"));
    }

    #[test]
    fn reports_unknown_and_unsatisfiable_requests() {
        let index = Index::from_entries(vec![entry("lib", "1.0.0", &[])]).expect("index");
        assert!(matches!(
            resolve(&index, &[request("ghost")], "x86_64", &no_installed()),
            Err(PkgError::UnknownPackage(name)) if name == "ghost"
        ));
        assert!(matches!(
            resolve(&index, &[request("lib >=2.0.0")], "x86_64", &no_installed()),
            Err(PkgError::NoMatchingVersion { .. })
        ));
    }

    #[test]
    fn reports_conflicts() {
        let index = Index::from_entries(vec![
            entry("app", "1.0.0", &["lib =1.0.0"]),
            entry("lib", "1.0.0", &[]),
            entry("lib", "2.0.0", &[]),
        ])
        .expect("index");
        let result = resolve(
            &index,
            &[request("app"), request("lib >=2.0.0")],
            "x86_64",
            &no_installed(),
        );
        assert!(result.is_err(), "expected a failure, got {result:?}");
    }

    #[test]
    fn filters_by_architecture() {
        let mut arm_only = entry("lib", "2.0.0", &[]);
        arm_only.architecture = "aarch64".to_string();
        let index = Index::from_entries(vec![entry("lib", "1.0.0", &[]), arm_only]).expect("index");

        let plan = resolve(&index, &[request("lib")], "x86_64", &no_installed()).expect("resolves");
        assert_eq!(ids(&plan), vec!["lib@1.0.0"]);
        let plan =
            resolve(&index, &[request("lib")], "aarch64", &no_installed()).expect("resolves");
        assert_eq!(ids(&plan), vec!["lib@2.0.0"]);
    }

    #[test]
    fn tolerates_dependency_cycles() {
        let index = Index::from_entries(vec![
            entry("a", "1.0.0", &["b"]),
            entry("b", "1.0.0", &["a"]),
        ])
        .expect("index");
        let plan = resolve(&index, &[request("a")], "x86_64", &no_installed()).expect("resolves");
        assert_eq!(plan.len(), 2);
    }

    #[test]
    fn deduplicates_repeated_requests() {
        let index = Index::from_entries(vec![entry("lib", "1.0.0", &[])]).expect("index");
        let plan = resolve(
            &index,
            &[request("lib"), request("lib")],
            "x86_64",
            &no_installed(),
        )
        .expect("resolves");
        assert_eq!(plan.len(), 1);
    }
}
