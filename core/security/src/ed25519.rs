//! Ed25519 signature verification (RFC 8032), standard library only.
//!
//! Only verification is implemented: AyanamiOS checks signatures made
//! elsewhere (package maintainers sign offline), and keeping secret-key
//! operations out of this crate avoids needing constant-time signing code.
//! Verification handles public data only, so variable-time arithmetic is
//! acceptable here.

use crate::sha512::sha512;

const MASK: u64 = (1 << 51) - 1;

/// Element of the field of integers modulo 2^255 - 19, five 51-bit limbs.
#[derive(Clone, Copy, Debug)]
struct Fe([u64; 5]);

impl Fe {
    const ZERO: Fe = Fe([0; 5]);
    const ONE: Fe = Fe([1, 0, 0, 0, 0]);

    fn small(value: u64) -> Fe {
        Fe([value, 0, 0, 0, 0])
    }

    /// Reads 32 little-endian bytes, ignoring the top bit.
    fn from_bytes(bytes: &[u8; 32]) -> Fe {
        let word = |i: usize| {
            let mut chunk = [0u8; 8];
            chunk.copy_from_slice(&bytes[i * 8..i * 8 + 8]);
            u64::from_le_bytes(chunk)
        };
        let (w0, w1, w2, w3) = (word(0), word(1), word(2), word(3) & !(1 << 63));
        Fe([
            w0 & MASK,
            ((w0 >> 51) | (w1 << 13)) & MASK,
            ((w1 >> 38) | (w2 << 26)) & MASK,
            ((w2 >> 25) | (w3 << 39)) & MASK,
            (w3 >> 12) & MASK,
        ])
    }

    fn carry(self) -> Fe {
        let mut l = self.0;
        for i in 0..4 {
            l[i + 1] += l[i] >> 51;
            l[i] &= MASK;
        }
        let top = l[4] >> 51;
        l[4] &= MASK;
        l[0] += top * 19;
        l[1] += l[0] >> 51;
        l[0] &= MASK;
        Fe(l)
    }

    fn add(self, other: Fe) -> Fe {
        let mut l = [0u64; 5];
        for (i, slot) in l.iter_mut().enumerate() {
            *slot = self.0[i] + other.0[i];
        }
        Fe(l).carry()
    }

    fn sub(self, other: Fe) -> Fe {
        // Add 2p first so no limb goes negative.
        const TWO_P: [u64; 5] = [
            0xf_ffff_ffff_ffda,
            0xf_ffff_ffff_fffe,
            0xf_ffff_ffff_fffe,
            0xf_ffff_ffff_fffe,
            0xf_ffff_ffff_fffe,
        ];
        let mut l = [0u64; 5];
        for (i, slot) in l.iter_mut().enumerate() {
            *slot = self.0[i] + TWO_P[i] - other.0[i];
        }
        Fe(l).carry()
    }

    fn neg(self) -> Fe {
        Fe::ZERO.sub(self)
    }

    fn mul(self, other: Fe) -> Fe {
        let a = self.0.map(u128::from);
        let b = other.0.map(u128::from);
        let b19 = [b[1] * 19, b[2] * 19, b[3] * 19, b[4] * 19];
        let t0 = a[0] * b[0] + a[4] * b19[0] + a[3] * b19[1] + a[2] * b19[2] + a[1] * b19[3];
        let t1 = a[1] * b[0] + a[0] * b[1] + a[4] * b19[1] + a[3] * b19[2] + a[2] * b19[3];
        let t2 = a[2] * b[0] + a[1] * b[1] + a[0] * b[2] + a[4] * b19[2] + a[3] * b19[3];
        let t3 = a[3] * b[0] + a[2] * b[1] + a[1] * b[2] + a[0] * b[3] + a[4] * b19[3];
        let t4 = a[4] * b[0] + a[3] * b[1] + a[2] * b[2] + a[1] * b[3] + a[0] * b[4];
        let mask = u128::from(MASK);
        let mut r = [0u64; 5];
        let mut carry = 0u128;
        for (i, t) in [t0, t1, t2, t3, t4].into_iter().enumerate() {
            let value = t + carry;
            r[i] = (value & mask) as u64;
            carry = value >> 51;
        }
        r[0] += (carry as u64) * 19;
        r[1] += r[0] >> 51;
        r[0] &= MASK;
        Fe(r)
    }

