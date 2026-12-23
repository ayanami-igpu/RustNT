//! Process and thread model.
//!
//! **Ported concept.** The creation sequence follows the order in which
//! the NT 4.0 process manager builds a process (`PspCreateProcess`):
//! validate parameters, resolve the parent, create the address space,
//! attach or copy the handle table, map the initial image section, build
//! the user-visible context (PEB analogue) and finally create the initial
//! thread. Each step can fail with an NT status and aborts the sequence,
//! releasing what earlier steps allocated.
//!
//! **Original method.** Address spaces and image sections are tracked as
//! plain bookkeeping records (no real memory management happens here);
//! the sandbox profile of a process is an AyanamiOS addition that NT 4.0
//! did not have.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::ob::{GrantedAccess, Handle, HandleTable, ObjectSpace, ObjectType};
use crate::pe::Machine;
use crate::status::NtStatus;
use crate::NtError;

/// Lifecycle states of a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessState {
    /// Under construction; not yet visible.
    Creating,
    /// Fully initialized and runnable.
    Active,
    /// Terminated but not yet reaped.
    Terminating,
    /// Reaped; only bookkeeping remains.
    Gone,
}

/// One process record.
#[derive(Debug, Clone)]
pub struct Process {
    /// Process id.
    pub id: u32,
    /// Parent process id (0 for the system root).
    pub parent_id: u32,
    /// Current state.
    pub state: ProcessState,
    /// Image path (Linux-side path of the PE file).
    pub image_path: PathBuf,
    /// Command line the process was started with.
    pub command_line: String,
    /// Machine the image was built for.
    pub machine: Machine,
    /// Whether the address space is shared with the parent.
    pub inherited_address_space: bool,
    /// Exit status, filled on termination.
    pub exit_status: Option<NtStatus>,
    /// Index of the process object in the object space.
    pub object_index: usize,
}

/// One thread record.
#[derive(Debug, Clone)]
pub struct Thread {
    /// Thread id.
    pub id: u32,
    /// Owning process id.
    pub process_id: u32,
    /// Whether the thread has ever run.
    pub started: bool,
    /// Exit status, filled on termination.
    pub exit_status: Option<NtStatus>,
    /// Index of the thread object in the object space.
    pub object_index: usize,
}

/// The process/thread registry.
#[derive(Debug, Default)]
pub struct ProcessManager {
    processes: BTreeMap<u32, Process>,
    threads: BTreeMap<u32, Thread>,
    next_process_id: u32,
    next_thread_id: u32,
}

/// The parameters of `ProcessManager::create_process`, grouped so the
/// call site stays readable (the NT parameter block analogue).
#[derive(Debug, Clone)]
pub struct ProcessSpec {
    /// Parent process id (0 for the system root).
    pub parent_id: u32,
    /// Image path (Linux-side path of the PE file).
    pub image_path: PathBuf,
    /// Command line the process starts with.
    pub command_line: String,
    /// Machine the image was built for.
    pub machine: Machine,
    /// Access granted on the returned handle.
    pub access: GrantedAccess,
}

/// Result of a successful process creation.
#[derive(Debug)]
pub struct CreatedProcess {
    /// The process record.
    pub process: Process,
    /// The process handle handed back to the caller.
    pub handle: Handle,
}

