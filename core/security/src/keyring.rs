//! Trusted signing keys and detached signature checks.
//!
//! Keyring file:
//!
//! ```toml
//! [key.maintainer-2026]
//! public = "<64 hex digits: Ed25519 public key>"
//! owner = "Release maintainers"
//! revoked = false
//! ```
//!
//! A signature file contains one line, `<key id>:<128 hex digits>`.

use std::collections::BTreeMap;
use std::fmt;

use crate::ed25519::{from_hex, verify};

/// Why a signature check failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureError {
    /// The keyring or signature text is malformed.
    Malformed(String),
    /// The signing key is not in the keyring.
    UnknownKey(String),
    /// The key was revoked.
    Revoked(String),
    /// The signature does not match the data.
    BadSignature,
}

impl fmt::Display for SignatureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(message) => write!(f, "malformed signature data: {message}"),
            Self::UnknownKey(id) => write!(f, "signing key '{id}' is not trusted"),
            Self::Revoked(id) => write!(f, "signing key '{id}' has been revoked"),
            Self::BadSignature => f.write_str("the signature does not match the data"),
        }
    }
}

impl std::error::Error for SignatureError {}

/// One trusted key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedKey {
    /// Key identifier.
    pub id: String,
    /// Ed25519 public key.
    pub public: [u8; 32],
    /// Who owns the key.
    pub owner: String,
    /// Revoked keys never verify.
    pub revoked: bool,
}

/// A set of trusted keys.
#[derive(Debug, Clone, Default)]
pub struct Keyring {
    keys: BTreeMap<String, TrustedKey>,
}

impl Keyring {
    /// Parses keyring text.
    pub fn parse(text: &str) -> Result<Self, SignatureError> {
        let document =
            rustnt_config::parse(text).map_err(|e| SignatureError::Malformed(e.to_string()))?;
        let mut keys = BTreeMap::new();
        for (section, _) in document.sections() {
            let Some(id) = section.strip_prefix("key.") else {
                continue;
            };
            let public_hex = document
                .get_str(section, "public")
                .ok_or_else(|| SignatureError::Malformed(format!("[{section}] has no 'public'")))?;
            let public: [u8; 32] = from_hex(public_hex)
                .and_then(|bytes| bytes.try_into().ok())
                .ok_or_else(|| {
                    SignatureError::Malformed(format!(
                        "[{section}] public key is not 64 hex digits"
                    ))
                })?;
            keys.insert(
                id.to_string(),
                TrustedKey {
                    id: id.to_string(),
                    public,
                    owner: document.get_str(section, "owner").unwrap_or("").to_string(),
                    revoked: document.get_bool(section, "revoked").unwrap_or(false),
                },
            );
        }
        Ok(Self { keys })
    }

    /// Number of keys.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Returns true if the keyring has no keys.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Looks up a key.
    pub fn get(&self, id: &str) -> Option<&TrustedKey> {
        self.keys.get(id)
    }

    /// Verifies `data` against a signature file's text.
    ///
    /// On success returns the id of the key that signed.
    pub fn verify_detached<'a>(
        &self,
        data: &[u8],
        signature_text: &'a str,
    ) -> Result<&'a str, SignatureError> {
        let line = signature_text.trim();
        let (id, hex) = line.split_once(':').ok_or_else(|| {
            SignatureError::Malformed("expected '<key id>:<hex signature>'".to_string())
        })?;
        let signature: [u8; 64] = from_hex(hex)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(|| {
                SignatureError::Malformed("signature is not 128 hex digits".to_string())
            })?;
        let key = self
            .keys
            .get(id)
            .ok_or_else(|| SignatureError::UnknownKey(id.to_string()))?;
        if key.revoked {
            return Err(SignatureError::Revoked(id.to_string()));
        }
        if verify(&key.public, data, &signature) {
            Ok(id)
        } else {
            Err(SignatureError::BadSignature)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PK: &str = "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c";
    const SIG: &str = "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00";

    fn ring() -> Keyring {
        Keyring::parse(&format!(
            "[key.test]\npublic = \"{PK}\"\nowner = \"Test\"\n\n[key.old]\npublic = \"{PK}\"\nrevoked = true\n"
        ))
        .expect("keyring")
    }

    #[test]
    fn accepts_a_valid_signature() {
        let ring = ring();
        assert_eq!(ring.len(), 2);
        assert_eq!(ring.get("test").map(|k| k.owner.as_str()), Some("Test"));
        assert_eq!(
            ring.verify_detached(&[0x72], &format!("test:{SIG}\n")),
            Ok("test")
        );
    }

    #[test]
    fn rejects_bad_unknown_and_revoked() {
        let ring = ring();
        assert_eq!(
            ring.verify_detached(&[0x73], &format!("test:{SIG}")),
            Err(SignatureError::BadSignature)
        );
        assert_eq!(
            ring.verify_detached(&[0x72], &format!("stranger:{SIG}")),
            Err(SignatureError::UnknownKey("stranger".into()))
        );
        assert_eq!(
            ring.verify_detached(&[0x72], &format!("old:{SIG}")),
            Err(SignatureError::Revoked("old".into()))
        );
        for bad in ["", "test", "test:zz", "test:00", ":"] {
            assert!(
                matches!(
                    ring.verify_detached(&[0x72], bad),
                    Err(SignatureError::Malformed(_)) | Err(SignatureError::UnknownKey(_))
                ),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn rejects_malformed_keyrings() {
        assert!(Keyring::parse("[key.a]\n").is_err());
        assert!(Keyring::parse("[key.a]\npublic = \"abcd\"\n").is_err());
        assert!(Keyring::parse("garbage").is_err());
        assert!(Keyring::parse("").expect("empty").is_empty());
    }
}