    fn square(self) -> Fe {
        self.mul(self)
    }

    /// `self` to the power of a 256-bit little-endian exponent.
    fn pow(self, exponent: &[u64; 4]) -> Fe {
        let mut result = Fe::ONE;
        for word in exponent.iter().rev() {
            for bit in (0..64).rev() {
                result = result.square();
                if (word >> bit) & 1 == 1 {
                    result = result.mul(self);
                }
            }
        }
        result
    }

    fn invert(self) -> Fe {
        // p - 2
        self.pow(&[
            0xffff_ffff_ffff_ffeb,
            u64::MAX,
            u64::MAX,
            0x7fff_ffff_ffff_ffff,
        ])
    }

    /// Fully reduced little-endian encoding.
    fn to_bytes(self) -> [u8; 32] {
        let h = self.carry().carry();
        let mut l = h.0;
        let mut q = (l[0] + 19) >> 51;
        for limb in &l[1..] {
            q = (limb + q) >> 51;
        }
        l[0] += 19 * q;
        for i in 0..4 {
            l[i + 1] += l[i] >> 51;
            l[i] &= MASK;
        }
        l[4] &= MASK;
        let words = [
            l[0] | (l[1] << 51),
            (l[1] >> 13) | (l[2] << 38),
            (l[2] >> 26) | (l[3] << 25),
            (l[3] >> 39) | (l[4] << 12),
        ];
        let mut out = [0u8; 32];
        for (i, word) in words.iter().enumerate() {
            out[i * 8..i * 8 + 8].copy_from_slice(&word.to_le_bytes());
        }
        out
    }

    fn equals(self, other: Fe) -> bool {
        self.to_bytes() == other.to_bytes()
    }

    fn is_negative(self) -> bool {
        self.to_bytes()[0] & 1 == 1
    }
}

/// A curve point in extended coordinates.
#[derive(Clone, Copy, Debug)]
struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

/// Curve constants.
struct Curve {
    d2: Fe,
    d: Fe,
    sqrt_m1: Fe,
}

impl Curve {
    fn new() -> Self {
        // d = -121665 / 121666
        let d = Fe::small(121665).neg().mul(Fe::small(121666).invert());
        // sqrt(-1) = 2^((p-1)/4)
        let sqrt_m1 = Fe::small(2).pow(&[
            0xffff_ffff_ffff_fffb,
            u64::MAX,
            u64::MAX,
            0x1fff_ffff_ffff_ffff,
        ]);
        Self {
            d2: d.add(d),
            d,
            sqrt_m1,
        }
    }

    fn identity() -> Point {
        Point {
            x: Fe::ZERO,
            y: Fe::ONE,
            z: Fe::ONE,
            t: Fe::ZERO,
        }
    }

    /// Unified addition (also valid for doubling).
    fn add(&self, p: &Point, q: &Point) -> Point {
        let a = p.y.sub(p.x).mul(q.y.sub(q.x));
        let b = p.y.add(p.x).mul(q.y.add(q.x));
        let c = p.t.mul(self.d2).mul(q.t);
        let d = p.z.add(p.z).mul(q.z);
        let (e, f, g, h) = (b.sub(a), d.sub(c), d.add(c), b.add(a));
        Point {
            x: e.mul(f),
            y: g.mul(h),
            z: f.mul(g),
            t: e.mul(h),
        }
    }

    fn negate(&self, p: &Point) -> Point {
        Point {
            x: p.x.neg(),
            y: p.y,
            z: p.z,
            t: p.t.neg(),
        }
    }

    fn scalar_mul(&self, point: &Point, scalar: &[u8; 32]) -> Point {
        let mut result = Self::identity();
        for byte in scalar.iter().rev() {
            for bit in (0..8).rev() {
                result = self.add(&result, &result);
                if (byte >> bit) & 1 == 1 {
                    result = self.add(&result, point);
                }
            }
        }
        result
    }

    fn encode(&self, p: &Point) -> [u8; 32] {
        let zinv = p.z.invert();
        let x = p.x.mul(zinv);
        let y = p.y.mul(zinv);
        let mut bytes = y.to_bytes();
        bytes[31] |= u8::from(x.is_negative()) << 7;
        bytes
    }

