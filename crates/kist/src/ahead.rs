//! Icons ahead of capsules (owner, 2026-12-12: "1, 2, 4, 6 and 7"; 6 is "right after attest a device fetches each roster kist's icon from the person's fleet by its hash, separately from and before the capsule"): the pure half, no syscall, tested on the host.
//!
//! A device that has the person's list and not yet a kist's capsule asks the person's other devices for the capsule's `icon` section alone, over the fleet's capsule source as it stands (payloads/fgtw ops 38 to 40, `capsule_want` and `capsule_piece`: a piece of a capsule from any offset; docs/KISTS.md "Icons ahead of capsules").
//! - The first piece (from 0) is the capsule's head: its table of contents says where the `icon` section lies ([`crate::icon_span`]).
//! - The section's own bytes follow, a piece at a time from where the last ended.
//! - What a device that holds the capsule answers with is the capsule's bytes as its vault holds them: the AV1 icon as it sits in the capsule, signed with the rest. Nothing is decoded or encoded on the way.
//! - Trust: none in the bytes. The section's BLAKE3 ([`ferros_thing::icon`], over the section as it parses) must be the `hp` the person's list names for that kist ([`crate::Kist::icon`]), which a device holding the whole checked capsule wrote and the person's space carried. Anything else is refused and nothing of it kept.
//!
//! The stower (payloads/kists `icons_ahead`) carries it out: each [`Step::Ask`] an op 38, each answer handed to [`Ahead::piece`].

use crate::Icon;
use alloc::vec::Vec;
use ferros_thing::Hp;

/// What comes of a piece.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Ask for the capsule's bytes from this offset next.
    Ask(u64),
    /// The whole section came and is the icon the list names: the icon, for the decoder.
    Icon(Icon),
    /// Not taken, and why; nothing of it is kept.
    Refused(&'static str),
}

/// One icon being fetched ahead of its capsule.
pub struct Ahead {
    /// The icon's content identity as the person's list names it.
    want: Hp,
    /// The capsule's whole length as its first piece said it.
    total: u64,
    /// Where the section lies in the capsule, once the head is read.
    at: u64,
    /// The section's bytes so far; its capacity is the section's whole length.
    section: Vec<u8>,
    /// The section's whole length.
    len: usize,
    /// The head has been read.
    began: bool,
}

impl Ahead {
    /// An icon to fetch, named by the `hp` the person's list holds for its kist. The first ask is from offset 0.
    pub fn new(want: Hp) -> Ahead {
        Ahead { want, total: 0, at: 0, section: Vec::new(), len: 0, began: false }
    }

    /// A piece of the capsule as a device of the fleet sent it: `bytes` from `offset`, of a capsule `total` long.
    /// Every number here is another device's word off the network, so each is checked before it is used.
    pub fn piece(&mut self, offset: u64, total: u64, bytes: &[u8]) -> Step {
        if bytes.is_empty() {
            return Step::Refused("an empty piece");
        }
        if !self.began {
            if offset != 0 {
                return Step::Refused("a first piece that is not the capsule's head");
            }
            let (at, len) = match crate::icon_span(bytes) {
                Ok(Some(span)) => span,
                Ok(None) => return Step::Refused("that capsule carries no icon"),
                Err(why) => return Step::Refused(why),
            };
            // WHY checked_add: the span is the sender's table of contents; a section that ends past the capsule's own length, or past a u64, is no section of it.
            match (at as u64).checked_add(len as u64) {
                Some(end) if end <= total && len > 0 => {}
                _ => return Step::Refused("an icon section past the capsule's end"),
            }
            // As large as the capsule carries (founding rule 3): refused only when the memory is not there.
            if self.section.try_reserve_exact(len).is_err() {
                return Step::Refused("the icon section does not fit in memory");
            }
            (self.total, self.at, self.len, self.began) = (total, at as u64, len, true);
            // The head may already hold the section's start (a small capsule): taken from it.
            // WHY the test: the section may lie wholly past the head, where there is nothing of it to take.
            if at < bytes.len() {
                self.take(&bytes[at..]);
            }
            return self.next();
        }
        if total != self.total {
            return Step::Refused("the capsule's length changed between pieces");
        }
        if offset != self.at + self.section.len() as u64 {
            return Step::Refused("a piece from another offset than the one asked");
        }
        self.take(bytes);
        self.next()
    }

    /// As much of `bytes` as the section still lacks.
    fn take(&mut self, bytes: &[u8]) {
        // WHY the min: a piece runs on past the section's end into whatever the capsule holds after it; only the section's own bytes are taken.
        let n = bytes.len().min(self.len - self.section.len());
        self.section.extend_from_slice(&bytes[..n]);
    }

    /// The next ask, or the icon once the section is whole and is the one the list names.
    fn next(&mut self) -> Step {
        if self.section.len() < self.len {
            return Step::Ask(self.at + self.section.len() as u64);
        }
        match crate::icon_section_read(&self.section) {
            Ok((hp, icon)) if hp == self.want => Step::Icon(icon),
            Ok(_) => Step::Refused("not the icon the person's list names"),
            Err(why) => Step::Refused(why),
        }
    }
}

#[cfg(all(test, feature = "bundle"))]
mod tests {
    extern crate std;
    use super::*;
    use crate::capsule::{unsigned, Code};
    use crate::Decl;
    use alloc::string::String;
    use fgtw::pq::SigningBundle;

