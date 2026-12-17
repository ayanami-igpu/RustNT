//! Process supervision for services.
//!
//! [`ServiceManager`] is driven by calling [`ServiceManager::poll`]
//! periodically. It never blocks and starts no threads.
//!
//! Limitation: stopping uses `Child::kill` (SIGKILL). Graceful SIGTERM needs a
//! syscall wrapper and is planned with the PID 1 work.

use std::collections::BTreeMap;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::definition::{RestartPolicy, ServiceDefinition};
use crate::error::ServiceError;
use crate::order::start_order;

/// Lifecycle state of a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceState {
    /// Not running and not scheduled to run.
    Stopped,
    /// Running with this process id.
    Running {
        /// Operating system process id.
        pid: u32,
    },
    /// Waiting to be restarted.
    Restarting {
        /// Restart attempt number, starting at 1.
        attempt: u32,
    },
    /// Gave up; will not be restarted automatically.
    Failed {
        /// Why the service failed.
        reason: String,
    },
}

/// Something that happened while starting or polling services.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceEvent {
    /// A process was started.
    Started {
        /// Service name.
        name: String,
        /// Process id.
        pid: u32,
    },
    /// A process exited.
    Exited {
        /// Service name.
        name: String,
        /// True for exit status 0.
        success: bool,
        /// Exit code, when the process was not killed by a signal.
        code: Option<i32>,
    },
    /// A restart was scheduled.
    RestartScheduled {
        /// Service name.
        name: String,
        /// Restart attempt number, starting at 1.
        attempt: u32,
    },
    /// The service entered the failed state.
    Failed {
        /// Service name.
        name: String,
        /// Why it failed.
        reason: String,
    },
}

#[derive(Debug)]
struct Entry {
    definition: ServiceDefinition,
    child: Option<Child>,
    state: ServiceState,
    restarts: u32,
    restart_at: Option<Instant>,
}

impl Entry {
    fn reap(&mut self, events: &mut Vec<ServiceEvent>) {
        let name = self.definition.name.clone();
        let Some(child) = self.child.as_mut() else {
            self.state = ServiceState::Stopped;
            return;
        };
        let status = match child.try_wait() {
            Ok(None) => return,
            Ok(Some(status)) => status,
            Err(error) => {
                self.child = None;
                let reason = format!("failed to poll process: {error}");
                self.state = ServiceState::Failed {
                    reason: reason.clone(),
                };
                events.push(ServiceEvent::Failed { name, reason });
                return;
            }
        };

        self.child = None;
        events.push(ServiceEvent::Exited {
            name: name.clone(),
            success: status.success(),
            code: status.code(),
        });

        let wants_restart = match self.definition.restart {
            RestartPolicy::Never => false,
            RestartPolicy::OnFailure => !status.success(),
            RestartPolicy::Always => true,
        };
        if wants_restart && self.restarts < self.definition.max_restarts {
            self.restarts += 1;
            self.state = ServiceState::Restarting {
                attempt: self.restarts,
            };
            self.restart_at =
                Some(Instant::now() + Duration::from_millis(self.definition.restart_delay_ms));
            events.push(ServiceEvent::RestartScheduled {
                name,
                attempt: self.restarts,
            });
        } else if wants_restart {
            let reason = format!(
                "restart limit of {} reached (last exit: {status})",
                self.definition.max_restarts
            );
            self.state = ServiceState::Failed {
                reason: reason.clone(),
            };
            events.push(ServiceEvent::Failed { name, reason });
        } else if status.success() {
            self.state = ServiceState::Stopped;
        } else {
            let reason = format!("exited with {status}");
            self.state = ServiceState::Failed {
                reason: reason.clone(),
            };
            events.push(ServiceEvent::Failed { name, reason });
        }
    }
}

/// Starts, stops and supervises a set of services.
#[derive(Debug)]
pub struct ServiceManager {
    entries: BTreeMap<String, Entry>,
    order: Vec<String>,
}

impl ServiceManager {
    /// Validates dependencies and prepares all services in the stopped state.
    pub fn new(definitions: Vec<ServiceDefinition>) -> Result<Self, ServiceError> {
        let order = start_order(&definitions)?;
        let entries = definitions
            .into_iter()
            .map(|definition| {
                (
                    definition.name.clone(),
                    Entry {
                        definition,
                        child: None,
                        state: ServiceState::Stopped,
                        restarts: 0,
                        restart_at: None,
                    },
                )
            })
            .collect();
        Ok(Self { entries, order })
    }