    fn decode(&self, bytes: &[u8; 32]) -> Option<Point> {
        let sign = bytes[31] >> 7 == 1;
        let y = Fe::from_bytes(bytes);
        let mut canonical = *bytes;
        canonical[31] &= 0x7f;
        if y.to_bytes() != canonical {
            return None; // y is not reduced modulo p
        }
        let y2 = y.square();
        let u = y2.sub(Fe::ONE);
        let v = self.d.mul(y2).add(Fe::ONE);
        let x2 = u.mul(v.invert());
        // (p + 3) / 8
        let mut x = x2.pow(&[
            0xffff_ffff_ffff_fffe,
            u64::MAX,
            u64::MAX,
            0x0fff_ffff_ffff_ffff,
        ]);
        if !x.square().equals(x2) {
            x = x.mul(self.sqrt_m1);
            if !x.square().equals(x2) {
                return None;
            }
        }
        if x.equals(Fe::ZERO) && sign {
            return None;
        }
        if x.is_negative() != sign {
            x = x.neg();
        }
        Some(Point {
            x,
            y,
            z: Fe::ONE,
            t: x.mul(y),
        })
    }

    fn base_point(&self) -> Point {
        let mut bytes = [0x66u8; 32];
        bytes[0] = 0x58;
        self.decode(&bytes)
            .expect("the base point encoding is valid")
    }
}

/// The group order L = 2^252 + 27742317777372353535851937790883648493.
const L: [u64; 4] = [
    0x5812_631a_5cf5_d3ed,
    0x14de_f9de_a2f7_9cd6,
    0,
    0x1000_0000_0000_0000,
];

fn geq(a: &[u64; 4], b: &[u64; 4]) -> bool {
    for i in (0..4).rev() {
        if a[i] != b[i] {
            return a[i] > b[i];
        }
    }
    true
}

fn sub_in_place(a: &mut [u64; 4], b: &[u64; 4]) {
    let mut borrow = false;
    for i in 0..4 {
        let (d1, b1) = a[i].overflowing_sub(b[i]);
        let (d2, b2) = d1.overflowing_sub(u64::from(borrow));
        a[i] = d2;
        borrow = b1 || b2;
    }
}

fn words(bytes: &[u8; 32]) -> [u64; 4] {
    let mut out = [0u64; 4];
    for (i, word) in out.iter_mut().enumerate() {
        let mut chunk = [0u8; 8];
        chunk.copy_from_slice(&bytes[i * 8..i * 8 + 8]);
        *word = u64::from_le_bytes(chunk);
    }
    out
}

