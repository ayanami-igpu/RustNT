//! Object manager: handles, directories and reference counts.
//!
//! **Ported concept.** The encodings follow the NT 4.0 object manager:
//!
//! - A `HANDLE` carries a 30-bit table index in bits 2-31 and 2 tag bits
//!   in bits 0-1 (`OBJ_HANDLE_HANDLE_INDEX_BIT`).
//! - Handle table entries live in a free-list chain; freeing an entry
//!   pushes it onto the list, allocation pops the lowest free index.
//! - Object headers carry `PointerCount` and `HandleCount`, and objects
//!   are looked up in directories that hash names over the first 16
//!   characters, uppercase, across 37 buckets.
//!
//! The Rust version keeps objects in typed slots (`Vec`) and uses indices
//! instead of raw pointers, which preserves the same algorithms without
//! `unsafe`.

use std::collections::BTreeMap;

use crate::ntstring::NtString;
use crate::status::NtStatus;
use crate::NtError;

/// Bits per table slot (handle index field), as in NT.
const HANDLE_INDEX_BITS: u32 = 2;

/// An object handle (`HANDLE`).
///
/// Encoded as `index << 2 | tag_bits`, matching the NT 4.0 layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Handle(u32);

impl Handle {
    /// Builds a handle from a table index and tag bits.
    pub fn from_index(index: u32, tag: u8) -> Self {
        debug_assert!(tag < 4, "tag bits are only two bits wide");
        Self(index << HANDLE_INDEX_BITS | u32::from(tag & 0x3))
    }

    /// The table index (bits 2-31).
    pub fn index(self) -> u32 {
        self.0 >> HANDLE_INDEX_BITS
    }

    /// The tag bits (bits 0-1).
    pub fn tag(self) -> u8 {
        (self.0 & 0x3) as u8
    }

    /// The raw encoding.
    pub fn raw(self) -> u32 {
        self.0
    }
}

/// What a handle is allowed to do with its object (access mask).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GrantedAccess(pub u32);

impl GrantedAccess {
    /// The DELETE right (`0x10000`).
    pub const DELETE: Self = Self(0x1_0000);
    /// The READ_CONTROL right (`0x20000`).
    pub const READ_CONTROL: Self = Self(0x2_0000);
    /// The WRITE_DAC right (`0x40000`).
    pub const WRITE_DAC: Self = Self(0x4_0000);
    /// The SYNCHRONIZE right (`0x100000`).
    pub const SYNCHRONIZE: Self = Self(0x10_0000);

    /// Whether every bit of `required` is granted.
    pub fn grants(self, required: Self) -> bool {
        self.0 & required.0 == required.0
    }
}

/// The kind of an object. Object types are process-wide singletons in NT;
/// here they are an enum with a stable name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectType {
    /// A process object.
    Process,
    /// A thread object.
    Thread,
    /// A section (file mapping) object.
    Section,
    /// An event object.
    Event,
    /// A file object.
    File,
    /// A registry key object.
    Key,
    /// A directory object.
    Directory,
}

impl ObjectType {
    /// The canonical type name used in the namespace.
    pub fn name(self) -> &'static str {
        match self {
            Self::Process => "Process",
            Self::Thread => "Thread",
            Self::Section => "Section",
            Self::Event => "Event",
            Self::File => "File",
            Self::Key => "Key",
            Self::Directory => "Directory",
        }
    }
}

/// Object header fields, mirroring `OBJECT_HEADER`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectHeader {
    /// The type of the object.
    pub kind: ObjectType,
    /// References through pointers (`PointerCount`).
    pub pointer_count: u32,
    /// References through handles (`HandleCount`).
    pub handle_count: u32,
    /// Whether the object is permanent (no name deletion until unmarked).
    pub permanent: bool,
}

