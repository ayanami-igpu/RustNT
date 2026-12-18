//! Password hashing with PBKDF2-HMAC-SHA256 (RFC 8018, RFC 2104).
//!
//! Stored form: `pbkdf2-sha256$<iterations>$<salt hex>$<hash hex>`.
//! Verification compares in constant time. Salts must come from a secure
//! random source; use [`random_salt`].

use std::fmt;
use std::fs::File;
use std::io::{self, Read};

use crate::integrity::constant_time_eq;
use crate::sha256::{sha256, to_hex, Sha256};

/// Iteration count for new hashes (OWASP guidance for PBKDF2-HMAC-SHA256).
pub const DEFAULT_ITERATIONS: u32 = 600_000;
/// Largest iteration count accepted when reading a stored hash.
pub const MAX_ITERATIONS: u32 = 10_000_000;
/// Salt length produced by [`random_salt`].
pub const SALT_LEN: usize = 16;

const MIN_SALT_LEN: usize = 8;
const MAX_SALT_LEN: usize = 64;
const HASH_LEN: usize = 32;
const FORMAT_TAG: &str = "pbkdf2-sha256";

/// Errors produced by password hashing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordError {
    /// The iteration count is zero or above [`MAX_ITERATIONS`].
    InvalidIterations(u32),
    /// The salt is shorter than 8 or longer than 64 bytes.
    InvalidSalt,
    /// A stored hash string is malformed.
    InvalidFormat(String),
}

impl fmt::Display for PasswordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIterations(count) => {
                write!(f, "iteration count {count} is outside 1..={MAX_ITERATIONS}")
            }
            Self::InvalidSalt => write!(
                f,
                "salt must be between {MIN_SALT_LEN} and {MAX_SALT_LEN} bytes"
            ),
            Self::InvalidFormat(reason) => write!(f, "malformed password hash: {reason}"),
        }
    }
}

impl std::error::Error for PasswordError {}

/// HMAC-SHA256 with the key schedule computed once.
struct HmacKey {
    inner: Sha256,
    outer: Sha256,
}

impl HmacKey {
    fn new(key: &[u8]) -> Self {
        let mut block = [0u8; 64];
        if key.len() > block.len() {
            block[..HASH_LEN].copy_from_slice(&sha256(key));
        } else {
            block[..key.len()].copy_from_slice(key);
        }
        let mut inner_pad = [0x36u8; 64];
        let mut outer_pad = [0x5cu8; 64];
        for ((inner, outer), key_byte) in inner_pad
            .iter_mut()
            .zip(outer_pad.iter_mut())
            .zip(block.iter())
        {
            *inner ^= key_byte;
            *outer ^= key_byte;
        }
        let mut inner = Sha256::new();
        inner.update(&inner_pad);
        let mut outer = Sha256::new();
        outer.update(&outer_pad);
        Self { inner, outer }
    }

    fn compute(&self, data: &[u8]) -> [u8; HASH_LEN] {
        let mut inner = self.inner.clone();
        inner.update(data);
        let inner_digest = inner.finalize();
        let mut outer = self.outer.clone();
        outer.update(&inner_digest);
        outer.finalize()
    }
}

/// HMAC-SHA256 of `data` under `key`.
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; HASH_LEN] {
    HmacKey::new(key).compute(data)
}

/// Fills `out` with PBKDF2-HMAC-SHA256 output. An iteration count of zero
/// behaves like one.
pub fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32, out: &mut [u8]) {
    let key = HmacKey::new(password);
    for (index, chunk) in out.chunks_mut(HASH_LEN).enumerate() {
        let block_number = (index as u32) + 1;
        let mut message = salt.to_vec();
        message.extend_from_slice(&block_number.to_be_bytes());
        let mut round = key.compute(&message);
        let mut result = round;
        for _ in 1..iterations {
            round = key.compute(&round);
            for (accumulated, value) in result.iter_mut().zip(round.iter()) {
                *accumulated ^= value;
            }
        }
        chunk.copy_from_slice(&result[..chunk.len()]);
    }
}

/// Reads a fresh salt from the operating system's random source.
pub fn random_salt() -> io::Result<[u8; SALT_LEN]> {
    let mut salt = [0u8; SALT_LEN];
    File::open("/dev/urandom")?.read_exact(&mut salt)?;
    Ok(salt)
}

/// A salted password hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordHash {
    iterations: u32,
    salt: Vec<u8>,
    hash: [u8; HASH_LEN],
}

impl PasswordHash {
    /// Hashes a password with the given salt and iteration count.
    pub fn create(password: &str, salt: &[u8], iterations: u32) -> Result<Self, PasswordError> {
        check_parameters(salt, iterations)?;
        let mut hash = [0u8; HASH_LEN];
        pbkdf2_hmac_sha256(password.as_bytes(), salt, iterations, &mut hash);
        Ok(Self {
            iterations,
            salt: salt.to_vec(),
            hash,
        })
    }

    /// Parses the stored form.
    pub fn parse(text: &str) -> Result<Self, PasswordError> {
        let malformed = |reason: &str| PasswordError::InvalidFormat(reason.to_string());
        let parts: Vec<&str> = text.split('$').collect();
        let [tag, iterations, salt, hash] = parts.as_slice() else {
            return Err(malformed("expected four '$'-separated fields"));
        };
        if *tag != FORMAT_TAG {
            return Err(malformed("unknown algorithm tag"));
        }
        let iterations: u32 = iterations
            .parse()
            .map_err(|_| malformed("iteration count is not a number"))?;
        let salt = hex_decode(salt).ok_or_else(|| malformed("salt is not valid hex"))?;
        check_parameters(&salt, iterations)?;
        let hash: [u8; HASH_LEN] = hex_decode(hash)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(|| malformed("hash is not 32 bytes of hex"))?;
        Ok(Self {
            iterations,
            salt,
            hash,
        })
    }

