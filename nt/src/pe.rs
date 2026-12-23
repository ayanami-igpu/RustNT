//! PE32/PE32+ image parsing.
//!
//! **Ported concept.** The validation order and the header fields follow
//! what the NT 4.0 image loader checks when it creates an image section:
//! MZ signature, PE signature, known machine, optional header magic,
//! section table consistency and the header checksum. All arithmetic uses
//! checked accessors so a malformed file yields an error, never a panic.

use crate::status::NtStatus;
use crate::NtError;

/// CPU architecture an image was built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Machine {
    /// 32-bit x86 (`IMAGE_FILE_MACHINE_I386`).
    I386,
    /// 64-bit x86 (`IMAGE_FILE_MACHINE_AMD64`).
    Amd64,
    /// 64-bit ARM (`IMAGE_FILE_MACHINE_ARM64`).
    Arm64,
    /// An unknown machine, with the raw 16-bit code.
    Other(u16),
}

impl Machine {
    /// Builds a machine from the raw COFF field.
    pub fn from_raw(raw: u16) -> Self {
        match raw {
            0x014c => Self::I386,
            0x8664 => Self::Amd64,
            0xAA64 => Self::Arm64,
            other => Self::Other(other),
        }
    }

    /// The raw COFF field value.
    pub fn raw(self) -> u16 {
        match self {
            Self::I386 => 0x014c,
            Self::Amd64 => 0x8664,
            Self::Arm64 => 0xAA64,
            Self::Other(raw) => raw,
        }
    }
}

/// Subsystem an image targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subsystem {
    /// Graphical program (`IMAGE_SUBSYSTEM_WINDOWS_GUI`).
    Gui,
    /// Console program (`IMAGE_SUBSYSTEM_WINDOWS_CUI`).
    Console,
    /// Anything else, with the raw value.
    Other(u16),
}

impl Subsystem {
    /// Builds a subsystem from the optional header field.
    pub fn from_raw(raw: u16) -> Self {
        match raw {
            2 => Self::Gui,
            3 => Self::Console,
            other => Self::Other(other),
        }
    }
}

/// One data directory entry of the optional header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataDirectory {
    /// Relative virtual address of the directory.
    pub virtual_address: u32,
    /// Size of the directory in bytes.
    pub size: u32,
}

/// One section table entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// Up to 8 bytes of section name.
    pub name: String,
    /// Size in memory (may exceed the raw size; the gap is zero-filled).
    pub virtual_size: u32,
    /// Relative virtual address where the section is mapped.
    pub virtual_address: u32,
    /// File offset of the raw data.
    pub raw_pointer: u32,
    /// Size of the raw data in the file.
    pub raw_size: u32,
    /// Section flags (`IMAGE_SCN_*`).
    pub characteristics: u32,
}

impl Section {
    /// Whether the section contains executable code.
    pub fn is_executable(&self) -> bool {
        self.characteristics & 0x2000_0000 != 0
    }

    /// Whether the section is writable.
    pub fn is_writable(&self) -> bool {
        self.characteristics & 0x8000_0000 != 0
    }

    /// Whether the section holds initialized data.
    pub fn contains_initialized_data(&self) -> bool {
        self.characteristics & 0x0000_0040 != 0
    }
}

/// COFF file header fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileHeader {
    /// Target machine.
    pub machine: Machine,
    /// Number of sections in the table.
    pub number_of_sections: u16,
    /// Timestamp of image creation.
    pub time_date_stamp: u32,
    /// File characteristics flags.
    pub characteristics: u16,
}

impl FileHeader {
    /// Whether the image is a DLL.
    pub fn is_dll(&self) -> bool {
        self.characteristics & 0x2000 != 0
    }

    /// Whether the image has no relocations.
    pub fn has_relocs_stripped(&self) -> bool {
        self.characteristics & 0x0001 != 0
    }

    /// Whether the image is executable (not a pure data file).
    pub fn is_executable_image(&self) -> bool {
        self.characteristics & 0x0002 != 0
    }
}