    /// A signed capsule whose code is `code_len` bytes, carrying an icon of `av1_len` bytes.
    fn capsule(code_len: usize, av1_len: usize) -> (Vec<u8>, Icon, Hp) {
        let key = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
        let decl = Decl { name: String::from("Clock"), wants: alloc::vec![(0, String::from("to draw the rings"))], marks: alloc::vec::Vec::new() };
        let image = alloc::vec![7u8; code_len];
        let code = Code { image: &image, masked: true, text: Some(128), fixed: None, bti: false };
        let av1: Vec<u8> = (0..av1_len).map(|i| (i * 31 + 5) as u8).collect();
        let icon = Icon { av1, encoding: vsf::visual::Encoding::Gamma2Tanh, primaries: None };
        let c = fgtw::release::sign_release(unsigned(&decl, [5; 32], None, None, Some(&icon), &key.public(), &code, 9).unwrap(), &key).unwrap();
        let hp = crate::icon_hp(&c).unwrap().unwrap();
        (c, icon, hp)
    }

    /// The fetch run against a device that holds `c`, answering the head whole (the fleet's piece, 2^16 bytes, as the stower's own read of a capsule's head is) and each ask after it with up to `piece` bytes from its offset; the asks made, and how it ended.
    fn run(c: &[u8], want: Hp, piece: usize) -> (Vec<u64>, Step) {
        let mut a = Ahead::new(want);
        let mut asks = alloc::vec![0u64];
        loop {
            let at = *asks.last().unwrap() as usize;
            let n = if at == 0 { 1 << 16 } else { piece };
            match a.piece(at as u64, c.len() as u64, &c[at..c.len().min(at + n)]) {
                Step::Ask(next) => asks.push(next),
                end => return (asks, end),
            }
        }
    }

    /// The icon comes whole and checked whatever the pieces' size, from a capsule whose section lies past its head and from one whose head holds it all; only the head and the section's own bytes are asked for.
    #[test]
    fn the_icon_comes_alone_and_checked() {
        for (code_len, av1_len) in [(200_000, 150_000), (256, 300), (70_000, 40)] {
            let (c, icon, hp) = capsule(code_len, av1_len);
            let (at, len) = crate::icon_span(&c[..c.len().min(1 << 16)]).unwrap().unwrap();
            for piece in [1 << 16, 1000, 4096] {
                let (asks, end) = run(&c, hp, piece);
                assert!(end == Step::Icon(icon.clone()), "code {code_len} icon {av1_len} piece {piece}");
                // The head once, then the section from its own start (or from where the head left it), never the code between.
                assert_eq!(asks[0], 0);
                assert!(asks[1..].iter().all(|&o| o >= at as u64 && o < (at + len) as u64), "asks {asks:?} outside the section {at}+{len}");
                assert!(asks.len() <= 2 + len / piece, "{} asks", asks.len());
            }
        }
    }

    /// Another icon than the list names, a byte changed on the way, or a capsule with none: refused.
    #[test]
    fn anything_but_the_named_icon_is_refused() {
        let (c, _, hp) = capsule(100_000, 20_000);
        let (other, _, other_hp) = capsule(100_000, 20_001);
        assert_ne!(hp, other_hp);
        assert_eq!(run(&other, hp, 1 << 16).1, Step::Refused("not the icon the person's list names"));
        let (at, len) = crate::icon_span(&c[..1 << 16]).unwrap().unwrap();
        let mut bad = c.clone();
        bad[at + len / 2] ^= 1;
        assert!(matches!(run(&bad, hp, 1 << 16).1, Step::Refused(_)));
        // No icon in the capsule.
        let key = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
        let decl = Decl { name: String::from("Clock"), wants: Vec::new(), marks: alloc::vec::Vec::new() };
        let code = Code { image: &[7u8; 256], masked: true, text: Some(128), fixed: None, bti: false };
        let none = fgtw::release::sign_release(unsigned(&decl, [5; 32], None, None, None, &key.public(), &code, 9).unwrap(), &key).unwrap();
        assert_eq!(run(&none, hp, 1 << 16).1, Step::Refused("that capsule carries no icon"));
    }

    /// A sender's numbers that do not hold together are refused before anything is read by them.
    #[test]
    fn a_senders_numbers_are_checked() {
        let (c, _, hp) = capsule(100_000, 20_000);
        let head = &c[..1 << 16];
        let (at, len) = crate::icon_span(head).unwrap().unwrap();
        // A whole length short of the section's end.
        assert_eq!(Ahead::new(hp).piece(0, (at + len - 1) as u64, head), Step::Refused("an icon section past the capsule's end"));
        // A first piece that is not the head, and an empty one.
        assert!(matches!(Ahead::new(hp).piece(5, c.len() as u64, head), Step::Refused(_)));
        assert!(matches!(Ahead::new(hp).piece(0, c.len() as u64, &[]), Step::Refused(_)));
        // After the head: another offset, or another whole length.
        let mut a = Ahead::new(hp);
        assert_eq!(a.piece(0, c.len() as u64, head), Step::Ask(at as u64));
        assert!(matches!(a.piece(at as u64 + 1, c.len() as u64, &c[at + 1..]), Step::Refused(_)));
        let mut a = Ahead::new(hp);
        a.piece(0, c.len() as u64, head);
        assert!(matches!(a.piece(at as u64, c.len() as u64 + 1, &c[at..]), Step::Refused(_)));
    }
}
