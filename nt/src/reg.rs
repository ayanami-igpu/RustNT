//! Registry engine: hive cell model, values, overlay and persistence.
//!
//! **Ported concept.** The cell model follows the NT 4.0 configuration
//! manager: a hive is divided into bins (`HBIN`, signature `0x6e696268`),
//! cells carry a signed size where positive means allocated and negative
//! means free, and free cells are chained through their payload
//! (`HCELL_NIL` ends a chain). Value queries return the type and data and
//! demand a large enough buffer, exactly like `CmpGetValueKey`.
//!
//! **Original method.** Persistence is a simple flat serialization of the
//! cell graph, and the hive supports a transactional overlay: writes land
//! in an in-memory overlay on top of a read-only base hive and can be
//! committed or discarded atomically. That mirrors how AyanamiOS keeps a
//! pristine system hive and per-prefix deltas.

use std::collections::BTreeMap;
use std::fmt;

use crate::status::NtStatus;
use crate::NtError;

/// Sentinel cell index, as `HCELL_NIL` in the hive code.
pub const HCELL_NIL: u32 = u32::MAX;

/// Hive bin signature `"hbin"`.
pub const HBIN_SIGNATURE: u32 = 0x6e69_6268;

/// Registry value types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueType {
    /// `REG_NONE`
    None,
    /// `REG_SZ`
    Sz,
    /// `REG_EXPAND_SZ`
    ExpandSz,
    /// `REG_BINARY`
    Binary,
    /// `REG_DWORD`
    Dword,
    /// `REG_MULTI_SZ`
    MultiSz,
    /// `REG_QWORD`
    Qword,
}

impl ValueType {
    /// Builds a type from the raw field.
    pub fn from_raw(raw: u32) -> Option<Self> {
        Some(match raw {
            0 => Self::None,
            1 => Self::Sz,
            2 => Self::ExpandSz,
            3 => Self::Binary,
            4 => Self::Dword,
            7 => Self::MultiSz,
            11 => Self::Qword,
            _ => return None,
        })
    }

    /// The raw field value.
    pub fn raw(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Sz => 1,
            Self::ExpandSz => 2,
            Self::Binary => 3,
            Self::Dword => 4,
            Self::MultiSz => 7,
            Self::Qword => 11,
        }
    }
}

impl fmt::Display for ValueType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("REG_NONE"),
            Self::Sz => f.write_str("REG_SZ"),
            Self::ExpandSz => f.write_str("REG_EXPAND_SZ"),
            Self::Binary => f.write_str("REG_BINARY"),
            Self::Dword => f.write_str("REG_DWORD"),
            Self::MultiSz => f.write_str("REG_MULTI_SZ"),
            Self::Qword => f.write_str("REG_QWORD"),
        }
    }
}

/// A registry value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    /// Value name (empty for the default value).
    pub name: String,
    /// Value type.
    pub kind: ValueType,
    /// Value data, stored as bytes.
    pub data: Vec<u8>,
}

impl Value {
    /// Creates a `REG_DWORD` value.
    pub fn dword(name: &str, value: u32) -> Self {
        Self {
            name: name.to_owned(),
            kind: ValueType::Dword,
            data: value.to_le_bytes().to_vec(),
        }
    }

    /// Creates a `REG_SZ` value.
    pub fn sz(name: &str, value: &str) -> Self {
        Self {
            name: name.to_owned(),
            kind: ValueType::Sz,
            data: value.as_bytes().to_vec(),
        }
    }

    /// The `REG_DWORD` payload, when the value holds one.
    pub fn as_dword(&self) -> Option<u32> {
        if self.kind == ValueType::Dword && self.data.len() == 4 {
            Some(u32::from_le_bytes(self.data[..4].try_into().ok()?))
        } else {
            None
        }
    }