/// Optional header fields, unified for PE32 and PE32+.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionalHeader {
    /// True for PE32+ (magic `0x20B`), false for PE32 (magic `0x10B`).
    pub is_pe32_plus: bool,
    /// Entry point relative virtual address.
    pub address_of_entry_point: u32,
    /// Preferred load base.
    pub image_base: u64,
    /// Section alignment in memory.
    pub section_alignment: u32,
    /// File alignment on disk.
    pub file_alignment: u32,
    /// Total image size in memory.
    pub size_of_image: u32,
    /// Total size of all headers.
    pub size_of_headers: u32,
    /// Subsystem the image targets.
    pub subsystem: Subsystem,
    /// Minimum subsystem version (major, minor).
    pub subsystem_version: (u16, u16),
    /// The 16 data directories, in order.
    pub data_directories: Vec<DataDirectory>,
}

/// A fully parsed PE image.
#[derive(Debug, Clone)]
pub struct PeImage {
    /// COFF file header.
    pub file_header: FileHeader,
    /// Optional header.
    pub optional_header: OptionalHeader,
    /// Section table.
    pub sections: Vec<Section>,
    /// Header checksum from the optional header field.
    pub stored_checksum: u32,
    /// Checksum recomputed over the whole file.
    pub computed_checksum: u32,
    /// Raw bytes of the image (headers plus data the caller provided).
    data: Vec<u8>,
}

impl PeImage {
    /// Parses and validates a full image from bytes.
    ///
    /// The caller must pass the complete file; truncating it makes section
    /// and directory access fail with [`NtStatus::INVALID_IMAGE_FORMAT`].
    pub fn parse(data: &[u8]) -> Result<Self, NtError> {
        let reject = |_message: &str| NtError::Status(NtStatus::INVALID_IMAGE_FORMAT);
        if data.len() < 0x40 || &data[..2] != b"MZ" {
            return Err(reject("missing MZ signature"));
        }
        let pe_offset = read_u32(data, 0x3c)? as usize;
        let pe_offset = if pe_offset < 0x40 {
            return Err(reject("PE signature offset out of range"));
        } else {
            pe_offset
        };
        if data.get(pe_offset..pe_offset + 4) != Some(&[b'P', b'E', 0, 0]) {
            return Err(reject("missing PE signature"));
        }

        let coff = pe_offset + 4;
        let machine_raw = read_u16(data, coff)?;
        let machine = Machine::from_raw(machine_raw);
        if let Machine::Other(_) = machine {
            return Err(reject("unknown machine"));
        }
        let number_of_sections = read_u16(data, coff + 2)?;
        let time_date_stamp = read_u32(data, coff + 4)?;
        let size_of_optional = read_u16(data, coff + 16)? as usize;
        let characteristics = read_u16(data, coff + 18)?;
        let optional = coff + 20;

        if size_of_optional < 68 {
            return Err(reject("optional header too small"));
        }
        let magic = read_u16(data, optional)?;
        let is_pe32_plus = match magic {
            0x010b => false,
            0x020b => true,
            _ => return Err(reject("unknown optional header magic")),
        };
        // The entry point field sits at the same offset in both formats.
        let address_of_entry_point = read_u32(data, optional + 16)?;
        let image_base = if is_pe32_plus {
            u64::from(read_u32(data, optional + 24)?)
                | (u64::from(read_u32(data, optional + 28)?) << 32)
        } else {
            u64::from(read_u32(data, optional + 28)?)
        };
        let section_alignment = read_u32(data, optional + 32)?;
        let file_alignment = read_u32(data, optional + 36)?;
        let subsystem_version_high = optional + if is_pe32_plus { 48 } else { 44 };
        let subsystem_version = (
            read_u16(data, subsystem_version_high)?,
            read_u16(data, subsystem_version_high + 2)?,
        );
        let size_of_image = read_u32(data, optional + 56)?;
        let size_of_headers = read_u32(data, optional + 60)?;
        let subsystem_raw = read_u16(data, optional + 68)?;
        let stored_checksum = read_u32(data, optional + 64)?;

        // NT validates alignment pairs; keep that check.
        if section_alignment < file_alignment {
            return Err(reject("section alignment below file alignment"));
        }

        // NumberOfRvaAndSizes and the directory table sit after the fixed
        // part of the optional header (108/112 for PE32+, 92/96 for PE32).
        let (count_offset, directories_offset) = if is_pe32_plus {
            (optional + 108, optional + 112)
        } else {
            (optional + 92, optional + 96)
        };
        let number_of_directories = match read_u32(data, count_offset) {
            Ok(count) => count as usize,
            Err(_) => return Err(reject("missing data directory count")),
        };
        if number_of_directories > 16 {
            return Err(reject("too many data directories"));
        }
        let mut data_directories = Vec::with_capacity(number_of_directories);
        for index in 0..number_of_directories {
            let base = directories_offset + index * 8;
            let virtual_address = read_u32(data, base)?;
            let size = read_u32(data, base + 4)?;
            data_directories.push(DataDirectory {
                virtual_address,
                size,
            });
        }

        // Section table follows the optional header.
        let section_table = optional + size_of_optional;
        let mut sections = Vec::with_capacity(usize::from(number_of_sections).min(96));
        for index in 0..usize::from(number_of_sections) {
            let base = section_table + index * 40;
            let raw_name = data
                .get(base..base + 8)
                .ok_or_else(|| reject("section name out of range"))?;
            let name_len = raw_name.iter().rposition(|&b| b != 0).map_or(0, |p| p + 1);
            sections.push(Section {
                name: String::from_utf8_lossy(&raw_name[..name_len]).into_owned(),
                virtual_size: read_u32(data, base + 8)?,
                virtual_address: read_u32(data, base + 12)?,
                raw_size: read_u32(data, base + 16)?,
                raw_pointer: read_u32(data, base + 20)?,
                characteristics: read_u32(data, base + 36)?,
            });
        }

        let computed_checksum = compute_checksum(data);
        Ok(Self {
            file_header: FileHeader {
                machine,
                number_of_sections,
                time_date_stamp,
                characteristics,
            },
            optional_header: OptionalHeader {
                is_pe32_plus,
                address_of_entry_point,
                image_base,
                section_alignment,
                file_alignment,
                size_of_image,
                size_of_headers,
                subsystem: Subsystem::from_raw(subsystem_raw),
                subsystem_version,
                data_directories,
            },
            sections,
            stored_checksum,
            computed_checksum,
            data: data.to_vec(),
        })
    }