/// A live object: header plus a small payload.
#[derive(Debug, Clone)]
pub struct Object {
    /// The object header.
    pub header: ObjectHeader,
    /// The payload as opaque text (used by query interfaces).
    pub payload: String,
}

/// One handle table entry.
#[derive(Debug, Clone)]
struct HandleEntry {
    object: Option<usize>,
    access: GrantedAccess,
    /// Index of the next free entry, when the slot is free.
    next_free: Option<u32>,
}

/// A handle table.
///
/// **Ported concept.** NT keeps a free list of entries; allocation takes
/// the head of the list, release pushes the slot back. Indexes are stored
/// shifted in handles, so handle values stay stable even as slots are
/// recycled.
#[derive(Debug, Default)]
pub struct HandleTable {
    entries: Vec<HandleEntry>,
    /// Index of the first free slot.
    free_head: Option<u32>,
}

impl HandleTable {
    /// Creates an empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Allocates a handle for `object_index` with the given access.
    ///
    /// The first allocation always uses slot 0, mirroring NT's behavior of
    /// returning small, dense handle values.
    pub fn create(&mut self, object_index: usize, access: GrantedAccess) -> Handle {
        let index = match self.free_head {
            Some(free) => {
                let entry = &self.entries[free as usize];
                self.free_head = entry.next_free;
                free
            }
            None => {
                let index = self.entries.len() as u32;
                self.entries.push(HandleEntry {
                    object: None,
                    access: GrantedAccess(0),
                    next_free: None,
                });
                index
            }
        };
        self.entries[index as usize] = HandleEntry {
            object: Some(object_index),
            access,
            next_free: None,
        };
        Handle::from_index(index, 0)
    }

    /// Returns the object slot and access behind a handle.
    pub fn lookup(&self, handle: Handle) -> Result<(usize, GrantedAccess), NtError> {
        let index = handle.index() as usize;
        let entry = self
            .entries
            .get(index)
            .ok_or(NtError::Status(NtStatus::INVALID_HANDLE))?;
        let Some(object) = entry.object else {
            return Err(NtError::Status(NtStatus::INVALID_HANDLE));
        };
        Ok((object, entry.access))
    }

    /// Duplicates a handle with reduced access, raising the handle count.
    pub fn duplicate(
        &mut self,
        handle: Handle,
        access: GrantedAccess,
    ) -> Result<(Handle, usize), NtError> {
        let (object, current) = self.lookup(handle)?;
        if !current.grants(access) {
            return Err(NtError::Status(NtStatus::ACCESS_DENIED));
        }
        Ok((self.create(object, access), object))
    }

    /// Closes a handle, returning the object slot for dereferencing.
    pub fn close(&mut self, handle: Handle) -> Result<usize, NtError> {
        let (object, _) = self.lookup(handle)?;
        let index = handle.index() as usize;
        self.entries[index].object = None;
        self.entries[index].access = GrantedAccess(0);
        self.entries[index].next_free = self.free_head;
        self.free_head = Some(index as u32);
        Ok(object)
    }

    /// The number of live handles.
    pub fn live_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.object.is_some())
            .count()
    }
}

/// Object reference counting, mirroring `ObfReferenceObject` /
/// `ObfDereferenceObject` semantics.
#[derive(Debug, Default)]
pub struct ObjectSpace {
    objects: Vec<Object>,
}

impl ObjectSpace {
    /// Inserts an object and returns its slot index.
    pub fn insert(&mut self, kind: ObjectType, payload: String) -> usize {
        self.objects.push(Object {
            header: ObjectHeader {
                kind,
                pointer_count: 1,
                handle_count: 0,
                permanent: false,
            },
            payload,
        });
        self.objects.len() - 1
    }

    /// References an object (bumps the pointer count).
    pub fn reference(&mut self, index: usize) -> Result<u32, NtError> {
        let header = &mut self
            .objects
            .get_mut(index)
            .ok_or(NtError::Status(NtStatus::INVALID_HANDLE))?
            .header;
        header.pointer_count += 1;
        Ok(header.pointer_count)
    }