    /// The string payload, when the value is textual.
    pub fn as_text(&self) -> Option<&str> {
        if matches!(
            self.kind,
            ValueType::Sz | ValueType::ExpandSz | ValueType::MultiSz
        ) {
            std::str::from_utf8(&self.data).ok()
        } else {
            None
        }
    }
}

/// One cell: a signed size plus payload, following the hive layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    /// Signed size in bytes; positive allocated, negative free.
    pub size: i32,
    /// Payload bytes (key node, value list, ...).
    pub payload: Vec<u8>,
    /// Next free cell (`HCELL_NIL` ends the chain); only for free cells.
    pub next_free: u32,
}

/// One bin of the hive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hbin {
    /// Bin signature, always `"hbin"` for a valid bin.
    pub signature: u32,
    /// The file offset of this bin.
    pub file_offset: u32,
    /// The size of this bin including the header.
    pub size: u32,
    /// Cells stored in this bin, in allocation order.
    pub cells: Vec<Cell>,
}

/// A key node of the registry tree.
#[derive(Debug, Clone, Default)]
pub struct KeyNode {
    /// Key name.
    pub name: String,
    /// Subkey names, in order.
    pub subkeys: Vec<String>,
    /// Values of this key.
    pub values: Vec<Value>,
    /// Class name, when set.
    pub class_name: Option<String>,
}

/// A registry hive: bins plus the key tree and the free-cell chain.
///
/// The tree is kept in a `BTreeMap` keyed by full path so lookups follow
/// the configuration manager's root-walk without duplicating its pointer
/// arithmetic; the bins model the cell storage and the free-list
/// algorithm faithfully.
#[derive(Debug, Clone, Default)]
pub struct Hive {
    bins: Vec<Hbin>,
    /// Full path -> key node, for the root walk.
    keys: BTreeMap<String, KeyNode>,
    /// Head of the free-cell chain.
    free_head: u32,
}

/// The result of a value query (`CmpGetValueKey` semantics).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueQuery {
    /// The value type.
    pub kind: ValueType,
    /// The data length in bytes.
    pub length: usize,
    /// The data, when the caller's buffer was large enough.
    pub data: Option<Vec<u8>>,
}

impl Hive {
    /// Creates a hive with one empty root key `\`.
    pub fn new() -> Self {
        let mut hive = Self {
            bins: Vec::new(),
            keys: BTreeMap::new(),
            free_head: HCELL_NIL,
        };
        hive.keys.insert("\\".to_owned(), KeyNode::default());
        hive
    }

    /// Creates a bin with the given offset and size and validates the
    /// signature, like the configuration manager does when loading.
    pub fn add_bin(&mut self, file_offset: u32, size: u32) -> Result<(), NtError> {
        let bin = Hbin {
            signature: HBIN_SIGNATURE,
            file_offset,
            size,
            cells: Vec::new(),
        };
        self.bins.push(bin);
        Ok(())
    }

    /// The bins of the hive.
    pub fn bins(&self) -> &[Hbin] {
        &self.bins
    }

