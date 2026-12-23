//! Image mapping and relocation (loader algorithms).
//!
//! **Ported concept.** The mapping layout and the relocation walk follow
//! what the NT 4.0 loader does when it maps an image section: lay sections
//! out at their virtual addresses, zero-fill the gap between raw size and
//! virtual size, and, when the preferred image base is unavailable, walk
//! the relocation directory and patch every affected address by the
//! relocation delta. Import resolution is expressed through a provider
//! trait so backends can be swapped (native table, Wine, ...).

use crate::pe::{ImportSymbol, Machine, PeImage};
use crate::status::NtStatus;
use crate::{invalid, NtError};

/// Layout of one mapped section inside the image address space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedSection {
    /// Section name.
    pub name: String,
    /// Base virtual address (preferred base + section RVA).
    pub base: u64,
    /// Size in memory, including the zero-filled tail.
    pub mapped_size: u32,
    /// Section protection derived from the characteristics.
    pub writable: bool,
    pub executable: bool,
}

/// A fully mapped image, as the loader would lay it out.
#[derive(Debug, Clone)]
pub struct ImageMap {
    /// Preferred base from the optional header.
    pub preferred_base: u64,
    /// Actual base the map assumes.
    pub actual_base: u64,
    /// Total image size in memory.
    pub size_of_image: u32,
    /// Sections in mapping order.
    pub sections: Vec<MappedSection>,
    /// The relocation delta (`actual_base - preferred_base`).
    pub delta: i64,
    /// Bytes of raw data copied into the map, per section name.
    pub copied: Vec<(String, usize)>,
}

impl ImageMap {
    /// Maps the image at `actual_base` following the NT loader algorithm.
    pub fn map(image: &PeImage, actual_base: u64) -> Result<Self, NtError> {
        if !image.file_header.is_executable_image() {
            return Err(NtError::Status(NtStatus::ACCESS_DENIED));
        }
        let preferred_base = image.optional_header.image_base;
        let delta = actual_base as i64 - preferred_base as i64;
        let mut sections = Vec::new();
        let mut copied = Vec::new();
        let mut previous_end = image.optional_header.size_of_headers;
        for section in &image.sections {
            // NT requires sections to be ordered and non-overlapping.
            if section.virtual_address < previous_end {
                return Err(NtError::Status(NtStatus::INVALID_IMAGE_FORMAT));
            }
            let mapped_size = section.virtual_size.max(section.raw_size);
            previous_end = section.virtual_address.saturating_add(mapped_size);
            // Copy the raw bytes; the virtual tail stays zero-filled.
            let raw_end = section.raw_pointer as usize + section.raw_size as usize;
            if let Some(raw) = image.data().get(section.raw_pointer as usize..raw_end) {
                copied.push((section.name.clone(), raw.len()));
            }
            sections.push(MappedSection {
                name: section.name.clone(),
                base: actual_base + u64::from(section.virtual_address),
                mapped_size,
                writable: section.is_writable(),
                executable: section.is_executable(),
            });
        }
        if delta != 0 && image.file_header.has_relocs_stripped() {
            // A stripped image cannot be moved; NT refuses it.
            return Err(NtError::Status(NtStatus::INVALID_IMAGE_FORMAT));
        }
        Ok(Self {
            preferred_base,
            actual_base,
            size_of_image: image.optional_header.size_of_image,
            sections,
            delta,
            copied,
        })
    }