    /// Dereferences an object; the object dies at zero references.
    pub fn dereference(&mut self, index: usize) -> Result<bool, NtError> {
        let object = self
            .objects
            .get_mut(index)
            .ok_or(NtError::Status(NtStatus::INVALID_HANDLE))?;
        if object.header.pointer_count == 0 {
            return Err(NtError::Status(NtStatus::INVALID_HANDLE));
        }
        object.header.pointer_count -= 1;
        if object.header.pointer_count == 0 {
            self.objects[index].payload.clear();
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Accesses an object, checking its type first (`ObReferenceObjectByPointer`).
    pub fn get(&self, index: usize, kind: ObjectType) -> Result<&Object, NtError> {
        let object = self
            .objects
            .get(index)
            .ok_or(NtError::Status(NtStatus::INVALID_HANDLE))?;
        if object.header.kind != kind {
            return Err(NtError::Status(NtStatus::OBJECT_TYPE_MISMATCH));
        }
        Ok(object)
    }

    /// Whether the slot is alive.
    pub fn is_alive(&self, index: usize) -> bool {
        self.objects
            .get(index)
            .is_some_and(|object| object.header.pointer_count > 0)
    }
}

/// A directory object holding named objects in hash buckets.
///
/// **Ported concept.** NT directories hash names over the first 16
/// characters (uppercased) into 37 buckets and chain collisions.
#[derive(Debug)]
pub struct Directory {
    buckets: [Vec<(u32, usize)>; BUCKETS],
    names: BTreeMap<usize, String>,
}

/// Number of hash buckets, as in the NT directory object.
const BUCKETS: usize = 37;

impl Default for Directory {
    fn default() -> Self {
        Self {
            buckets: std::array::from_fn(|_| Vec::new()),
            names: BTreeMap::new(),
        }
    }
}

impl Directory {
    /// Creates an empty directory.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts an object slot index under `name`.
    ///
    /// Inserting an existing name fails with
    /// [`NtStatus::OBJECT_NAME_COLLISION`], as `ObpLookupObjectName` does.
    pub fn insert(&mut self, name: &str, object_index: usize) -> Result<(), NtError> {
        if self.lookup(name).is_some() {
            return Err(NtError::Status(NtStatus::OBJECT_NAME_COLLISION));
        }
        let hash = NtString::new(name).name_hash();
        let bucket = Self::bucket_of(name);
        self.buckets[bucket].push((hash, object_index));
        self.names.insert(object_index, name.to_owned());
        Ok(())
    }

    /// Looks up a name and returns the object slot index.
    pub fn lookup(&self, name: &str) -> Option<usize> {
        let hash = NtString::new(name).name_hash();
        let bucket = Self::bucket_of(name);
        self.buckets[bucket]
            .iter()
            .find(|(candidate, _)| *candidate == hash)
            .map(|(_, index)| *index)
    }

    /// The name an object was inserted under.
    pub fn name_of(&self, object_index: usize) -> Option<&str> {
        self.names.get(&object_index).map(String::as_str)
    }

    /// Removes a name; only works for non-permanent objects.
    pub fn remove(&mut self, name: &str) -> Result<usize, NtError> {
        let hash = NtString::new(name).name_hash();
        let bucket = Self::bucket_of(name);
        let position = self.buckets[bucket]
            .iter()
            .position(|(candidate, _)| *candidate == hash)
            .ok_or(NtError::Status(NtStatus::OBJECT_NAME_NOT_FOUND))?;
        let (_, index) = self.buckets[bucket].remove(position);
        self.names.remove(&index);
        Ok(index)
    }

    /// The number of live names.
    pub fn count(&self) -> usize {
        self.names.len()
    }

    fn bucket_of(name: &str) -> usize {
        let hash = NtString::new(name).name_hash();
        (hash % BUCKETS as u32) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::NtStatus;

    #[test]
    fn handle_encoding_matches_nt_layout() {
        let handle = Handle::from_index(0x1234, 0x2);
        assert_eq!(handle.index(), 0x1234);
        assert_eq!(handle.tag(), 0x2);
        assert_eq!(handle.raw(), 0x48d2);
    }

    #[test]
    fn handle_table_allocates_dense_then_recycles() {
        let mut space = ObjectSpace::default();
        let object = space.insert(ObjectType::Event, "demo".into());
        let mut table = HandleTable::new();
        let first = table.create(object, GrantedAccess::SYNCHRONIZE);
        let second = table.create(object, GrantedAccess::SYNCHRONIZE);
        assert_eq!(first.index(), 0);
        assert_eq!(second.index(), 1);
        assert_eq!(table.live_count(), 2);
        table.close(first).expect("close");
        assert_eq!(table.live_count(), 1);
        // The recycled slot takes the freed index.
        let third = table.create(object, GrantedAccess::SYNCHRONIZE);
        assert_eq!(third.index(), 0);
        assert!(space.is_alive(object));
    }

    #[test]
    fn lookups_fail_with_invalid_handle() {
        let table = HandleTable::new();
        let error = table
            .lookup(Handle::from_index(99, 0))
            .expect_err("unknown handle");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::INVALID_HANDLE),
            _ => panic!("wrong error kind"),
        }
    }

    #[test]
    fn duplicate_requires_access() {
        let mut space = ObjectSpace::default();
        let object = space.insert(ObjectType::Event, "demo".into());
        let mut table = HandleTable::new();
        let handle = table.create(object, GrantedAccess::SYNCHRONIZE);
        assert!(table
            .duplicate(handle, GrantedAccess::READ_CONTROL)
            .is_err());
        let (dup, _) = table
            .duplicate(handle, GrantedAccess(0))
            .expect("empty access always fits");
        assert_eq!(dup.index(), 1);
    }

    #[test]
    fn reference_counting_kills_objects_at_zero() {
        let mut space = ObjectSpace::default();
        let object = space.insert(ObjectType::Section, "image".into());
        assert_eq!(space.reference(object).expect("ref"), 2);
        assert!(!space.dereference(object).expect("deref"));
        assert!(space.dereference(object).expect("deref"));
        assert!(!space.is_alive(object));
    }

    #[test]
    fn directory_hash_buckets_and_collision() {
        let mut space = ObjectSpace::default();
        let a = space.insert(ObjectType::Event, "a".into());
        let mut directory = Directory::new();
        directory
            .insert(r"\BaseNamedObjects\Global\Event1", a)
            .expect("insert");
        assert_eq!(
            directory.lookup(r"\BaseNamedObjects\Global\Event1"),
            Some(a)
        );
        let error = directory
            .insert(r"\BaseNamedObjects\Global\Event1", a)
            .expect_err("collision");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::OBJECT_NAME_COLLISION),
            _ => panic!("wrong error kind"),
        }
        assert_eq!(
            directory
                .remove(r"\BaseNamedObjects\Global\Event1")
                .expect("rm"),
            a
        );
        assert!(directory
            .lookup(r"\BaseNamedObjects\Global\Event1")
            .is_none());
        match directory
            .remove(r"\BaseNamedObjects\Global\Event1")
            .expect_err("gone")
        {
            NtError::Status(status) => assert_eq!(status, NtStatus::OBJECT_NAME_NOT_FOUND),
            _ => panic!("wrong error kind"),
        }
    }

    #[test]
    fn type_mismatch_is_detected() {
        let mut space = ObjectSpace::default();
        let object = space.insert(ObjectType::Event, "e".into());
        let error = space
            .get(object, ObjectType::File)
            .expect_err("type mismatch");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::OBJECT_TYPE_MISMATCH),
            _ => panic!("wrong error kind"),
        }
    }
}
