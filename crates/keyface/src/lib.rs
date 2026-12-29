//! A signing key as a person can tell it from another at a glance (owner, 2026-12-29, of a development kist beside its release: "signature words from our wordlist or something, picture fractal thing", then "show the words and the fractal representation").
//!
//! - [`words`]: six words of the voca list, the key's first bits written in the list's base. Two keys share all six by chance once in about 2^70.
//! - The picture is the attest mark's own renderer, tapuwae, with the key as its salt and no text (owner, shown a Julia set of this crate's own: "yeahnah, use the real mandelbrot GPU code we have for the attest screen when it's bound, altho I'm down with making it have a different appearance to avoid confusion"). That first picture is gone. The look is [`look`], the owner's choice from a sheet of five (`examples/marks.rs` draws it on the host). The map draws it by tapuwae's CPU shading for now (payloads/map/src/keymark.rs); the GPU service's path is not built.
//!
//! Neither is a proof: a signature is checked by the stower, against the whole key. These are so a person sees that two kists of one name are two makers' (or one maker's two keys), and that an update is from the same key as before.
#![no_std]

/// The look a signing key's picture is drawn in by the attest mark's renderer (tapuwae), the key as its salt and no text.
/// The owner's choice of five shown him (2026-12-29: "2", the medal), and not the bound button's, so a signer's picture is never taken for the attest mark: no button and no electricity, the key's own material, engraving and mirror.
pub fn look() -> tapuwae::Look {
    use tapuwae::{Look, Pick};
    Look { vignette: 2, material: Pick::Device, engrave: Pick::Device, mirror: Pick::Device, style: Pick::Force(1), ..Look::default() }
}

/// The words a key is shown as.
pub const WORDS: usize = 6;

/// A key's first bits as six words of the voca list (its full alphabet, A#3177 words), most significant first.
/// The number is the key's first nine bytes, big end first, less its top two and a bit bits: six digits of base 3177 hold 69.8 bits of the 72.
pub fn words(key: &[u8; 32]) -> [&'static str; WORDS] {
    let list = voca::FULL.alphabet();
    let base = list.len() as u128;
    let mut n = key[..9].iter().fold(0u128, |n, b| n << 8 | *b as u128);
    let mut out = [""; WORDS];
    for word in out.iter_mut().rev() {
        // voca's words are ASCII a to z, checked where its list is made: the conversion cannot fail.
        *word = core::str::from_utf8(list[(n % base) as usize]).unwrap();
        n /= base;
    }
    out
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn words_are_the_key_s_first_bits() {
        let mut key = [0u8; 32];
        let list = voca::FULL.alphabet();
        let word = |i: usize| core::str::from_utf8(list[i]).unwrap();
        assert_eq!(words(&key), [word(0); WORDS]);
        // The ninth byte is the least digit's: one more there is the next word last.
        key[8] = 1;
        assert_eq!(words(&key)[WORDS - 1], word(1));
        assert_eq!(words(&key)[..WORDS - 1], [word(0); WORDS - 1]);
        // Bytes past the ninth change nothing.
        key[9] = 255;
        assert_eq!(words(&key)[WORDS - 1], word(1));
        // Another key, other words.
        let other: [u8; 32] = core::array::from_fn(|i| (i * 37 + 11) as u8);
        assert_ne!(words(&other), words(&key));
    }
}