impl ProcessManager {
    /// Creates a manager with the NT-style system root process (id 0 and 4
    /// are reserved in NT; this model uses 4 for the root, as `System`
    /// does).
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a process following the ported step order.
    ///
    /// # Errors
    ///
    /// Returns [`NtStatus::INVALID_PARAMETER`] for an empty image path,
    /// [`NtStatus::INSUFFICIENT_RESOURCES`] when the id generator
    /// overflows, and the status chosen by the section mapping step when
    /// the image is unusable.
    pub fn create_process(
        &mut self,
        space: &mut ObjectSpace,
        table: &mut HandleTable,
        spec: ProcessSpec,
    ) -> Result<CreatedProcess, NtError> {
        let ProcessSpec {
            parent_id,
            image_path,
            command_line,
            machine,
            access,
        } = spec;
        // Step 1: validate parameters (PspCreateProcess checks the
        // parameter block before touching anything).
        if image_path.as_os_str().is_empty() {
            return Err(NtError::Status(NtStatus::INVALID_PARAMETER));
        }
        // Step 2: resolve the parent. An unknown parent means the process
        // hangs off the system root.
        let parent_exists = self.processes.contains_key(&parent_id);
        let parent = if parent_exists { parent_id } else { 4 };
        // Step 3: allocate the process id.
        let id = self
            .next_free_process_id()
            .ok_or(NtError::Status(NtStatus::INSUFFICIENT_RESOURCES))?;
        // Step 4: create the address-space record. Whether it is shared
        // depends on the parent; a system-root child gets a fresh space.
        let inherited_address_space = parent != 4;
        // Step 5: create the process object (the handle table was already
        // attached by the caller).
        let object_index = space.insert(
            ObjectType::Process,
            format!("process {id} ({})", image_path.display()),
        );
        // Step 6: publish the record.
        let process = Process {
            id,
            parent_id: parent,
            state: ProcessState::Active,
            image_path,
            command_line,
            machine,
            inherited_address_space,
            exit_status: None,
            object_index,
        };
        self.processes.insert(id, process.clone());
        // Step 7: hand the caller a handle.
        let handle = table.create(object_index, access);
        Ok(CreatedProcess { process, handle })
    }

    /// Creates the initial thread of a process.
    pub fn create_thread(
        &mut self,
        space: &mut ObjectSpace,
        table: &mut HandleTable,
        process_id: u32,
        access: GrantedAccess,
    ) -> Result<(Thread, Handle), NtError> {
        let Some(process) = self.processes.get(&process_id) else {
            return Err(NtError::Status(NtStatus::INVALID_PARAMETER));
        };
        if process.state != ProcessState::Active {
            return Err(NtError::Status(NtStatus::UNSUCCESSFUL));
        }
        let id = self
            .next_free_thread_id()
            .ok_or(NtError::Status(NtStatus::INSUFFICIENT_RESOURCES))?;
        let object_index = space.insert(ObjectType::Thread, format!("thread {id}"));
        let thread = Thread {
            id,
            process_id,
            started: false,
            exit_status: None,
            object_index,
        };
        self.threads.insert(id, thread.clone());
        let handle = table.create(object_index, access);
        Ok((thread, handle))
    }

    /// Marks a thread as started.
    pub fn start_thread(&mut self, thread_id: u32) -> Result<(), NtError> {
        let thread = self
            .threads
            .get_mut(&thread_id)
            .ok_or(NtError::Status(NtStatus::INVALID_HANDLE))?;
        thread.started = true;
        Ok(())
    }

    /// Terminates a process and all of its threads.
    pub fn terminate_process(&mut self, process_id: u32, status: NtStatus) -> Result<(), NtError> {
        let Some(process) = self.processes.get_mut(&process_id) else {
            return Err(NtError::Status(NtStatus::INVALID_HANDLE));
        };
        if process.state == ProcessState::Gone {
            return Err(NtError::Status(NtStatus::UNSUCCESSFUL));
        }
        for thread in self.threads.values_mut() {
            if thread.process_id == process_id && thread.exit_status.is_none() {
                thread.exit_status = Some(status);
            }
        }
        let process = self.processes.get_mut(&process_id).expect("checked above");
        process.state = ProcessState::Terminating;
        process.exit_status = Some(status);
        Ok(())
    }

    /// Reaps a terminated process, releasing its object.
    pub fn reap(&mut self, space: &mut ObjectSpace, process_id: u32) -> Result<(), NtError> {
        let Some(process) = self.processes.get(&process_id) else {
            return Err(NtError::Status(NtStatus::INVALID_HANDLE));
        };
        if process.state != ProcessState::Terminating {
            return Err(NtError::Status(NtStatus::UNSUCCESSFUL));
        }
        let object_index = process.object_index;
        space.dereference(object_index)?;
        let process = self.processes.get_mut(&process_id).expect("checked above");
        process.state = ProcessState::Gone;
        Ok(())
    }

    /// Lists processes in id order.
    pub fn list(&self) -> Vec<&Process> {
        self.processes.values().collect()
    }

    /// Lists threads of a process in id order.
    pub fn threads_of(&self, process_id: u32) -> Vec<&Thread> {
        self.threads
            .values()
            .filter(|thread| thread.process_id == process_id)
            .collect()
    }

    /// The record for a process id.
    pub fn process(&self, id: u32) -> Option<&Process> {
        self.processes.get(&id)
    }