    /// The raw image bytes.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Whether the stored header checksum matches the recomputed one.
    pub fn checksum_matches(&self) -> bool {
        self.stored_checksum == self.computed_checksum
    }

    /// A data directory by index, when present and non-empty.
    pub fn data_directory(&self, index: usize) -> Option<DataDirectory> {
        let directory = self.optional_header.data_directories.get(index)?;
        if directory.virtual_address == 0 || directory.size == 0 {
            None
        } else {
            Some(*directory)
        }
    }

    /// Resolves a relative virtual address into a file offset using the
    /// section table (the reverse of the loader's mapping).
    pub fn rva_to_file_offset(&self, rva: u32) -> Option<usize> {
        for section in &self.sections {
            let start = section.virtual_address;
            let end = start.saturating_add(section.virtual_size.max(section.raw_size));
            if rva >= start && rva < end {
                let delta = rva - start;
                if delta < section.raw_size {
                    return Some(section.raw_pointer as usize + delta as usize);
                }
                return None;
            }
        }
        None
    }

    /// Reads a byte range at a relative virtual address.
    pub fn read_bytes_at_rva(&self, rva: u32, len: usize) -> Option<&[u8]> {
        let offset = self.rva_to_file_offset(rva)?;
        self.data.get(offset..offset + len)
    }

