//! SHA-1, for the one thing it is still asked to do here: the DEX header's signature over the file (AOSP's dex-format page), checked as d8 wrote it.
//! It proves nothing against an adversary (SHA-1 collides); it catches a file damaged in transit, as the header's Adler-32 does, and a DEX whose header disagrees with its bytes is refused.

/// The SHA-1 digest of `data` (FIPS 180-4).
pub fn digest(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let bits = (data.len() as u64) << 3;
    // The message, a 1 bit, zeros to 56 bytes mod 64, then the bit length big-endian.
    let mut tail = vec![];
    let whole = data.len() & !63;
    tail.extend_from_slice(&data[whole..]);
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&bits.to_be_bytes());
    for block in data[..whole].chunks_exact(64).chain(tail.chunks_exact(64)) {
        let mut w = [0u32; 80];
        for (k, word) in block.chunks_exact(4).enumerate() {
            w[k] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for k in 16..80 {
            w[k] = (w[k - 3] ^ w[k - 8] ^ w[k - 14] ^ w[k - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (k, &wk) in w.iter().enumerate() {
            let (f, kk) = match k >> 2 {
                0..5 => ((b & c) | (!b & d), 0x5A82_7999),
                5..10 => (b ^ c ^ d, 0x6ED9_EBA1),
                10..15 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            // wrapping_add: SHA-1 is defined on sums mod 2^32, so the wrap is the algorithm, not a guard.
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(kk).wrapping_add(wk);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (k, x) in h.iter().enumerate() {
        out[4 * k..4 * k + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

/// Adler-32 (RFC 1950), the DEX header's checksum over the file past the magic and the checksum itself.
pub fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let (mut a, mut b) = (1u32, 0u32);
    // 5552 bytes is the longest run whose sums cannot pass 2^32 before the reduction (zlib's NMAX): reducing per run instead of per byte.
    for run in data.chunks(5552) {
        for &x in run {
            a += u32::from(x);
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    #[test]
    fn known_digests() {
        let hex = |d: [u8; 20]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(super::digest(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(super::digest(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(hex(super::digest(&[b'a'; 1000])), "291e9a6c66994949b57ba5e650361e98fc36b1ba");
        assert_eq!(super::adler32(b"Wikipedia"), 0x11E6_0398);
    }
}