    /// The stored form.
    pub fn encode(&self) -> String {
        format!(
            "{FORMAT_TAG}${}${}${}",
            self.iterations,
            to_hex(&self.salt),
            to_hex(&self.hash)
        )
    }

    /// Checks a password in constant time.
    pub fn verify(&self, password: &str) -> bool {
        let mut candidate = [0u8; HASH_LEN];
        pbkdf2_hmac_sha256(
            password.as_bytes(),
            &self.salt,
            self.iterations,
            &mut candidate,
        );
        constant_time_eq(&candidate, &self.hash)
    }

    /// Returns true if the hash uses fewer iterations than `target` and
    /// should be recomputed at the next successful login.
    pub fn needs_rehash(&self, target: u32) -> bool {
        self.iterations < target
    }
}

fn check_parameters(salt: &[u8], iterations: u32) -> Result<(), PasswordError> {
    if iterations == 0 || iterations > MAX_ITERATIONS {
        return Err(PasswordError::InvalidIterations(iterations));
    }
    if !(MIN_SALT_LEN..=MAX_SALT_LEN).contains(&salt.len()) {
        return Err(PasswordError::InvalidSalt);
    }
    Ok(())
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        to_hex(bytes)
    }

    #[test]
    fn hmac_matches_rfc_4231_vectors() {
        assert_eq!(
            hex(&hmac_sha256(&[0x0b; 20], b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        assert_eq!(
            hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            hex(&hmac_sha256(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn pbkdf2_matches_known_vectors() {
        let mut out = [0u8; 32];
        pbkdf2_hmac_sha256(b"password", b"salt", 1, &mut out);
        assert_eq!(
            hex(&out),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        pbkdf2_hmac_sha256(b"password", b"salt", 2, &mut out);
        assert_eq!(
            hex(&out),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );
        pbkdf2_hmac_sha256(b"password", b"salt", 4096, &mut out);
        assert_eq!(
            hex(&out),
            "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a"
        );
    }

    #[test]
    fn pbkdf2_supports_longer_outputs() {
        let mut short = [0u8; 32];
        let mut long = [0u8; 40];
        pbkdf2_hmac_sha256(b"password", b"salt", 3, &mut short);
        pbkdf2_hmac_sha256(b"password", b"salt", 3, &mut long);
        assert_eq!(
            &long[..32],
            &short[..],
            "the first block does not depend on the output length"
        );
        assert_ne!(&long[32..], &[0u8; 8][..]);
    }

    #[test]
    fn creates_verifies_and_round_trips() {
        let salt = [7u8; SALT_LEN];
        let hash = PasswordHash::create("correct horse", &salt, 1000).expect("creates");
        assert!(hash.verify("correct horse"));
        assert!(!hash.verify("correct horsf"));
        assert!(!hash.verify(""));

        let encoded = hash.encode();
        assert!(encoded.starts_with("pbkdf2-sha256$1000$"));
        let parsed = PasswordHash::parse(&encoded).expect("parses");
        assert_eq!(parsed, hash);
        assert!(parsed.verify("correct horse"));
        assert!(parsed.needs_rehash(2000));
        assert!(!parsed.needs_rehash(1000));
    }

    #[test]
    fn different_salts_give_different_hashes() {
        let first = PasswordHash::create("same", &[1u8; 16], 10).expect("creates");
        let second = PasswordHash::create("same", &[2u8; 16], 10).expect("creates");
        assert_ne!(first.encode(), second.encode());
    }

    #[test]
    fn rejects_bad_parameters_and_formats() {
        assert_eq!(
            PasswordHash::create("x", &[0u8; 16], 0),
            Err(PasswordError::InvalidIterations(0))
        );
        assert_eq!(
            PasswordHash::create("x", &[0u8; 16], MAX_ITERATIONS + 1),
            Err(PasswordError::InvalidIterations(MAX_ITERATIONS + 1))
        );
        assert_eq!(
            PasswordHash::create("x", &[0u8; 4], 10),
            Err(PasswordError::InvalidSalt)
        );
        assert_eq!(
            PasswordHash::create("x", &[0u8; 65], 10),
            Err(PasswordError::InvalidSalt)
        );

        let good = PasswordHash::create("x", &[9u8; 16], 10)
            .expect("creates")
            .encode();
        let fields: Vec<&str> = good.split('$').collect();
        let broken = [
            "".to_string(),
            "pbkdf2-sha256$10$00".to_string(),
            good.replace("pbkdf2-sha256", "md5"),
            format!("{}$abc$ {}${}", fields[0], fields[2], fields[3]),
            format!(
                "{}${}$zz{}${}",
                fields[0],
                fields[1],
                &fields[2][2..],
                fields[3]
            ),
            format!("{}${}${}$abcd", fields[0], fields[1], fields[2]),
            format!("{}$0${}${}", fields[0], fields[2], fields[3]),
            format!("{}${}$+f+f+f+f+f+f+f+f${}", fields[0], fields[1], fields[3]),
        ];
        for text in broken {
            assert!(
                PasswordHash::parse(&text).is_err(),
                "'{text}' should be rejected"
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn random_salts_differ() {
        let first = random_salt().expect("urandom is readable");
        let second = random_salt().expect("urandom is readable");
        assert_ne!(first, second);
    }
}