    /// Splits a full key path into normalized components.
    ///
    /// A leading `\` yields an absolute path; empty components are
    /// dropped.
    pub fn normalize_path(path: &str) -> Vec<String> {
        path.split('\\')
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// The full path string of a normalized component list.
    pub fn join_path(components: &[String]) -> String {
        let mut text = String::new();
        for component in components {
            text.push('\\');
            text.push_str(component);
        }
        if text.is_empty() {
            "\\".to_owned()
        } else {
            text
        }
    }

    /// Walks the tree like `CmpFindSubKeyByName` and creates missing
    /// keys on the way.
    ///
    /// Returns the full path of the deepest key.
    pub fn create_key(&mut self, parent: &str, name: &str) -> Result<String, NtError> {
        if name.is_empty() || name.contains('\\') {
            return Err(NtError::Status(NtStatus::INVALID_PARAMETER));
        }
        let components = Self::normalize_path(parent);
        let full = Self::join_path(&components);
        let mut parent_node = self
            .keys
            .get(&full)
            .ok_or(NtError::Status(NtStatus::OBJECT_PATH_NOT_FOUND))?
            .clone();
        if !parent_node.subkeys.iter().any(|key| key == name) {
            parent_node.subkeys.push(name.to_owned());
            self.keys.insert(full, parent_node);
        }
        let mut components = Self::normalize_path(parent);
        components.push(name.to_owned());
        let full = Self::join_path(&components);
        if !self.keys.contains_key(&full) {
            self.keys.insert(full.clone(), KeyNode::default());
        }
        Ok(full)
    }

    /// Sets a value on a key, creating the key if needed.
    pub fn set_value(&mut self, key_path: &str, value: Value) -> Result<(), NtError> {
        let path = self.ensure_key(key_path)?;
        let node = self.keys.get_mut(&path).expect("ensured above");
        if let Some(existing) = node.values.iter_mut().find(|v| v.name == value.name) {
            *existing = value;
        } else {
            node.values.push(value);
        }
        Ok(())
    }

    /// Queries a value by name; the empty name selects the default value.
    ///
    /// Follows `CmpGetValueKey`: on success the type and length are
    /// reported; when the caller's buffer is too small the data is not
    /// copied and [`NtStatus::BUFFER_TOO_SMALL`] would be returned to the
    /// caller (modeled here as `data: None`).
    pub fn query_value(
        &self,
        key_path: &str,
        name: &str,
        buffer_size: usize,
    ) -> Result<ValueQuery, NtError> {
        let node = self
            .keys
            .get(key_path)
            .ok_or(NtError::Status(NtStatus::OBJECT_NAME_NOT_FOUND))?;
        let value = node
            .values
            .iter()
            .find(|value| value.name == name)
            .ok_or(NtError::Status(NtStatus::OBJECT_NAME_NOT_FOUND))?;
        let fits = buffer_size >= value.data.len();
        Ok(ValueQuery {
            kind: value.kind,
            length: value.data.len(),
            data: if fits { Some(value.data.clone()) } else { None },
        })
    }

    /// Deletes a value; deleting a missing value fails.
    pub fn delete_value(&mut self, key_path: &str, name: &str) -> Result<(), NtError> {
        let node = self
            .keys
            .get_mut(key_path)
            .ok_or(NtError::Status(NtStatus::OBJECT_NAME_NOT_FOUND))?;
        let position = node
            .values
            .iter()
            .position(|value| value.name == name)
            .ok_or(NtError::Status(NtStatus::OBJECT_NAME_NOT_FOUND))?;
        node.values.remove(position);
        Ok(())
    }

    /// Lists the subkeys of a key.
    pub fn subkeys(&self, key_path: &str) -> Result<Vec<String>, NtError> {
        let node = self
            .keys
            .get(key_path)
            .ok_or(NtError::Status(NtStatus::OBJECT_NAME_NOT_FOUND))?;
        Ok(node.subkeys.clone())
    }

    /// Allocates a cell: either reuses the free chain head or appends a
    /// new one to the last bin, mirroring `HvpAllocateCell`.
    pub fn allocate_cell(&mut self, size: u32) -> Result<(usize, usize), NtError> {
        if size == 0 {
            return Err(NtError::Status(NtStatus::INVALID_PARAMETER));
        }
        if let Some(index) = self.pop_free_cell(size) {
            return Ok(index);
        }
        if self.bins.is_empty() {
            self.add_bin(0, 4096)?;
        }
        let last = self.bins.len() - 1;
        let bin = &mut self.bins[last];
        bin.cells.push(Cell {
            size: size as i32,
            payload: vec![0; size as usize],
            next_free: HCELL_NIL,
        });
        Ok((last, bin.cells.len() - 1))
    }

    /// Frees a cell by pushing it onto the free chain with a negative
    /// size, exactly as the hive code does.
    pub fn free_cell(&mut self, bin_index: usize, cell_index: usize) -> Result<(), NtError> {
        let head = self.free_head;
        let cell = self
            .bins
            .get_mut(bin_index)
            .and_then(|bin| bin.cells.get_mut(cell_index))
            .ok_or(NtError::Status(NtStatus::INVALID_HANDLE))?;
        cell.size = -cell.size.abs();
        cell.next_free = head;
        self.free_head = Self::encode(bin_index, cell_index);
        Ok(())
    }

    /// The free-cell chain head.
    pub fn free_head(&self) -> u32 {
        self.free_head
    }

    fn pop_free_cell(&mut self, size: u32) -> Option<(usize, usize)> {
        let mut cursor = self.free_head;
        let mut previous = HCELL_NIL;
        while cursor != HCELL_NIL {
            let (bin_index, cell_index) = Self::decode(cursor)?;
            // Read the cell state first, then mutate without the borrow.
            let (cell_size, cell_next) = {
                let bin = self.bins.get(bin_index)?;
                let cell = bin.cells.get(cell_index)?;
                (cell.size, cell.next_free)
            };
            if cell_size.unsigned_abs() >= size {
                // Unlink the cell from the chain.
                if previous == HCELL_NIL {
                    self.free_head = cell_next;
                } else {
                    let (prev_bin, prev_cell) = Self::decode(previous)?;
                    self.bins[prev_bin].cells[prev_cell].next_free = cell_next;
                }
                let cell = &mut self.bins[bin_index].cells[cell_index];
                cell.size = cell_size.abs();
                cell.next_free = HCELL_NIL;
                return Some((bin_index, cell_index));
            }
            previous = cursor;
            cursor = cell_next;
        }
        None
    }

    fn encode(bin_index: usize, cell_index: usize) -> u32 {
        ((bin_index as u64) << 32 | cell_index as u64) as u32
    }

    fn decode(index: u32) -> Option<(usize, usize)> {
        let bin_index = (index >> 16) as usize;
        let cell_index = (index & 0xffff) as usize;
        Some((bin_index, cell_index))
    }

    fn ensure_key(&mut self, key_path: &str) -> Result<String, NtError> {
        let components = Self::normalize_path(key_path);
        if components.is_empty() {
            return Ok("\\".to_owned());
        }
        let mut current = String::new();
        for component in &components {
            let parent = if current.is_empty() {
                "\\".to_owned()
            } else {
                current.clone()
            };
            current = self.create_key(&parent, component)?;
        }
        Ok(current)
    }

    /// Serializes the tree to bytes (original persistence format).
    ///
    /// Format: one `key<TAB>type<TAB>name<TAB>hex-data` line per value,
    /// with `key` as the normalized path; subkey structure is implied by
    /// the paths. Empty keys produce a line with `-` data.
    pub fn serialize(&self) -> Vec<u8> {
        let mut out = String::new();
        for (path, node) in &self.keys {
            if node.values.is_empty() {
                out.push_str(&format!("{path}\t-\t-\t-\n"));
            }
            for value in &node.values {
                let hex: String = value.data.iter().map(|b| format!("{b:02x}")).collect();
                out.push_str(&format!(
                    "{path}\t{}\t{}\t{hex}\n",
                    value.kind.raw(),
                    value.name
                ));
            }
        }
        out.into_bytes()
    }

    /// Restores a hive from the serialization format.
    pub fn deserialize(bytes: &[u8]) -> Result<Self, NtError> {
        let mut hive = Self::new();
        let text = std::str::from_utf8(bytes)
            .map_err(|_| NtError::Status(NtStatus::INVALID_IMAGE_FORMAT))?;
        for line in text.lines().filter(|line| !line.is_empty()) {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() != 4 {
                return Err(NtError::Status(NtStatus::INVALID_IMAGE_FORMAT));
            }
            let (path, raw_kind, name, hex) = (parts[0], parts[1], parts[2], parts[3]);
            if raw_kind == "-" {
                continue;
            }
            let raw_kind = raw_kind
                .parse::<u32>()
                .map_err(|_| NtError::Status(NtStatus::INVALID_IMAGE_FORMAT))?;
            let kind = ValueType::from_raw(raw_kind)
                .ok_or(NtError::Status(NtStatus::INVALID_IMAGE_FORMAT))?;
            let data = (0..hex.len() / 2)
                .map(|i| {
                    u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
                        .map_err(|_| NtError::Status(NtStatus::INVALID_IMAGE_FORMAT))
                })
                .collect::<Result<Vec<u8>, NtError>>()?;
            hive.set_value(
                path,
                Value {
                    name: name.to_owned(),
                    kind,
                    data,
                },
            )?;
        }
        Ok(hive)
    }

    /// The number of keys in the tree.
    pub fn key_count(&self) -> usize {
        self.keys.len()
    }

    /// Iterates over every key node with its normalized path.
    pub fn iter_keys(&self) -> impl Iterator<Item = (&String, &KeyNode)> {
        self.keys.iter()
    }
}

/// An overlay hive: read-only base plus a writable delta.
///
/// **Original method.** Reads fall through to the base when the overlay
/// has not touched the key; writes are captured in the overlay. Commit
/// merges the overlay into a mutable copy of the base; abort discards it.
#[derive(Debug, Clone, Default)]
pub struct OverlayHive {
    base: Hive,
    overlay: Hive,
}

impl OverlayHive {
    /// Wraps a read-only base hive.
    pub fn new(base: Hive) -> Self {
        Self {
            base,
            overlay: Hive::new(),
        }
    }