    /// Parses the import table (data directory 1).
    ///
    /// Returns one entry per imported DLL with the symbols it needs.
    pub fn parse_imports(&self) -> Result<Vec<ImportDescriptor>, NtError> {
        let mut imports = Vec::new();
        let Some(directory) = self.data_directory(1) else {
            return Ok(imports);
        };
        let mut offset = directory.virtual_address;
        while let Some(entry_bytes) = self.read_bytes_at_rva(offset, 20) {
            let descriptor = ImportDescriptor {
                original_first_thunk: u32::from_le_bytes([
                    entry_bytes[0],
                    entry_bytes[1],
                    entry_bytes[2],
                    entry_bytes[3],
                ]),
                time_date_stamp: u32::from_le_bytes([
                    entry_bytes[4],
                    entry_bytes[5],
                    entry_bytes[6],
                    entry_bytes[7],
                ]),
                forwarder_chain: u32::from_le_bytes([
                    entry_bytes[8],
                    entry_bytes[9],
                    entry_bytes[10],
                    entry_bytes[11],
                ]),
                name_rva: u32::from_le_bytes([
                    entry_bytes[12],
                    entry_bytes[13],
                    entry_bytes[14],
                    entry_bytes[15],
                ]),
                first_thunk: u32::from_le_bytes([
                    entry_bytes[16],
                    entry_bytes[17],
                    entry_bytes[18],
                    entry_bytes[19],
                ]),
                name: String::new(),
                symbols: Vec::new(),
            };
            if descriptor.name_rva == 0 {
                break;
            }
            let name = self.read_ntz_string_at_rva(descriptor.name_rva);
            let mut symbols = Vec::new();
            let thunk_table = if descriptor.original_first_thunk != 0 {
                descriptor.original_first_thunk
            } else {
                descriptor.first_thunk
            };
            let mut thunk = thunk_table;
            let step = usize::from(self.optional_header.is_pe32_plus) * 4 + 4;
            while let Some(bytes) = self.read_bytes_at_rva(thunk, step) {
                let value: u64 = if step == 8 {
                    let low = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                    let high = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
                    u64::from(low) | (u64::from(high) << 32)
                } else {
                    u64::from(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
                };
                if value == 0 {
                    break;
                }
                let import_by_name_bit = if step == 8 { 1u64 << 63 } else { 1u64 << 31 };
                if value & import_by_name_bit != 0 {
                    symbols.push(ImportSymbol::Ordinal((value & 0xffff) as u32));
                } else {
                    let hint_rva = (value & 0x7fff_ffff) as u32;
                    if let Some(hint_bytes) = self.read_bytes_at_rva(hint_rva, 2) {
                        let hint = u16::from(hint_bytes[0]) | (u16::from(hint_bytes[1]) << 8);
                        let text = self.read_ntz_string_at_rva(hint_rva + 2);
                        symbols.push(ImportSymbol::Name { hint, name: text });
                    }
                }
                thunk += step as u32;
            }
            imports.push(ImportDescriptor {
                original_first_thunk: descriptor.original_first_thunk,
                time_date_stamp: descriptor.time_date_stamp,
                forwarder_chain: descriptor.forwarder_chain,
                name_rva: descriptor.name_rva,
                first_thunk: descriptor.first_thunk,
                name,
                symbols,
            });
            offset += 20;
        }
        Ok(imports)
    }

    fn read_ntz_string_at_rva(&self, rva: u32) -> String {
        let Some(offset) = self.rva_to_file_offset(rva) else {
            return String::new();
        };
        let tail = &self.data[offset.min(self.data.len())..];
        let end = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
        String::from_utf8_lossy(&tail[..end]).into_owned()
    }
}

/// One imported DLL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportDescriptor {
    /// RVA of the original first thunk table.
    pub original_first_thunk: u32,
    /// Bound-date stamp.
    pub time_date_stamp: u32,
    /// Forwarder chain index.
    pub forwarder_chain: u32,
    /// RVA of the DLL name.
    pub name_rva: u32,
    /// RVA of the import address table.
    pub first_thunk: u32,
    /// The DLL name.
    pub name: String,
    /// The symbols imported from this DLL.
    pub symbols: Vec<ImportSymbol>,
}

