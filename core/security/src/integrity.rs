//! Checksum verification helpers.

use std::path::Path;

use crate::error::SecurityError;
use crate::sha256::{sha256_file_hex, sha256_hex};

/// Returns true if the text is exactly 64 lowercase hexadecimal characters.
pub fn is_valid_sha256_hex(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Compares two byte strings without early exit on the first difference.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn normalize(expected: &str) -> Result<String, SecurityError> {
    let normalized = expected.trim().to_ascii_lowercase();
    if is_valid_sha256_hex(&normalized) {
        Ok(normalized)
    } else {
        Err(SecurityError::InvalidChecksum(expected.to_string()))
    }
}

fn compare(expected: String, actual: String) -> Result<(), SecurityError> {
    if constant_time_eq(expected.as_bytes(), actual.as_bytes()) {
        Ok(())
    } else {
        Err(SecurityError::ChecksumMismatch { expected, actual })
    }
}

/// Verifies in-memory data against an expected SHA-256 hex digest.
pub fn verify_sha256_hex(data: &[u8], expected: &str) -> Result<(), SecurityError> {
    let expected = normalize(expected)?;
    compare(expected, sha256_hex(data))
}

/// Verifies a file against an expected SHA-256 hex digest.
pub fn verify_file_sha256(path: impl AsRef<Path>, expected: &str) -> Result<(), SecurityError> {
    let expected = normalize(expected)?;
    compare(expected, sha256_file_hex(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn validates_hex_digests() {
        assert!(is_valid_sha256_hex(ABC));
        assert!(!is_valid_sha256_hex(&ABC.to_uppercase()));
        assert!(!is_valid_sha256_hex("abc"));
        assert!(!is_valid_sha256_hex(&"g".repeat(64)));
    }

    #[test]
    fn constant_time_comparison() {
        assert!(constant_time_eq(b"same", b"same"));
        assert!(!constant_time_eq(b"same", b"sama"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }

    #[test]
    fn verifies_data() {
        assert!(verify_sha256_hex(b"abc", ABC).is_ok());
        assert!(verify_sha256_hex(b"abc", &ABC.to_uppercase()).is_ok());
        assert!(matches!(
            verify_sha256_hex(b"abd", ABC),
            Err(SecurityError::ChecksumMismatch { .. })
        ));
        assert!(matches!(
            verify_sha256_hex(b"abc", "nothex"),
            Err(SecurityError::InvalidChecksum(_))
        ));
    }

    #[test]
    fn verifies_files() {
        let dir = TempDir::new("rustnt-integrity").expect("temp dir");
        let path = dir.write("pkg.bin", "abc").expect("write");
        assert!(verify_file_sha256(&path, ABC).is_ok());
        assert!(verify_file_sha256(dir.path().join("missing"), ABC).is_err());
    }
}