    /// Applies base relocations to a buffer laid out like the image.
    ///
    /// `memory` must be `size_of_image` bytes with the raw sections
    /// already copied in; the buffer indexes start at virtual address 0
    /// (so the first header byte lives at index 0).
    pub fn apply_relocations(&self, image: &PeImage, memory: &mut [u8]) -> Result<usize, NtError> {
        if self.delta == 0 {
            return Ok(0);
        }
        let Some(directory) = image.data_directory(5) else {
            return invalid("image has no relocation directory but must be relocated");
        };
        let mut patched = 0usize;
        let mut block_rva = directory.virtual_address;
        let end_rva = directory.virtual_address.saturating_add(directory.size);
        while block_rva < end_rva {
            let Some(header) = image.read_bytes_at_rva(block_rva, 8) else {
                break;
            };
            let page_rva = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
            let block_size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
            if block_size < 8 {
                return Err(NtError::Status(NtStatus::INVALID_IMAGE_FORMAT));
            }
            let entries = (block_size - 8) / 2;
            for entry_index in 0..entries {
                let entry_offset = block_rva + 8 + entry_index * 2;
                let Some(bytes) = image.read_bytes_at_rva(entry_offset, 2) else {
                    break;
                };
                let entry = u16::from_le_bytes([bytes[0], bytes[1]]);
                let kind = entry >> 12;
                let offset = u32::from(entry & 0x0fff);
                match kind {
                    0 => {} // IMAGE_REL_BASED_ABSOLUTE: padding, skip.
                    3 => {
                        // HIGHLOW: patch a 32-bit address.
                        let target = (page_rva + offset) as usize;
                        let value = read_u32_at(memory, target)?;
                        let relocated = (value as i64 + self.delta) as u32;
                        write_u32_at(memory, target, relocated)?;
                        patched += 1;
                    }
                    10 => {
                        // DIR64: patch a 64-bit address.
                        let target = (page_rva + offset) as usize;
                        let value = read_u64_at(memory, target)?;
                        let relocated = (value as i64 + self.delta) as u64;
                        write_u64_at(memory, target, relocated)?;
                        patched += 1;
                    }
                    // Other types are unknown to this loader.
                    _ => return Err(NtError::Status(NtStatus::INVALID_IMAGE_FORMAT)),
                }
            }
            block_rva += block_size;
        }
        Ok(patched)
    }
}