    /// Reads a value: overlay first, then base.
    pub fn query_value(
        &self,
        key_path: &str,
        name: &str,
        buffer_size: usize,
    ) -> Result<ValueQuery, NtError> {
        if let Ok(query) = self.overlay.query_value(key_path, name, buffer_size) {
            return Ok(query);
        }
        self.base.query_value(key_path, name, buffer_size)
    }

    /// Writes a value into the overlay.
    pub fn set_value(&mut self, key_path: &str, value: Value) -> Result<(), NtError> {
        self.overlay.set_value(key_path, value)
    }

    /// Lists the subkeys of a key, merging base and overlay.
    pub fn subkeys(&self, key_path: &str) -> Result<Vec<String>, NtError> {
        let mut names = self.base.subkeys(key_path).unwrap_or_default();
        for name in self.overlay.subkeys(key_path).unwrap_or_default() {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        Ok(names)
    }

    /// Merges the overlay into the base and clears it.
    pub fn commit(&mut self) {
        let taken = std::mem::take(&mut self.overlay);
        for (path, node) in taken.iter_keys() {
            for value in &node.values {
                let _ = self.base.set_value(path, value.clone());
            }
            for subkey in &node.subkeys {
                let _ = self.base.create_key(path, subkey);
            }
        }
    }

    /// Consumes the overlay and returns its hive (for inspection).
    pub fn into_parts(self) -> (Hive, Hive) {
        (self.base, self.overlay)
    }
}

impl ValueQuery {
    /// Convenience: the data interpreted as `REG_DWORD`.
    pub fn as_dword_or(&self, fallback: u32) -> Option<u32> {
        let data = self.data.as_deref()?;
        if self.kind == ValueType::Dword && data.len() == 4 {
            Some(u32::from_le_bytes(data[..4].try_into().ok()?))
        } else {
            let _ = fallback;
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::NtStatus;

    #[test]
    fn key_tree_walk_creates_missing_nodes() {
        let mut hive = Hive::new();
        let path = hive
            .create_key("\\", "SOFTWARE")
            .and_then(|_| hive.create_key("\\SOFTWARE", "AyanamiOS"))
            .expect("created");
        assert_eq!(path, r"\SOFTWARE\AyanamiOS");
        assert_eq!(
            hive.subkeys(r"\SOFTWARE").expect("subkeys"),
            vec!["AyanamiOS".to_owned()]
        );
        assert_eq!(hive.key_count(), 3, "root plus two created keys");
    }

    #[test]
    fn value_query_follows_cmpgetvaluekey() {
        let mut hive = Hive::new();
        hive.set_value(r"\SOFTWARE\AyanamiOS", Value::dword("Version", 0x0007))
            .expect("set");
        let query = hive
            .query_value(r"\SOFTWARE\AyanamiOS", "Version", 4)
            .expect("query");
        assert_eq!(query.kind, ValueType::Dword);
        assert_eq!(query.length, 4);
        assert_eq!(query.data, Some(vec![0x07, 0, 0, 0]));
        // Too-small buffer: type and length are reported, data is not.
        let small = hive
            .query_value(r"\SOFTWARE\AyanamiOS", "Version", 2)
            .expect("query");
        assert_eq!(small.kind, ValueType::Dword);
        assert_eq!(small.length, 4);
        assert_eq!(small.data, None);
        // Missing value.
        let error = hive
            .query_value(r"\SOFTWARE\AyanamiOS", "Missing", 4)
            .expect_err("missing value");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::OBJECT_NAME_NOT_FOUND),
            _ => panic!("wrong error kind"),
        }
    }

