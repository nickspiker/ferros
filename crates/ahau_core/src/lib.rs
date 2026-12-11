//! ahau's identity derivation (Claude memories/ferros_attest_os_level.md): what the attest screen computes from the handle typed on the honeycomb keyboard, with no std and without vsf's 8.9 MB text tables.
//!
//! The identity seed is ihi's `handle_to_hash`: BLAKE3 over vsf's `x` encoding of the handle, which is `x`, the character count after NFC as a vsf number, then each character's Huffman code most significant bit first, zero-padded to a byte. `codes::CODES` is generated at build time (build.rs) for exactly the characters the keyboard can type, from the frozen codebook, and the build refuses a key whose character is not its own NFC form or is a combining mark, so NFC changes nothing and those codes are all the encoder needs. A character outside the table is refused, never guessed: the seed must be byte-exact or it names someone else.
#![no_std]

extern crate alloc;

pub mod approve;
pub mod follow;
pub mod back;
pub mod retype;
pub mod update;

mod codes {
    include!(concat!(env!("OUT_DIR"), "/codes.rs"));
}
pub use codes::CODES;

/// A character the keyboard cannot type (and so this encoder has no code for).
#[derive(Debug, PartialEq, Eq)]
pub struct Untypeable(pub char);

/// Calls `out` with each byte of vsf's `x` encoding of `handle`, in order.
pub fn x_bytes(handle: &str, out: &mut impl FnMut(u8)) -> Result<(), Untypeable> {
    let mut codes = [(0u32, 0u8); 64];
    let mut n = 0usize;
    // Look every character up first: a refusal must come before any byte.
    for c in handle.chars() {
        let k = CODES.binary_search_by(|e| e.0.cmp(&c)).map_err(|_| Untypeable(c))?;
        if n == codes.len() {
            // Longer than any handle the screen takes; refused rather than cut.
            return Err(Untypeable(c));
        }
        codes[n] = (CODES[k].1, CODES[k].2);
        n += 1;
    }
    out(b'x');
    // vsf's usize number: '3' and one byte up to 255 (a handle here is at most 64 characters).
    out(b'3');
    out(n as u8);
    let (mut acc, mut bits) = (0u64, 0u32);
    for &(code, len) in &codes[..n] {
        acc = acc << len | code as u64;
        bits += len as u32;
        while bits >= 8 {
            bits -= 8;
            out((acc >> bits) as u8);
        }
    }
    if bits > 0 {
        out((acc << (8 - bits)) as u8);
    }
    Ok(())
}

/// The identity seed: ihi's `handle_to_hash` for a handle the keyboard can type.
pub fn identity_seed(handle: &str) -> Result<[u8; 32], Untypeable> {
    let mut h = blake3::Hasher::new();
    x_bytes(handle, &mut |b| {
        h.update(&[b]);
    })?;
    Ok(*h.finalize().as_bytes())
}

/// The person's wallpaper seed (owner, 2026-11-07: by default each person has their own wallpaper, the same on every device of theirs): BLAKE3's key derivation of the identity seed under a context of its own, so it shows nothing of the handle. ahau sends it to the display at attest; tools/attest-mark shows the wallpaper it makes (mode 4).
pub fn wallpaper_seed(identity_seed: &[u8; 32]) -> [u8; 32] {
    blake3::derive_key("ferros 2026-11-07 wallpaper seed", identity_seed)
}

/// Two 32-byte values equal, in time that does not depend on where they differ.
pub fn same(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter().zip(b.iter()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// The identity service's state byte (fgtw's op 1) while it holds no identity's roots (fgtw `V_NONE`).
pub const SERVICE_NO_ROOTS: u8 = 0;

/// Whether the attest screen comes up when ahau starts (AUTH.md "Unlock at boot").
/// A person unlocked and bound already (unlock at boot, or ahau started again after attest) needs no screen, as long as the identity service holds their roots: `service` is its state byte, asked only then (pass `SERVICE_NO_ROOTS` otherwise).
/// Unlocked and bound with the service holding nothing is the deadlock the Pro sat in (b970, 2026-11-18): the kernel opened the identity from the seed it keeps, the service kept no roots of its own, and with no screen nothing could hand them over.
/// The screen comes up then, so the handle typed again hands them over, and no device ever sits unable to attest.
pub fn attest_screen(unlocked: bool, bound: bool, service: u8) -> bool {
    !(unlocked && bound) || service == SERVICE_NO_ROOTS
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::string::String;
    use std::vec::Vec;
    use vsf::types::VsfType;

    fn ours(s: &str) -> Vec<u8> {
        let mut v = Vec::new();
        x_bytes(s, &mut |b| v.push(b)).unwrap();
        v
    }

    /// Every character alone, and random strings of up to 64 of them, encode exactly as vsf 0.6.42 does, and the seed is ihi's.
    #[test]
    fn matches_vsf() {
        for &(c, _, _) in CODES.iter() {
            let s: String = [c].iter().collect();
            assert_eq!(ours(&s), VsfType::x(s.clone()).flatten(), "{c:?}");
        }
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..4096 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let len = (x % 65) as usize;
            let s: String = (0..len)
                .map(|i| {
                    let r = x.rotate_left(i as u32 * 7) ^ (i as u64).wrapping_mul(0x2545_F491_4F6C_DD1D);
                    CODES[(r % CODES.len() as u64) as usize].0
                })
                .collect();
            assert_eq!(ours(&s), VsfType::x(s.clone()).flatten(), "{s:?}");
            assert_eq!(identity_seed(&s).unwrap(), *ihi::handle_to_hash(&s).as_bytes());
        }
    }

    #[test]
    fn refuses_untypeable() {
        assert_eq!(identity_seed("é"), Err(Untypeable('é')));
    }

    /// The screen is up unless a person is unlocked, bound and in the identity service's hands: every service state but "no roots" (fgtw's V_JOIN 1 to V_SELECTED 10, and any later one) keeps it away.
    #[test]
    fn attest_screen_unless_the_service_holds_the_roots() {
        for state in 0..=255u8 {
            assert!(attest_screen(false, false, state));
            assert!(attest_screen(false, true, state));
            // Unlocked but not bound is a join in progress: the screen comes back.
            assert!(attest_screen(true, false, state));
            assert_eq!(attest_screen(true, true, state), state == SERVICE_NO_ROOTS, "{state}");
        }
    }
}

#[cfg(test)]
mod proof_reference {
    extern crate std;

    /// The handle proof over a fixed seed of sevens, for checking ahau's on-device bench against the host (`cargo test -p ahau_core -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn sevens() {
        let p = ihi::handle_proof(&blake3::Hash::from([7u8; 32]));
        std::println!("handle proof over [7; 32]: first byte {}", p.as_bytes()[0]);
    }
}