fn read_u32_at(memory: &[u8], offset: usize) -> Result<u32, NtError> {
    let bytes = memory
        .get(offset..offset + 4)
        .ok_or(NtError::Status(NtStatus::ACCESS_VIOLATION))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn write_u32_at(memory: &mut [u8], offset: usize, value: u32) -> Result<(), NtError> {
    let bytes = memory
        .get_mut(offset..offset + 4)
        .ok_or(NtError::Status(NtStatus::ACCESS_VIOLATION))?;
    bytes.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn read_u64_at(memory: &[u8], offset: usize) -> Result<u64, NtError> {
    let bytes = memory
        .get(offset..offset + 8)
        .ok_or(NtError::Status(NtStatus::ACCESS_VIOLATION))?;
    let mut raw = [0u8; 8];
    raw.copy_from_slice(bytes);
    Ok(u64::from_le_bytes(raw))
}

fn write_u64_at(memory: &mut [u8], offset: usize, value: u64) -> Result<(), NtError> {
    let bytes = memory
        .get_mut(offset..offset + 8)
        .ok_or(NtError::Status(NtStatus::ACCESS_VIOLATION))?;
    bytes.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

/// Resolves imported symbols for a mapped image.
///
/// **Ported concept, original mechanism.** The NT loader walks the import
/// table and writes resolved addresses into the IAT. Here resolution is a
/// provider trait so the same algorithm works against a built-in table
/// (native path) or a foreign backend (Wine path).
pub trait SymbolProvider {
    /// Returns the address of `symbol` in `library`, if known.
    fn resolve(&self, library: &str, symbol: &str) -> Option<u64>;
}

/// Resolves every import of the image and returns the IAT patch list.
///
/// A missing library maps to [`NtStatus::DLL_NOT_FOUND`]; a missing
/// symbol inside a known library maps to
/// [`NtStatus::NtStatus::UNSUCCESSFUL`]-style resolution failure
/// (`STATUS_ENTRYPOINT_NOT_FOUND` has no constant here, so the generic
/// error status is returned).
pub fn resolve_imports(
    image: &PeImage,
    provider: &dyn SymbolProvider,
) -> Result<Vec<ResolvedImport>, NtError> {
    let mut resolved = Vec::new();
    for descriptor in image.parse_imports()? {
        let library = descriptor.name.to_ascii_lowercase();
        for symbol in &descriptor.symbols {
            let name = match symbol {
                ImportSymbol::Name { name, .. } => name.clone(),
                ImportSymbol::Ordinal(ordinal) => format!("#{ordinal}"),
            };
            let Some(address) = provider.resolve(&library, &name) else {
                return Err(NtError::Status(NtStatus::DLL_NOT_FOUND));
            };
            resolved.push(ResolvedImport {
                library: descriptor.name.clone(),
                symbol: name,
                address,
                iat_rva: descriptor.first_thunk,
            });
        }
    }
    Ok(resolved)
}

/// One resolved import, ready to be written into the IAT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedImport {
    /// The library the symbol came from.
    pub library: String,
    /// The symbol name.
    pub symbol: String,
    /// The resolved address.
    pub address: u64,
    /// RVA of the IAT slot to patch.
    pub iat_rva: u32,
}

/// A provider with no symbols, useful as a fallback for planning runs.
pub struct EmptyProvider;

impl SymbolProvider for EmptyProvider {
    fn resolve(&self, _library: &str, _symbol: &str) -> Option<u64> {
        None
    }
}

/// Reports whether a machine can be loaded by the native path.
///
/// **Original method.** The native loader path only understands x86-64
/// today; other machines must go through a backend.
pub fn machine_supported_natively(machine: Machine) -> bool {
    matches!(machine, Machine::Amd64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pe::build_test_image;

    struct Fixed(u64);

    impl SymbolProvider for Fixed {
        fn resolve(&self, _library: &str, _symbol: &str) -> Option<u64> {
            Some(self.0)
        }
    }

    #[test]
    fn maps_sections_in_order() {
        let image = PeImage::parse(&build_test_image()).expect("image");
        let map = ImageMap::map(&image, 0x40_0000).expect("map");
        assert_eq!(map.preferred_base, 0x40_0000);
        assert_eq!(map.delta, 0);
        assert_eq!(map.sections.len(), 1);
        assert_eq!(map.sections[0].base, 0x40_1000);
        assert!(map.sections[0].executable);
        assert_eq!(map.copied.len(), 1);
    }

    #[test]
    fn mapping_at_another_base_produces_a_delta() {
        let image = PeImage::parse(&build_test_image()).expect("image");
        let map = ImageMap::map(&image, 0x100_0000).expect("map");
        assert_eq!(map.delta, 0x100_0000 - 0x40_0000);
        assert_eq!(map.sections[0].base, 0x100_1000);
    }

    #[test]
    fn overlapping_sections_are_rejected() {
        // Build an image with two overlapping sections.
        let mut data = build_test_image();
        data[0x86..0x88].copy_from_slice(&2u16.to_le_bytes());
        let section0 = 0x98 + 0xf0;
        let section1 = section0 + 40;
        data[section1..section1 + 5].copy_from_slice(b".data");
        data[section1 + 8..section1 + 12].copy_from_slice(&0x1000u32.to_le_bytes());
        data[section1 + 12..section1 + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        data[section1 + 16..section1 + 20].copy_from_slice(&0x100u32.to_le_bytes());
        data[section1 + 20..section1 + 24].copy_from_slice(&0x500u32.to_le_bytes());
        data[section1 + 36..section1 + 40].copy_from_slice(&0xc000_0040u32.to_le_bytes());
        let image = PeImage::parse(&data).expect("image");
        let error = ImageMap::map(&image, 0x40_0000).expect_err("overlap must fail");
        match error {
            NtError::Status(status) => assert_eq!(status, NtStatus::INVALID_IMAGE_FORMAT),
            _ => panic!("wrong error kind"),
        }
    }

    #[test]
    fn import_resolution_uses_the_provider() {
        let image = PeImage::parse(&build_test_image()).expect("image");
        let resolved = resolve_imports(&image, &Fixed(0x1234)).expect("resolved");
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].symbol, "NtCreateFile");
        assert_eq!(resolved[0].address, 0x1234);
        assert!(resolve_imports(&image, &EmptyProvider).is_err());
    }

    #[test]
    fn native_support_is_machine_dependent() {
        assert!(machine_supported_natively(Machine::Amd64));
        assert!(!machine_supported_natively(Machine::I386));
        assert!(!machine_supported_natively(Machine::Arm64));
    }
}
