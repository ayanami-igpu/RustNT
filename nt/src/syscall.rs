//! Typed service dispatch with argument probing.
//!
//! **Original method.** NT 4.0 dispatches system services through a naked
//! service table indexed by syscall number, where the caller is trusted
//! to pass the right argument shapes. AyanamiOS keeps the *ordering* of
//! the well-known services but dispatches through an enum: every service
//! declares its argument signature, every pointer-like argument is
//! "probed" (length validated) before the handler runs, and results are
//! returned as values instead of writing through raw pointers. This is
//! the layer where a future native execution path will plug in.

use crate::status::NtStatus;
use crate::NtError;

/// Well-known system services, in the canonical NT ordering used by the
/// compatibility core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServiceId {
    /// `NtCreateFile`
    CreateFile,
    /// `NtReadFile`
    ReadFile,
    /// `NtWriteFile`
    WriteFile,
    /// `NtQueryInformationProcess`
    QueryInformationProcess,
    /// `NtCreateProcess`
    CreateProcess,
    /// `NtCreateThread`
    CreateThread,
    /// `NtTerminateProcess`
    TerminateProcess,
    /// `NtCreateSection`
    CreateSection,
    /// `NtMapViewOfSection`
    MapViewOfSection,
    /// `NtWaitForSingleObject`
    WaitForSingleObject,
    /// `NtCreateKey`
    CreateKey,
    /// `NtQueryValueKey`
    QueryValueKey,
}

impl ServiceId {
    /// The canonical service name.
    pub fn name(self) -> &'static str {
        match self {
            Self::CreateFile => "NtCreateFile",
            Self::ReadFile => "NtReadFile",
            Self::WriteFile => "NtWriteFile",
            Self::QueryInformationProcess => "NtQueryInformationProcess",
            Self::CreateProcess => "NtCreateProcess",
            Self::CreateThread => "NtCreateThread",
            Self::TerminateProcess => "NtTerminateProcess",
            Self::CreateSection => "NtCreateSection",
            Self::MapViewOfSection => "NtMapViewOfSection",
            Self::WaitForSingleObject => "NtWaitForSingleObject",
            Self::CreateKey => "NtCreateKey",
            Self::QueryValueKey => "NtQueryValueKey",
        }
    }

    /// The stable index used in the dispatch table. Numbers follow the
    /// order of the table, not the raw NT binary numbers, and are
    /// therefore AyanamiOS-internal.
    pub fn index(self) -> usize {
        match self {
            Self::CreateFile => 0,
            Self::ReadFile => 1,
            Self::WriteFile => 2,
            Self::QueryInformationProcess => 3,
            Self::CreateProcess => 4,
            Self::CreateThread => 5,
            Self::TerminateProcess => 6,
            Self::CreateSection => 7,
            Self::MapViewOfSection => 8,
            Self::WaitForSingleObject => 9,
            Self::CreateKey => 10,
            Self::QueryValueKey => 11,
        }
    }

    /// Builds a service id from a table index.
    pub fn from_index(index: usize) -> Option<Self> {
        const ALL: [ServiceId; 12] = [
            ServiceId::CreateFile,
            ServiceId::ReadFile,
            ServiceId::WriteFile,
            ServiceId::QueryInformationProcess,
            ServiceId::CreateProcess,
            ServiceId::CreateThread,
            ServiceId::TerminateProcess,
            ServiceId::CreateSection,
            ServiceId::MapViewOfSection,
            ServiceId::WaitForSingleObject,
            ServiceId::CreateKey,
            ServiceId::QueryValueKey,
        ];
        ALL.get(index).copied()
    }

    /// The shape of the arguments this service accepts.
    pub fn signature(self) -> Signature {
        match self {
            Self::CreateFile => Signature {
                name: self.name(),
                pointer_args: 1,
                handle_out: true,
            },
            Self::ReadFile | Self::WriteFile => Signature {
                name: self.name(),
                pointer_args: 2,
                handle_out: false,
            },
            Self::QueryInformationProcess => Signature {
                name: self.name(),
                pointer_args: 2,
                handle_out: false,
            },
            Self::CreateProcess | Self::CreateThread | Self::CreateSection => Signature {
                name: self.name(),
                pointer_args: 1,
                handle_out: true,
            },
            Self::MapViewOfSection => Signature {
                name: self.name(),
                pointer_args: 2,
                handle_out: false,
            },
            Self::TerminateProcess | Self::WaitForSingleObject => Signature {
                name: self.name(),
                pointer_args: 0,
                handle_out: false,
            },
            Self::CreateKey => Signature {
                name: self.name(),
                pointer_args: 2,
                handle_out: true,
            },
            Self::QueryValueKey => Signature {
                name: self.name(),
                pointer_args: 2,
                handle_out: false,
            },
        }
    }
}