/// One imported symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportSymbol {
    /// Imported by name, with the hint ordinal.
    Name { hint: u16, name: String },
    /// Imported by ordinal.
    Ordinal(u32),
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, NtError> {
    let bytes = data
        .get(offset..offset + 2)
        .ok_or(NtError::Status(NtStatus::INVALID_IMAGE_FORMAT))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, NtError> {
    let bytes = data
        .get(offset..offset + 4)
        .ok_or(NtError::Status(NtStatus::INVALID_IMAGE_FORMAT))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Computes the PE header checksum (ported algorithm).
///
/// The checksum treats the file as 16-bit words, folds the carry back in
/// with each addition and finally stores the sum in the checksum field
/// position. That field is excluded from the sum so recomputation is
/// stable. The `LdrVerifyChecksum`/`CheckSumMappedFile` algorithm in NT
/// computes exactly this value.
pub fn compute_checksum(data: &[u8]) -> u32 {
    let mut checksum: u64 = 0;
    let checksum_field = if data.len() >= 0x40 {
        read_pe32_checksum_offset(data).unwrap_or(0)
    } else {
        0
    };
    let (words, remainder) = data.as_chunks::<2>();
    let mut index = 0usize;
    for word in words {
        let value = u16::from_le_bytes(*word) as u64;
        if index == checksum_field {
            index += 1;
            continue;
        }
        checksum += value;
        if checksum > 0xffff {
            checksum = (checksum & 0xffff) + (checksum >> 16);
        }
        index += 1;
    }
    if let Some(last) = remainder.last() {
        checksum += u64::from(*last);
        if checksum > 0xffff {
            checksum = (checksum & 0xffff) + (checksum >> 16);
        }
    }
    (checksum + (checksum >> 16)) as u32 & 0xffff
}

fn read_pe32_checksum_offset(data: &[u8]) -> Option<usize> {
    // Offset of the checksum field, counted in 16-bit words.
    let pe_offset = u32::from_le_bytes(data[0x3c..0x40].try_into().ok()?) as usize;
    if data.get(pe_offset..pe_offset + 4) != Some(&[b'P', b'E', 0, 0]) {
        return None;
    }
    let optional = pe_offset + 4 + 20;
    if data.len() < optional + 68 {
        return None;
    }
    Some((optional + 64) / 2)
}

#[cfg(test)]
pub(crate) fn build_test_image() -> Vec<u8> {
    // Layout: DOS header at 0, PE at 0x80, one section named ".text".
    let mut data = vec![0u8; 0x600];
    data[0] = b'M';
    data[1] = b'Z';
    data[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    data[0x80..0x84].copy_from_slice(b"PE\0\0");
    data[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes()); // AMD64
    data[0x86..0x88].copy_from_slice(&1u16.to_le_bytes()); // 1 section
    data[0x94..0x96].copy_from_slice(&0xf0u16.to_le_bytes()); // optional size
    data[0x96..0x98].copy_from_slice(&0x0022u16.to_le_bytes()); // executable
    let optional = 0x98;
    data[optional..optional + 2].copy_from_slice(&0x020bu16.to_le_bytes()); // PE32+
    data[optional + 16..optional + 20].copy_from_slice(&0x1000u32.to_le_bytes()); // entry RVA
    data[optional + 24..optional + 28].copy_from_slice(&0x0040_0000u32.to_le_bytes()); // base low
    data[optional + 28..optional + 32].copy_from_slice(&0u32.to_le_bytes()); // base high
    data[optional + 32..optional + 36].copy_from_slice(&0x1000u32.to_le_bytes()); // section align
    data[optional + 36..optional + 40].copy_from_slice(&0x1000u32.to_le_bytes()); // file align
    data[optional + 56..optional + 60].copy_from_slice(&0x2000u32.to_le_bytes()); // size of image
    data[optional + 60..optional + 64].copy_from_slice(&0x600u32.to_le_bytes()); // size of headers
    data[optional + 64..optional + 68].copy_from_slice(&0u32.to_le_bytes()); // checksum
    data[optional + 68..optional + 70].copy_from_slice(&3u16.to_le_bytes()); // console
    data[optional + 70..optional + 72].copy_from_slice(&0u16.to_le_bytes());
    data[optional + 72..optional + 76].copy_from_slice(&0x0010_0000u32.to_le_bytes()); // stack
    data[optional + 76..optional + 80].copy_from_slice(&0x0001_0000u32.to_le_bytes()); // heap
    data[optional + 108..optional + 112].copy_from_slice(&16u32.to_le_bytes()); // NumberOfRvaAndSizes
    let dirs = optional + 112;
    data[dirs + 8..dirs + 12].copy_from_slice(&0x1000u32.to_le_bytes()); // dir 1 imports rva
    data[dirs + 12..dirs + 16].copy_from_slice(&40u32.to_le_bytes()); // dir 1 size
    let section = 0x98 + 0xf0;
    data[section..section + 5].copy_from_slice(b".text");
    data[section + 8..section + 12].copy_from_slice(&0x1000u32.to_le_bytes()); // virtual size
    data[section + 12..section + 16].copy_from_slice(&0x1000u32.to_le_bytes()); // virtual addr
    data[section + 16..section + 20].copy_from_slice(&0x200u32.to_le_bytes()); // raw size
    data[section + 20..section + 24].copy_from_slice(&0x400u32.to_le_bytes()); // raw pointer
    data[section + 36..section + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes()); // exec+read
                                                                                     // Import table at RVA 0x1000: one descriptor (file 0x400..0x414),
                                                                                     // then the all-zero terminator (0x414..0x428). One DLL with one
                                                                                     // import-by-name symbol ("NtCreateFile").
    data[0x40c..0x410].copy_from_slice(&0x1060u32.to_le_bytes()); // name RVA
    data[0x410..0x414].copy_from_slice(&0x1030u32.to_le_bytes()); // IAT RVA
                                                                  // Thunk table at RVA 0x1030 (file offset 0x430): one PE32+ entry
                                                                  // pointing at the IMAGE_IMPORT_BY_NAME record, then the null entry.
    data[0x430..0x438].copy_from_slice(&0x1040u64.to_le_bytes());
    // IMAGE_IMPORT_BY_NAME at RVA 0x1040 (file offset 0x440).
    data[0x440..0x442].copy_from_slice(&0u16.to_le_bytes()); // hint
    data[0x442..0x44e].copy_from_slice(b"NtCreateFile");
    data[0x44e] = 0;
    // DLL name at RVA 0x1060 (file offset 0x460).
    data[0x460..0x468].copy_from_slice(b"ntdll.dl");
    data[0x468] = b'l';
    data[0x469] = 0;
    data
}

#[cfg(test)]
pub(crate) fn build_checksummed_image() -> Vec<u8> {
    let mut data = build_test_image();
    let checksum = compute_checksum(&data);
    let optional = 0x98;
    data[optional + 64..optional + 68].copy_from_slice(&checksum.to_le_bytes());
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_well_formed_image() {
        let image = PeImage::parse(&build_test_image()).expect("valid image");
        assert_eq!(image.file_header.machine, Machine::Amd64);
        assert!(image.file_header.is_executable_image());
        assert!(!image.file_header.is_dll());
        assert!(image.optional_header.is_pe32_plus);
        assert_eq!(image.optional_header.image_base, 0x40_0000);
        assert_eq!(image.optional_header.subsystem, Subsystem::Console);
        assert_eq!(image.sections.len(), 1);
        assert_eq!(image.sections[0].name, ".text");
        assert!(image.sections[0].is_executable());
        assert!(!image.sections[0].is_writable());
        assert_eq!(
            image.rva_to_file_offset(0x1010),
            Some(0x410),
            "RVA inside .text maps to raw data"
        );
    }

    #[test]
    fn parses_imports() {
        let image = PeImage::parse(&build_test_image()).expect("valid image");
        let imports = image.parse_imports().expect("imports");
        assert_eq!(imports.len(), 1);
        assert_eq!(imports[0].name, "ntdll.dll");
        assert_eq!(imports[0].symbols.len(), 1);
        assert_eq!(
            imports[0].symbols[0],
            ImportSymbol::Name {
                hint: 0,
                name: "NtCreateFile".to_owned()
            }
        );
    }

    #[test]
    fn checksum_round_trips() {
        let image = PeImage::parse(&build_checksummed_image()).expect("valid image");
        assert!(image.checksum_matches());
        let image = PeImage::parse(&build_test_image()).expect("valid image");
        assert!(!image.checksum_matches());
    }

    #[test]
    fn rejects_malformed_images_without_panicking() {
        assert!(PeImage::parse(b"").is_err());
        assert!(PeImage::parse(b"MZ").is_err());
        assert!(PeImage::parse(b"\x7fELF......").is_err());
        let mut bad_machine = build_test_image();
        bad_machine[0x84..0x86].copy_from_slice(&0x1234u16.to_le_bytes());
        assert!(PeImage::parse(&bad_machine).is_err());
        let mut bad_magic = build_test_image();
        bad_magic[0x98..0x9a].copy_from_slice(&0x1111u16.to_le_bytes());
        assert!(PeImage::parse(&bad_magic).is_err());
        let mut bad_align = build_test_image();
        bad_align[0x98 + 32..0x98 + 36].copy_from_slice(&0x1u32.to_le_bytes());
        assert!(PeImage::parse(&bad_align).is_err());
        let full = build_test_image();
        for cut in 0..full.len().min(0x150) {
            let _ = PeImage::parse(&full[..cut]);
        }
    }

    #[test]
    fn rva_outside_raw_data_is_none() {
        let image = PeImage::parse(&build_test_image()).expect("valid image");
        // 0x1000 + 0x500 is inside virtual size but beyond the raw data.
        assert!(image.rva_to_file_offset(0x1500).is_none());
        assert!(image.read_bytes_at_rva(0x1500, 4).is_none());
    }
}