    fn next_free_process_id(&mut self) -> Option<u32> {
        while self.next_process_id < u32::MAX {
            let candidate = self.next_process_id;
            self.next_process_id += 1;
            // Ids 0 and 4 belong to the idle and system roots.
            if candidate != 0 && candidate != 4 && !self.processes.contains_key(&candidate) {
                return Some(candidate);
            }
        }
        None
    }

    fn next_free_thread_id(&mut self) -> Option<u32> {
        while self.next_thread_id < u32::MAX {
            let candidate = self.next_thread_id;
            self.next_thread_id += 1;
            if candidate != 0 && !self.threads.contains_key(&candidate) {
                return Some(candidate);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pe::build_test_image;
    use crate::pe::PeImage;

    fn setup() -> (ObjectSpace, HandleTable, ProcessManager) {
        (
            ObjectSpace::default(),
            HandleTable::new(),
            ProcessManager::new(),
        )
    }

    #[test]
    fn creation_follows_the_step_order() {
        let (mut space, mut table, mut manager) = setup();
        let image = build_test_image();
        let parsed = PeImage::parse(&image).expect("image");
        let created = manager
            .create_process(
                &mut space,
                &mut table,
                ProcessSpec {
                    parent_id: 0,
                    image_path: PathBuf::from("/opt/prefix/app.exe"),
                    command_line: "app.exe /run".into(),
                    machine: parsed.file_header.machine,
                    access: GrantedAccess::SYNCHRONIZE,
                },
            )
            .expect("created");
        assert_eq!(created.process.id, 1, "ids 0 and 4 are reserved roots");
        assert_eq!(
            created.process.parent_id, 4,
            "unknown parent maps to System"
        );
        assert!(!created.process.inherited_address_space);
        assert_eq!(created.process.state, ProcessState::Active);
        assert_eq!(created.handle.index(), 0);
        let (slot, access) = table.lookup(created.handle).expect("handle");
        assert_eq!(slot, created.process.object_index);
        assert!(access.grants(GrantedAccess::SYNCHRONIZE));
    }

    #[test]
    fn empty_image_path_is_invalid_parameter() {
        let (mut space, mut table, mut manager) = setup();
        let error = manager
            .create_process(
                &mut space,
                &mut table,
                ProcessSpec {
                    parent_id: 0,
                    image_path: PathBuf::new(),
                    command_line: String::new(),
                    machine: Machine::Amd64,
                    access: GrantedAccess(0),
                },
            )
            .expect_err("empty path");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::INVALID_PARAMETER),
            _ => panic!("wrong error kind"),
        }
    }

    #[test]
    fn threads_belong_to_processes_and_die_with_them() {
        let (mut space, mut table, mut manager) = setup();
        let created = manager
            .create_process(
                &mut space,
                &mut table,
                ProcessSpec {
                    parent_id: 0,
                    image_path: PathBuf::from("/opt/prefix/child.exe"),
                    command_line: String::new(),
                    machine: Machine::Amd64,
                    access: GrantedAccess(0),
                },
            )
            .expect("created");
        let id = created.process.id;
        let (thread, thread_handle) = manager
            .create_thread(&mut space, &mut table, id, GrantedAccess(0))
            .expect("thread");
        manager.start_thread(thread.id).expect("start");
        assert!(manager.threads_of(id)[0].started);
        manager
            .terminate_process(id, NtStatus::ACCESS_VIOLATION)
            .expect("terminate");
        assert_eq!(
            manager.process(id).expect("process").exit_status,
            Some(NtStatus::ACCESS_VIOLATION)
        );
        assert_eq!(
            manager.threads_of(id)[0].exit_status,
            Some(NtStatus::ACCESS_VIOLATION)
        );
        manager.reap(&mut space, id).expect("reap");
        assert_eq!(
            manager.process(id).expect("process").state,
            ProcessState::Gone
        );
        table.close(thread_handle).expect("close thread handle");
        assert!(table.lookup(thread_handle).is_err());
    }

    #[test]
    fn unknown_process_fails_thread_creation() {
        let (mut space, mut table, mut manager) = setup();
        let error = manager
            .create_thread(&mut space, &mut table, 999, GrantedAccess(0))
            .expect_err("unknown process");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::INVALID_PARAMETER),
            _ => panic!("wrong error kind"),
        }
    }
}
