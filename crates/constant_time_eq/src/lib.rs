//! Compares whose time does not follow the bytes: the 0.4 API of crates.io's constant_time_eq without its DIT system register access (Cargo.toml says why).
//! Every byte pair is XORed into one accumulator and the accumulator is looked at once, at the end.
//! The accumulator passes thru `core::hint::black_box` at each step, so the compiler cannot see that it stays non-zero once it is and leave the loop early.
#![no_std]

/// The bytes of `a` and `b` XORed together and ORed into one byte: 0 only when every pair is equal.
/// The caller gives two runs of one length.
#[inline]
fn differ(a: &[u8], b: &[u8]) -> u8 {
    let mut acc = 0u8;
    // Both runs are `a.len()` long (each caller's own guarantee), so every index is inside both.
    for i in 0..a.len() {
        acc = core::hint::black_box(acc | (a[i] ^ b[i]));
    }
    acc
}

/// Whether two byte runs are equal. The time follows their lengths (which are not secret) and never where they differ; runs of different lengths are unequal at once.
#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && differ(a, b) == 0
}

/// Whether two arrays of `N` bytes are equal, in a time that does not follow where they differ.
#[must_use]
pub fn constant_time_eq_n<const N: usize>(a: &[u8; N], b: &[u8; N]) -> bool {
    differ(a, b) == 0
}

/// `constant_time_eq_n` for 16 bytes.
#[must_use]
pub fn constant_time_eq_16(a: &[u8; 16], b: &[u8; 16]) -> bool {
    constant_time_eq_n(a, b)
}

/// `constant_time_eq_n` for 32 bytes (a BLAKE3 hash's `==`).
#[must_use]
pub fn constant_time_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    constant_time_eq_n(a, b)
}

/// `constant_time_eq_n` for 64 bytes.
#[must_use]
pub fn constant_time_eq_64(a: &[u8; 64], b: &[u8; 64]) -> bool {
    constant_time_eq_n(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_and_unequal() {
        let a = [7u8; 64];
        let mut b = a;
        assert!(constant_time_eq(&a, &b) && constant_time_eq_64(&a, &b));
        // One bit different at each place in turn, the first and the last among them.
        for i in 0..64 {
            b[i] ^= 1 << (i & 7);
            assert!(!constant_time_eq(&a, &b) && !constant_time_eq_64(&a, &b) && !constant_time_eq_n(&a, &b));
            b[i] = a[i];
        }
        assert!(constant_time_eq_16(&[1; 16], &[1; 16]) && !constant_time_eq_16(&[1; 16], &[2; 16]));
        assert!(constant_time_eq_32(&[1; 32], &[1; 32]) && !constant_time_eq_32(&[1; 32], &[2; 32]));
    }

    #[test]
    fn lengths() {
        assert!(constant_time_eq(&[], &[]));
        assert!(!constant_time_eq(&[1, 2, 3], &[1, 2]));
        assert!(!constant_time_eq(&[], &[0]));
    }
}
