//! Dependency ordering of services.

use std::collections::{BTreeMap, BTreeSet};

use crate::definition::ServiceDefinition;
use crate::error::ServiceError;

/// Computes a start order in which every service comes after the services it
/// `requires` and after those in `after` that exist.
///
/// Services that can start together are listed alphabetically, so the result
/// is deterministic.
pub fn start_order(definitions: &[ServiceDefinition]) -> Result<Vec<String>, ServiceError> {
    let names: BTreeSet<&str> = definitions.iter().map(|d| d.name.as_str()).collect();
    if names.len() != definitions.len() {
        let mut seen = BTreeSet::new();
        for definition in definitions {
            if !seen.insert(definition.name.as_str()) {
                return Err(ServiceError::DuplicateService(definition.name.clone()));
            }
        }
    }

    let mut waiting_for: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for definition in definitions {
        let entry = waiting_for.entry(definition.name.as_str()).or_default();
        for dependency in &definition.requires {
            if !names.contains(dependency.as_str()) {
                return Err(ServiceError::MissingDependency {
                    service: definition.name.clone(),
                    dependency: dependency.clone(),
                });
            }
            entry.insert(dependency.as_str());
        }
        for dependency in &definition.after {
            if names.contains(dependency.as_str()) {
                entry.insert(dependency.as_str());
            }
        }
    }

    let mut order = Vec::with_capacity(definitions.len());
    loop {
        let ready: Vec<&str> = waiting_for
            .iter()
            .filter(|(_, dependencies)| dependencies.is_empty())
            .map(|(name, _)| *name)
            .collect();
        if ready.is_empty() {
            break;
        }
        for name in &ready {
            waiting_for.remove(name);
            order.push((*name).to_string());
        }
        for dependencies in waiting_for.values_mut() {
            for name in &ready {
                dependencies.remove(name);
            }
        }
    }

    if waiting_for.is_empty() {
        Ok(order)
    } else {
        Err(ServiceError::DependencyCycle(
            waiting_for.keys().map(|name| (*name).to_string()).collect(),
        ))
    }
}

/// The reverse of [`start_order`]: dependents are stopped before dependencies.
pub fn stop_order(definitions: &[ServiceDefinition]) -> Result<Vec<String>, ServiceError> {
    let mut order = start_order(definitions)?;
    order.reverse();
    Ok(order)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::definition::RestartPolicy;

    fn service(name: &str, requires: &[&str], after: &[&str]) -> ServiceDefinition {
        ServiceDefinition {
            name: name.to_string(),
            description: String::new(),
            exec: "/bin/true".to_string(),
            args: Vec::new(),
            restart: RestartPolicy::Never,
            restart_delay_ms: 0,
            max_restarts: 0,
            requires: requires.iter().map(|s| s.to_string()).collect(),
            after: after.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn orders_by_dependencies() {
        let definitions = vec![
            service("desktop", &["display", "network"], &[]),
            service("display", &["logd"], &[]),
            service("network", &[], &["logd"]),
            service("logd", &[], &[]),
        ];
        let order = start_order(&definitions).expect("orders");
        assert_eq!(order, vec!["logd", "display", "network", "desktop"]);
        let stop = stop_order(&definitions).expect("orders");
        assert_eq!(stop, vec!["desktop", "network", "display", "logd"]);
    }

    #[test]
    fn independent_services_are_alphabetical() {
        let definitions = vec![
            service("c", &[], &[]),
            service("a", &[], &[]),
            service("b", &[], &[]),
        ];
        assert_eq!(
            start_order(&definitions).expect("orders"),
            vec!["a", "b", "c"]
        );
    }

    #[test]
    fn after_is_ignored_when_service_is_missing() {
        let definitions = vec![service("a", &[], &["ghost"])];
        assert_eq!(start_order(&definitions).expect("orders"), vec!["a"]);
    }

    #[test]
    fn missing_required_service_is_an_error() {
        let definitions = vec![service("a", &["ghost"], &[])];
        assert!(matches!(
            start_order(&definitions),
            Err(ServiceError::MissingDependency { .. })
        ));
    }

    #[test]
    fn detects_cycles_and_duplicates() {
        let cycle = vec![
            service("a", &["b"], &[]),
            service("b", &["c"], &[]),
            service("c", &["a"], &[]),
            service("free", &[], &[]),
        ];
        match start_order(&cycle) {
            Err(ServiceError::DependencyCycle(names)) => assert_eq!(names, vec!["a", "b", "c"]),
            other => panic!("expected a cycle error, got {other:?}"),
        }

        let self_cycle = vec![service("a", &["a"], &[])];
        assert!(matches!(
            start_order(&self_cycle),
            Err(ServiceError::DependencyCycle(_))
        ));

        let duplicates = vec![service("a", &[], &[]), service("a", &[], &[])];
        assert!(matches!(
            start_order(&duplicates),
            Err(ServiceError::DuplicateService(_))
        ));
    }
}