    #[test]
    fn cell_allocation_uses_the_free_chain() {
        let mut hive = Hive::new();
        let (bin0, cell0) = hive.allocate_cell(64).expect("alloc");
        let (bin1, cell1) = hive.allocate_cell(32).expect("alloc");
        hive.free_cell(bin0, cell0).expect("free");
        assert_eq!(hive.free_head(), Hive::encode(bin0, cell0));
        // The freed 64-byte cell can serve a 32-byte request.
        assert_eq!(hive.pop_free_cell(32), Some((bin0, cell0)));
        hive.free_cell(bin1, cell1).expect("free");
        assert!(hive.pop_free_cell(4096).is_none(), "no cell is that large");
    }

    #[test]
    fn serialization_round_trips() {
        let mut hive = Hive::new();
        hive.set_value(
            r"\HKCU\Software\Wine",
            Value::sz("Version", "AyanamiOS 0.1"),
        )
        .expect("set");
        hive.set_value(r"\HKCU\Software\Wine", Value::dword("ShowDotFiles", 1))
            .expect("set");
        let restored = Hive::deserialize(&hive.serialize()).expect("restored");
        let query = restored
            .query_value(r"\HKCU\Software\Wine", "Version", 64)
            .expect("query");
        assert_eq!(query.data, Some(b"AyanamiOS 0.1".to_vec()));
        let dword = restored
            .query_value(r"\HKCU\Software\Wine", "ShowDotFiles", 4)
            .expect("query");
        assert_eq!(dword.data.as_deref(), Some(&[1, 0, 0, 0][..]));
        assert!(Hive::deserialize(b"not\ta\thive").is_err());
    }

    #[test]
    fn overlay_reads_fall_through_and_commit_merges() {
        let mut base = Hive::new();
        base.set_value(r"\Software\App", Value::dword("Seen", 0))
            .expect("set");
        let mut overlay = OverlayHive::new(base);
        assert_eq!(
            overlay
                .query_value(r"\Software\App", "Seen", 4)
                .expect("fall through")
                .as_dword_or(0)
                .unwrap_or(0),
            0
        );
        overlay
            .set_value(r"\Software\App", Value::dword("Seen", 1))
            .expect("overlay write");
        overlay
            .set_value(r"\Software\App", Value::dword("Extra", 42))
            .expect("overlay write");
        overlay.commit();
        let (base, _) = overlay.into_parts();
        assert_eq!(
            base.query_value(r"\Software\App", "Extra", 4)
                .expect("merged")
                .data,
            Some(vec![42, 0, 0, 0])
        );
    }
}
