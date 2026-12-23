//! NTSTATUS values and encoding.
//!
//! **Ported concept.** The status layout (severity bits 30-31, customer
//! bit 29, facility bits 16-28, code bits 0-15) and the constant values
//! follow the definitions in the NT 4.0 `ntstatus.h` public header,
//! re-expressed as a Rust newtype.

use std::fmt;

/// An NT status code (`NTSTATUS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NtStatus(u32);

impl NtStatus {
    /// Builds a status from its raw 32-bit value.
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// The raw 32-bit value.
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Builds a status from severity, facility and code parts.
    pub const fn compose(severity: u8, customer: bool, facility: u16, code: u16) -> Self {
        let mut raw = ((severity as u32 & 0x3) << 30)
            | ((facility as u32 & 0xfff) << 16)
            | (code as u32 & 0xffff);
        if customer {
            raw |= 1 << 29;
        }
        Self(raw)
    }

    /// Severity: 0 success, 1 informational, 2 warning, 3 error.
    pub const fn severity(self) -> u8 {
        (self.0 >> 30) as u8
    }

    /// Whether the customer-defined bit (29) is set.
    pub const fn is_customer(self) -> bool {
        self.0 & (1 << 29) != 0
    }

    /// The facility field (bits 16-28).
    pub const fn facility(self) -> u16 {
        ((self.0 >> 16) & 0xfff) as u16
    }

    /// The code field (bits 0-15).
    pub const fn code(self) -> u16 {
        self.0 as u16
    }

    /// Whether the status represents success (severity 0).
    pub const fn is_success(self) -> bool {
        self.severity() == 0
    }

    /// Whether the status is an error (severity 3).
    pub const fn is_error(self) -> bool {
        self.severity() == 3
    }

    /// A short, stable name for the status when one is known.
    pub fn name(self) -> &'static str {
        match self.0 {
            raw if raw == Self::SUCCESS.0 => "STATUS_SUCCESS",
            raw if raw == Self::UNSUCCESSFUL.0 => "STATUS_UNSUCCESSFUL",
            raw if raw == Self::NOT_IMPLEMENTED.0 => "STATUS_NOT_IMPLEMENTED",
            raw if raw == Self::ACCESS_VIOLATION.0 => "STATUS_ACCESS_VIOLATION",
            raw if raw == Self::INVALID_HANDLE.0 => "STATUS_INVALID_HANDLE",
            raw if raw == Self::INVALID_PARAMETER.0 => "STATUS_INVALID_PARAMETER",
            raw if raw == Self::NO_SUCH_FILE.0 => "STATUS_NO_SUCH_FILE",
            raw if raw == Self::NO_MEMORY.0 => "STATUS_NO_MEMORY",
            raw if raw == Self::ACCESS_DENIED.0 => "STATUS_ACCESS_DENIED",
            raw if raw == Self::BUFFER_TOO_SMALL.0 => "STATUS_BUFFER_TOO_SMALL",
            raw if raw == Self::OBJECT_TYPE_MISMATCH.0 => "STATUS_OBJECT_TYPE_MISMATCH",
            raw if raw == Self::INSUFFICIENT_RESOURCES.0 => "STATUS_INSUFFICIENT_RESOURCES",
            raw if raw == Self::OBJECT_NAME_NOT_FOUND.0 => "STATUS_OBJECT_NAME_NOT_FOUND",
            raw if raw == Self::OBJECT_NAME_COLLISION.0 => "STATUS_OBJECT_NAME_COLLISION",
            raw if raw == Self::OBJECT_PATH_NOT_FOUND.0 => "STATUS_OBJECT_PATH_NOT_FOUND",
            raw if raw == Self::INVALID_IMAGE_FORMAT.0 => "STATUS_INVALID_IMAGE_FORMAT",
            raw if raw == Self::DLL_NOT_FOUND.0 => "STATUS_DLL_NOT_FOUND",
            _ => "STATUS_UNKNOWN",
        }
    }
}

impl fmt::Display for NtStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name())
    }
}

impl Default for NtStatus {
    fn default() -> Self {
        Self::SUCCESS
    }
}

// The constants below carry the exact values from the NT 4.0 ntstatus.h
// header (verified against that header).
impl NtStatus {
    /// `0x00000000`
    pub const SUCCESS: Self = Self(0x0000_0000);
    /// `0xC0000001`
    pub const UNSUCCESSFUL: Self = Self(0xC000_0001);
    /// `0xC0000002`
    pub const NOT_IMPLEMENTED: Self = Self(0xC000_0002);
    /// `0xC0000005`
    pub const ACCESS_VIOLATION: Self = Self(0xC000_0005);
    /// `0xC0000008`
    pub const INVALID_HANDLE: Self = Self(0xC000_0008);
    /// `0xC000000D`
    pub const INVALID_PARAMETER: Self = Self(0xC000_000D);
    /// `0xC000000F`
    pub const NO_SUCH_FILE: Self = Self(0xC000_000F);
    /// `0xC0000017`
    pub const NO_MEMORY: Self = Self(0xC000_0017);
    /// `0xC0000022`
    pub const ACCESS_DENIED: Self = Self(0xC000_0022);
    /// `0xC0000023`
    pub const BUFFER_TOO_SMALL: Self = Self(0xC000_0023);
    /// `0xC0000024`
    pub const OBJECT_TYPE_MISMATCH: Self = Self(0xC000_0024);
    /// `0xC0000034`
    pub const OBJECT_NAME_NOT_FOUND: Self = Self(0xC000_0034);
    /// `0xC0000035`
    pub const OBJECT_NAME_COLLISION: Self = Self(0xC000_0035);
    /// `0xC000003A`
    pub const OBJECT_PATH_NOT_FOUND: Self = Self(0xC000_003A);
    /// `0xC000007B`
    pub const INVALID_IMAGE_FORMAT: Self = Self(0xC000_007B);
    /// `0xC000009A`
    pub const INSUFFICIENT_RESOURCES: Self = Self(0xC000_009A);
    /// `0xC0000135`
    pub const DLL_NOT_FOUND: Self = Self(0xC000_0135);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_match_nt4_values() {
        assert_eq!(NtStatus::SUCCESS.raw(), 0);
        assert_eq!(NtStatus::ACCESS_VIOLATION.raw(), 0xC000_0005);
        assert_eq!(NtStatus::INVALID_HANDLE.raw(), 0xC000_0008);
        assert_eq!(NtStatus::OBJECT_NAME_NOT_FOUND.raw(), 0xC000_0034);
        assert_eq!(NtStatus::OBJECT_PATH_NOT_FOUND.raw(), 0xC000_003A);
        assert_eq!(NtStatus::INVALID_IMAGE_FORMAT.raw(), 0xC000_007B);
        assert_eq!(NtStatus::DLL_NOT_FOUND.raw(), 0xC000_0135);
    }

    #[test]
    fn field_extraction_works() {
        let status = NtStatus::INVALID_IMAGE_FORMAT;
        assert_eq!(status.severity(), 3);
        assert!(!status.is_customer());
        assert_eq!(status.facility(), 0);
        assert_eq!(status.code(), 0x007B);
        assert!(status.is_error());
        assert!(NtStatus::SUCCESS.is_success());
    }

    #[test]
    fn compose_round_trips() {
        let status = NtStatus::compose(3, true, 0x123, 0x4567);
        assert_eq!(status.raw(), 0xE123_4567);
        assert_eq!(status.severity(), 3);
        assert!(status.is_customer());
        assert_eq!(status.facility(), 0x123);
        assert_eq!(status.code(), 0x4567);
    }
}