    /// Current state of a service.
    pub fn state(&self, name: &str) -> Option<&ServiceState> {
        self.entries.get(name).map(|entry| &entry.state)
    }

    /// Number of automatic restarts performed for a service.
    pub fn restart_count(&self, name: &str) -> Option<u32> {
        self.entries.get(name).map(|entry| entry.restarts)
    }

    /// Service names in start order.
    pub fn start_order(&self) -> &[String] {
        &self.order
    }

    /// Starts every service in dependency order. A service whose required
    /// services are not running is marked failed and not started.
    pub fn start_all(&mut self) -> Vec<ServiceEvent> {
        let order = self.order.clone();
        order.iter().map(|name| self.launch(name)).collect()
    }

    /// Starts one service. Required services must already be running.
    pub fn start(&mut self, name: &str) -> Result<ServiceEvent, ServiceError> {
        let entry = self
            .entries
            .get_mut(name)
            .ok_or_else(|| ServiceError::UnknownService(name.to_string()))?;
        if matches!(entry.state, ServiceState::Running { .. }) {
            return Ok(ServiceEvent::Failed {
                name: name.to_string(),
                reason: "already running".to_string(),
            });
        }
        entry.restarts = 0;
        Ok(self.launch(name))
    }

    /// Stops one service and cancels any pending restart.
    pub fn stop(&mut self, name: &str) -> Result<(), ServiceError> {
        let entry = self
            .entries
            .get_mut(name)
            .ok_or_else(|| ServiceError::UnknownService(name.to_string()))?;
        if let Some(mut child) = entry.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        entry.state = ServiceState::Stopped;
        entry.restart_at = None;
        Ok(())
    }

    /// Stops every service, dependents first.
    pub fn stop_all(&mut self) {
        let order: Vec<String> = self.order.iter().rev().cloned().collect();
        for name in order {
            // Names come from our own order list, so they always exist.
            let _ = self.stop(&name);
        }
    }

    /// Reaps exited processes and performs due restarts. Never blocks.
    pub fn poll(&mut self) -> Vec<ServiceEvent> {
        let mut events = Vec::new();
        let names = self.order.clone();
        for name in &names {
            let restart_due = {
                let Some(entry) = self.entries.get_mut(name) else {
                    continue;
                };
                match entry.state {
                    ServiceState::Running { .. } => {
                        entry.reap(&mut events);
                        false
                    }
                    ServiceState::Restarting { .. } => {
                        entry.restart_at.is_some_and(|due| Instant::now() >= due)
                    }
                    _ => false,
                }
            };
            if restart_due {
                events.push(self.launch(name));
            }
        }
        events
    }

    fn unmet_requirement(&self, name: &str) -> Option<String> {
        let entry = self.entries.get(name)?;
        entry
            .definition
            .requires
            .iter()
            .find(|required| {
                !matches!(
                    self.entries.get(required.as_str()).map(|e| &e.state),
                    Some(ServiceState::Running { .. })
                )
            })
            .cloned()
    }

    fn launch(&mut self, name: &str) -> ServiceEvent {
        let unmet = self.unmet_requirement(name);
        let Some(entry) = self.entries.get_mut(name) else {
            return ServiceEvent::Failed {
                name: name.to_string(),
                reason: "unknown service".to_string(),
            };
        };

        if let Some(required) = unmet {
            let reason = format!("required service '{required}' is not running");
            entry.state = ServiceState::Failed {
                reason: reason.clone(),
            };
            return ServiceEvent::Failed {
                name: name.to_string(),
                reason,
            };
        }

        let definition = &entry.definition;
        match Command::new(&definition.exec)
            .args(&definition.args)
            .stdin(Stdio::null())
            .spawn()
        {
            Ok(child) => {
                let pid = child.id();
                entry.child = Some(child);
                entry.state = ServiceState::Running { pid };
                entry.restart_at = None;
                ServiceEvent::Started {
                    name: name.to_string(),
                    pid,
                }
            }
            Err(error) => {
                let reason = format!("failed to spawn '{}': {error}", definition.exec);
                entry.state = ServiceState::Failed {
                    reason: reason.clone(),
                };
                ServiceEvent::Failed {
                    name: name.to_string(),
                    reason,
                }
            }
        }
    }
}

