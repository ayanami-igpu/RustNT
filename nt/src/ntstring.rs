//! Counted Unicode strings (`UNICODE_STRING` concept).
//!
//! **Ported concept.** NT strings carry a maximum length in bytes and a
//! separate used length in bytes, with an optional null terminator space.
//! The Rust version keeps the same invariants but stores the payload as a
//! `String` so it can never contain invalid UTF-16 in this layer.

/// A counted Unicode string, mirroring the `UNICODE_STRING` invariants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NtString {
    /// Maximum capacity in bytes (the `MaximumLength` field).
    maximum_length: usize,
    /// Used length in bytes, without terminator (the `Length` field).
    length: usize,
    /// The text payload.
    buffer: String,
}

impl NtString {
    /// Maximum characters considered when hashing names, matching the
    /// NT object manager hash limit.
    pub const HASH_CHARS: usize = 16;

    /// Creates a string whose maximum length equals the used length.
    pub fn new(text: impl Into<String>) -> Self {
        let buffer = text.into();
        let length = buffer.len();
        Self {
            maximum_length: length,
            length,
            buffer,
        }
    }

    /// Creates a string with an explicit maximum length in bytes.
    pub fn with_capacity(text: impl Into<String>, maximum_length: usize) -> Self {
        let buffer = text.into();
        let length = buffer.len();
        assert!(
            length <= maximum_length,
            "used length exceeds maximum length"
        );
        Self {
            maximum_length,
            length,
            buffer,
        }
    }

    /// Used length in bytes.
    pub fn length(&self) -> usize {
        self.length
    }

    /// Maximum length in bytes.
    pub fn maximum_length(&self) -> usize {
        self.maximum_length
    }

    /// The text payload.
    pub fn as_str(&self) -> &str {
        &self.buffer
    }

    /// Whether the string is empty.
    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Whether room is left below the maximum length.
    pub fn has_room(&self, extra: usize) -> bool {
        self.length + extra <= self.maximum_length
    }

    /// Appends text if it fits below the maximum length; otherwise fails.
    pub fn push_str(&mut self, text: &str) -> Result<(), crate::NtError> {
        if !self.has_room(text.len()) {
            return Err(crate::NtError::Status(
                crate::status::NtStatus::BUFFER_TOO_SMALL,
            ));
        }
        self.buffer.push_str(text);
        self.length = self.buffer.len();
        Ok(())
    }

    /// The hash used by the object manager directory: uppercase, first 16
    /// characters only.
    pub fn name_hash(&self) -> u32 {
        let mut hash: u32 = 0;
        for byte in self.buffer.bytes().take(Self::HASH_CHARS) {
            hash = hash
                .wrapping_mul(1_111_111)
                .wrapping_add(u32::from(byte.to_ascii_uppercase()));
        }
        hash
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::NtStatus;

    #[test]
    fn tracks_lengths() {
        let mut string = NtString::with_capacity(r"\Device\HarddiskVolume1", 64);
        assert_eq!(string.length(), 23);
        assert_eq!(string.maximum_length(), 64);
        assert!(string.has_room(10));
        assert!(string.push_str(r"\Windows").is_ok());
        assert_eq!(string.as_str(), r"\Device\HarddiskVolume1\Windows");
        assert_eq!(string.length(), 31);
    }

    #[test]
    fn appends_only_below_maximum() {
        let mut string = NtString::with_capacity("ab", 3);
        assert!(string.push_str("c").is_ok());
        let error = string.push_str("d").expect_err("must overflow");
        match error {
            crate::NtError::Status(status) => assert_eq!(status, NtStatus::BUFFER_TOO_SMALL),
            _ => panic!("wrong error kind"),
        }
    }

    #[test]
    fn hashes_first_sixteen_uppercase_characters() {
        let short = NtString::new("Windows");
        let long = NtString::new("windowsdefinitelylongerthansixteen");
        let same_prefix = NtString::new("WindowsDefinitelyLongerThan");
        assert_eq!(short.name_hash(), NtString::new("WINDOWS").name_hash());
        assert_eq!(long.name_hash(), same_prefix.name_hash());
    }
}
