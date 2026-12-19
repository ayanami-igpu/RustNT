//! Minimal reader for Windows Portable Executable headers.

use crate::CompatError;

/// CPU architecture the executable was built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Machine {
    /// 32-bit x86.
    I386,
    /// 64-bit x86 (x64).
    Amd64,
    /// 64-bit ARM.
    Arm64,
    /// Something else, with the raw machine code.
    Other(u16),
}

/// Whether the program has a window or runs in a console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subsystem {
    /// Graphical program.
    Gui,
    /// Console program.
    Console,
    /// Something else, with the raw subsystem code.
    Other(u16),
}

/// What the header says about the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeInfo {
    /// Target architecture.
    pub machine: Machine,
    /// Subsystem.
    pub subsystem: Subsystem,
    /// True for a library (DLL) rather than a program.
    pub is_dll: bool,
}

fn u16_at(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Reads the headers from the first bytes of an executable (a few hundred
/// bytes are usually enough; 4 KiB always is).
pub fn parse(data: &[u8]) -> Result<PeInfo, CompatError> {
    let invalid =
        |message: &str| CompatError::Invalid(format!("not a Windows executable: {message}"));
    if data.get(..2) != Some(b"MZ") {
        return Err(invalid("missing MZ signature"));
    }
    let pe_offset = u32_at(data, 0x3c).ok_or_else(|| invalid("file too short"))? as usize;
    if data.get(pe_offset..pe_offset.saturating_add(4)) != Some(b"PE\0\0") {
        return Err(invalid("missing PE signature"));
    }
    let coff = pe_offset + 4;
    let machine_code = u16_at(data, coff).ok_or_else(|| invalid("file too short"))?;
    let optional_size = u16_at(data, coff + 16).ok_or_else(|| invalid("file too short"))? as usize;
    let characteristics = u16_at(data, coff + 18).ok_or_else(|| invalid("file too short"))?;
    let optional = coff + 20;
    if optional_size < 70 {
        return Err(invalid("optional header too small"));
    }
    let magic = u16_at(data, optional).ok_or_else(|| invalid("file too short"))?;
    if magic != 0x10b && magic != 0x20b {
        return Err(invalid("unknown optional header format"));
    }
    let subsystem_code = u16_at(data, optional + 68).ok_or_else(|| invalid("file too short"))?;
    Ok(PeInfo {
        machine: match machine_code {
            0x14c => Machine::I386,
            0x8664 => Machine::Amd64,
            0xaa64 => Machine::Arm64,
            other => Machine::Other(other),
        },
        subsystem: match subsystem_code {
            2 => Subsystem::Gui,
            3 => Subsystem::Console,
            other => Subsystem::Other(other),
        },
        is_dll: characteristics & 0x2000 != 0,
    })
}

/// Reads and parses the header of a file.
pub fn parse_file(path: &std::path::Path) -> Result<PeInfo, CompatError> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| crate::io_error("open", path, e))?;
    let mut buffer = vec![0u8; 4096];
    let read = file
        .read(&mut buffer)
        .map_err(|e| crate::io_error("read", path, e))?;
    buffer.truncate(read);
    parse(&buffer)
}

#[cfg(test)]
pub(crate) fn sample(machine: u16, subsystem: u16, characteristics: u16, magic: u16) -> Vec<u8> {
    let mut data = vec![0u8; 0x200];
    data[0] = b'M';
    data[1] = b'Z';
    data[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    data[0x80..0x84].copy_from_slice(b"PE\0\0");
    data[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
    data[0x94..0x96].copy_from_slice(&0xf0u16.to_le_bytes());
    data[0x96..0x98].copy_from_slice(&characteristics.to_le_bytes());
    data[0x98..0x9a].copy_from_slice(&magic.to_le_bytes());
    data[0x98 + 68..0x98 + 70].copy_from_slice(&subsystem.to_le_bytes());
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_architecture_subsystem_and_dll_flag() {
        let exe64 = parse(&sample(0x8664, 2, 0x0022, 0x20b)).expect("x64");
        assert_eq!(
            exe64,
            PeInfo {
                machine: Machine::Amd64,
                subsystem: Subsystem::Gui,
                is_dll: false
            }
        );
        let exe32 = parse(&sample(0x14c, 3, 0x0102, 0x10b)).expect("x86");
        assert_eq!(
            (exe32.machine, exe32.subsystem),
            (Machine::I386, Subsystem::Console)
        );
        let dll = parse(&sample(0xaa64, 2, 0x2022, 0x20b)).expect("dll");
        assert!(dll.is_dll);
        assert_eq!(dll.machine, Machine::Arm64);
        assert_eq!(
            parse(&sample(0x1c0, 9, 0, 0x10b)).expect("other").machine,
            Machine::Other(0x1c0)
        );
    }

    #[test]
    fn rejects_malformed_files_without_panicking() {
        assert!(parse(b"").is_err());
        assert!(parse(b"MZ").is_err());
        assert!(parse(b"\x7fELF....").is_err());
        let mut bad_pe = sample(0x8664, 2, 0, 0x20b);
        bad_pe[0x80] = b'X';
        assert!(parse(&bad_pe).is_err());
        let mut bad_magic = sample(0x8664, 2, 0, 0x20b);
        bad_magic[0x98] = 0;
        assert!(parse(&bad_magic).is_err());
        let mut far = sample(0x8664, 2, 0, 0x20b);
        far[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse(&far).is_err());
        let full = sample(0x8664, 2, 0, 0x20b);
        for cut in 0..full.len().min(0xa0) {
            let _ = parse(&full[..cut]);
        }
    }

    #[test]
    fn parses_files_from_disk() {
        let dir = rustnt_testutil::TempDir::new("pe-file").expect("tempdir");
        let path = dir.path().join("a.exe");
        std::fs::write(&path, sample(0x8664, 2, 0x22, 0x20b)).expect("write");
        assert_eq!(parse_file(&path).expect("parse").machine, Machine::Amd64);
        assert!(parse_file(&dir.path().join("missing.exe")).is_err());
    }
}