/// The argument shape of a service, used for probing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Signature {
    /// Canonical service name.
    pub name: &'static str,
    /// How many of the arguments are pointer-like buffers.
    pub pointer_args: usize,
    /// Whether the service returns a handle.
    pub handle_out: bool,
}

/// The probed arguments of a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// The service being called.
    pub service: ServiceId,
    /// Buffer lengths of the pointer-like arguments, in order.
    pub buffer_lengths: Vec<usize>,
}

/// Result of a dispatched call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchResult {
    /// The NT status of the call.
    pub status: NtStatus,
    /// The produced handle, when the service returns one.
    pub handle: Option<u32>,
}

/// Probes a call the way `MmProbeAndLockPages` guards kernel buffers:
/// every pointer argument must carry a plausible length, and the total
/// buffered bytes must stay within the per-call budget.
pub fn probe(call: &Call, budget: usize) -> Result<(), NtError> {
    let signature = call.service.signature();
    if call.buffer_lengths.len() != signature.pointer_args {
        return Err(NtError::Status(NtStatus::INVALID_PARAMETER));
    }
    let total: usize = call.buffer_lengths.iter().sum::<usize>();
    if total > budget {
        return Err(NtError::Status(NtStatus::INSUFFICIENT_RESOURCES));
    }
    for length in call.buffer_lengths.iter() {
        if *length == 0 {
            // A zero-length buffer is illegal for required pointer
            // arguments in this core.
            return Err(NtError::Status(NtStatus::INVALID_PARAMETER));
        }
    }
    Ok(())
}

/// A dispatch table: services with their probe budget.
#[derive(Debug, Clone)]
pub struct ServiceTable {
    budget: usize,
}

impl ServiceTable {
    /// Creates a table with the given per-call probe budget.
    pub fn new(budget: usize) -> Self {
        Self { budget }
    }

    /// Validates and dispatches a call through the handler function.
    pub fn dispatch(
        &self,
        call: &Call,
        handler: &dyn Fn(&Call) -> DispatchResult,
    ) -> Result<DispatchResult, NtError> {
        probe(call, self.budget)?;
        Ok(handler(call))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::NtStatus;

    fn ok_handler(_call: &Call) -> DispatchResult {
        DispatchResult {
            status: NtStatus::SUCCESS,
            handle: Some(0x10),
        }
    }

    fn failing_handler(_call: &Call) -> DispatchResult {
        DispatchResult {
            status: NtStatus::ACCESS_DENIED,
            handle: None,
        }
    }

    fn sample_call() -> Call {
        Call {
            service: ServiceId::CreateFile,
            buffer_lengths: vec![24],
        }
    }

    #[test]
    fn services_keep_their_table_order() {
        assert_eq!(ServiceId::from_index(0), Some(ServiceId::CreateFile));
        assert_eq!(ServiceId::from_index(11), Some(ServiceId::QueryValueKey));
        assert_eq!(ServiceId::from_index(12), None);
        for index in 0..12 {
            let service = ServiceId::from_index(index).expect("service");
            assert_eq!(service.index(), index);
            assert!(!service.name().is_empty());
        }
    }

    #[test]
    fn probing_validates_pointer_args_and_budget() {
        // Correct arity passes.
        assert!(probe(&sample_call(), 1024).is_ok());
        // Wrong arity fails.
        let mut too_many = sample_call();
        too_many.buffer_lengths.push(8);
        let error = probe(&too_many, 1024).expect_err("arity");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::INVALID_PARAMETER),
            _ => panic!("wrong kind"),
        }
        // Over-budget fails.
        let mut huge = sample_call();
        huge.buffer_lengths = vec![2048];
        let error = probe(&huge, 1024).expect_err("budget");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::INSUFFICIENT_RESOURCES),
            _ => panic!("wrong kind"),
        }
        // A zero-length required buffer fails.
        let mut empty = sample_call();
        empty.buffer_lengths = vec![0];
        let error = probe(&empty, 1024).expect_err("empty buffer");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::INVALID_PARAMETER),
            _ => panic!("wrong kind"),
        }
    }

    #[test]
    fn dispatch_routes_to_handlers() {
        let table = ServiceTable::new(1024);
        let result = table.dispatch(&sample_call(), &ok_handler).expect("ok");
        assert_eq!(result.status, NtStatus::SUCCESS);
        assert_eq!(result.handle, Some(0x10));
        let result = table
            .dispatch(&sample_call(), &failing_handler)
            .expect("routed");
        assert_eq!(result.status, NtStatus::ACCESS_DENIED);
    }

    #[test]
    fn a_probe_failure_never_reaches_the_handler() {
        let table = ServiceTable::new(16);
        let mut huge = sample_call();
        huge.buffer_lengths = vec![64];
        let error = table.dispatch(&huge, &ok_handler).expect_err("blocked");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::INSUFFICIENT_RESOURCES),
            _ => panic!("wrong kind"),
        }
    }
}
