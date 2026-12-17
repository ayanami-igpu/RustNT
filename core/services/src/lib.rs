//! Service definitions, dependency ordering and process supervision.
//!
//! This crate is a supervisor library. Running it as PID 1 (zombie reaping,
//! signal handling, early-boot mounts) is planned for a later phase.

pub mod definition;
pub mod error;
pub mod manager;
pub mod order;

pub use definition::{RestartPolicy, ServiceDefinition};
pub use error::ServiceError;
pub use manager::{ServiceEvent, ServiceManager, ServiceState};
pub use order::{start_order, stop_order};