/// Reduces a 512-bit little-endian number modulo L.
fn reduce_mod_l(bytes: &[u8; 64]) -> [u8; 32] {
    let mut r = [0u64; 4];
    for byte in bytes.iter().rev() {
        for bit in (0..8).rev() {
            // r = 2r + bit; r < L < 2^253, so there is no overflow.
            let mut carry = u64::from((byte >> bit) & 1);
            for word in r.iter_mut() {
                let next = *word >> 63;
                *word = (*word << 1) | carry;
                carry = next;
            }
            if geq(&r, &L) {
                sub_in_place(&mut r, &L);
            }
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in r.iter().enumerate() {
        out[i * 8..i * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// Verifies an Ed25519 signature. Returns false for any malformed input.
pub fn verify(public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    let curve = Curve::new();
    let mut r_bytes = [0u8; 32];
    r_bytes.copy_from_slice(&signature[..32]);
    let mut s_bytes = [0u8; 32];
    s_bytes.copy_from_slice(&signature[32..]);
    if geq(&words(&s_bytes), &L) {
        return false; // S must be below the group order
    }
    let Some(a) = curve.decode(public_key) else {
        return false;
    };
    let mut hash_input = Vec::with_capacity(64 + message.len());
    hash_input.extend_from_slice(&r_bytes);
    hash_input.extend_from_slice(public_key);
    hash_input.extend_from_slice(message);
    let h = reduce_mod_l(&sha512(&hash_input));

    // [S]B - [h]A must encode to R.
    let s_b = curve.scalar_mul(&curve.base_point(), &s_bytes);
    let h_a = curve.scalar_mul(&curve.negate(&a), &h);
    let check = curve.add(&s_b, &h_a);
    curve.encode(&check) == r_bytes
}

/// Decodes a hex string into bytes; `None` on bad length or digits.
pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(hex: &str) -> [u8; 32] {
        from_hex(hex).expect("hex").try_into().expect("32 bytes")
    }

    fn signature(hex: &str) -> [u8; 64] {
        from_hex(hex).expect("hex").try_into().expect("64 bytes")
    }

    const PK1: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
    const SIG1: &str = "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b";
    const PK2: &str = "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c";
    const SIG2: &str = "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00";

    #[test]
    fn field_arithmetic_basics() {
        let a = Fe::small(123_456_789);
        assert!(a.mul(a.invert()).equals(Fe::ONE));
        assert!(a.sub(a).equals(Fe::ZERO));
        assert!(a.add(a.neg()).equals(Fe::ZERO));
        // p - 1 + 1 reduces to zero.
        let minus_one = Fe::ONE.neg();
        assert!(minus_one.add(Fe::ONE).equals(Fe::ZERO));
        assert!(Curve::new().sqrt_m1.square().equals(minus_one));
    }

    #[test]
    fn hex_decoding() {
        assert_eq!(from_hex("00ff10"), Some(vec![0, 255, 16]));
        assert_eq!(from_hex("0"), None);
        assert_eq!(from_hex("zz"), None);
        assert_eq!(from_hex("é"), None);
    }

    #[test]
    fn rfc_8032_test_vector_1_empty_message() {
        assert!(verify(&key(PK1), b"", &signature(SIG1)));
    }

    #[test]
    fn rfc_8032_test_vector_2_one_byte_message() {
        assert!(verify(&key(PK2), &[0x72], &signature(SIG2)));
    }

    #[test]
    fn tampering_is_detected() {
        let (pk, sig) = (key(PK2), signature(SIG2));
        assert!(!verify(&pk, &[0x73], &sig), "different message");
        assert!(!verify(&key(PK1), &[0x72], &sig), "different key");
        for position in [0, 31, 32, 63] {
            let mut bad = sig;
            bad[position] ^= 1;
            assert!(!verify(&pk, &[0x72], &bad), "flipped byte {position}");
        }
    }

    #[test]
    fn malformed_inputs_are_rejected() {
        let sig = signature(SIG1);
        // S + L is the same value modulo L but not canonical.
        let mut s_plus_l = sig;
        let mut carry = 0u16;
        let l_bytes: Vec<u8> = L.iter().flat_map(|w| w.to_le_bytes()).collect();
        for i in 0..32 {
            let sum = u16::from(sig[32 + i]) + u16::from(l_bytes[i]) + carry;
            s_plus_l[32 + i] = sum as u8;
            carry = sum >> 8;
        }
        assert!(!verify(&key(PK1), b"", &s_plus_l));
        // y = 2 is not on the curve for any x (the encoding is rejected).
        let mut off_curve = [0u8; 32];
        off_curve[0] = 2;
        assert!(!verify(&off_curve, b"", &sig));
        // A non-reduced y (all 0xff with sign cleared is >= p).
        let mut unreduced = [0xffu8; 32];
        unreduced[31] = 0x7f;
        assert!(!verify(&unreduced, b"", &sig));
        assert!(!verify(&key(PK1), b"", &[0u8; 64]));
    }

    #[test]
    fn scalar_reduction_matches_known_values() {
        let mut one = [0u8; 64];
        one[0] = 1;
        let mut expected = [0u8; 32];
        expected[0] = 1;
        assert_eq!(reduce_mod_l(&one), expected);
        // L itself reduces to zero, L + 5 to five.
        let mut l_plus_5 = [0u8; 64];
        for (i, word) in L.iter().enumerate() {
            l_plus_5[i * 8..i * 8 + 8].copy_from_slice(&word.to_le_bytes());
        }
        assert_eq!(reduce_mod_l(&l_plus_5), [0u8; 32]);
        l_plus_5[0] = l_plus_5[0].wrapping_add(5);
        let mut five = [0u8; 32];
        five[0] = 5;
        assert_eq!(reduce_mod_l(&l_plus_5), five);
    }
}