impl Drop for ServiceManager {
    fn drop(&mut self) {
        self.stop_all();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::thread::sleep;

    fn shell_service(
        name: &str,
        script: &str,
        restart: RestartPolicy,
        max_restarts: u32,
    ) -> ServiceDefinition {
        ServiceDefinition {
            name: name.to_string(),
            description: String::new(),
            exec: "sh".to_string(),
            args: vec!["-c".to_string(), script.to_string()],
            restart,
            restart_delay_ms: 0,
            max_restarts,
            requires: Vec::new(),
            after: Vec::new(),
        }
    }

    fn poll_until(
        manager: &mut ServiceManager,
        events: &mut Vec<ServiceEvent>,
        done: impl Fn(&ServiceManager) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(manager) {
            assert!(
                Instant::now() < deadline,
                "timed out; events so far: {events:?}"
            );
            events.extend(manager.poll());
            sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn restarts_on_failure_until_the_limit() {
        let definition = shell_service("flaky", "exit 1", RestartPolicy::OnFailure, 2);
        let mut manager = ServiceManager::new(vec![definition]).expect("manager");
        let mut events = manager.start_all();

        poll_until(&mut manager, &mut events, |m| {
            matches!(m.state("flaky"), Some(ServiceState::Failed { .. }))
        });

        let started = events
            .iter()
            .filter(|event| matches!(event, ServiceEvent::Started { .. }))
            .count();
        assert_eq!(started, 3, "initial start plus two restarts: {events:?}");
        assert_eq!(manager.restart_count("flaky"), Some(2));
    }

    #[test]
    fn successful_exit_without_restart_policy_stops_the_service() {
        let definition = shell_service("oneshot", "exit 0", RestartPolicy::Never, 0);
        let mut manager = ServiceManager::new(vec![definition]).expect("manager");
        let mut events = manager.start_all();

        poll_until(&mut manager, &mut events, |m| {
            m.state("oneshot") == Some(&ServiceState::Stopped)
        });
        assert!(events
            .iter()
            .any(|event| matches!(event, ServiceEvent::Exited { success: true, .. })));
    }

    #[test]
    fn stop_kills_a_running_service() {
        let definition = shell_service("sleeper", "sleep 30", RestartPolicy::Always, 5);
        let mut manager = ServiceManager::new(vec![definition]).expect("manager");
        let events = manager.start_all();
        assert!(matches!(events[0], ServiceEvent::Started { .. }));
        assert!(matches!(
            manager.state("sleeper"),
            Some(ServiceState::Running { .. })
        ));

        manager.stop("sleeper").expect("stop");
        assert_eq!(manager.state("sleeper"), Some(&ServiceState::Stopped));
        assert!(manager.poll().is_empty());
        assert!(matches!(
            manager.stop("ghost"),
            Err(ServiceError::UnknownService(_))
        ));
    }

    #[test]
    fn dependents_do_not_start_when_a_requirement_failed() {
        let mut base = shell_service("base", "exit 0", RestartPolicy::Never, 0);
        base.exec = "/nonexistent/rustnt-test-binary".to_string();
        let mut child = shell_service("child", "exit 0", RestartPolicy::Never, 0);
        child.requires = vec!["base".to_string()];

        let mut manager = ServiceManager::new(vec![child, base]).expect("manager");
        let events = manager.start_all();

        assert_eq!(manager.start_order(), ["base", "child"]);
        assert!(matches!(events[0], ServiceEvent::Failed { .. }));
        match manager.state("child") {
            Some(ServiceState::Failed { reason }) => {
                assert!(
                    reason.contains("required service 'base'"),
                    "reason: {reason}"
                );
            }
            other => panic!("unexpected child state: {other:?}"),
        }
    }

    #[test]
    fn unknown_dependencies_are_rejected_at_construction() {
        let mut orphan = shell_service("orphan", "exit 0", RestartPolicy::Never, 0);
        orphan.requires = vec!["ghost".to_string()];
        assert!(matches!(
            ServiceManager::new(vec![orphan]),
            Err(ServiceError::MissingDependency { .. })
        ));
    }
}
