//! The walker over one sealed 4 KiB block: the seal, the schema name, then the flat name and value pairs up to the zero padding.
//!
//! The engine reads the same bytes with `vsf::parse`, which allocates; this reads them in place.
//! Every byte of a block is external input (read from storage, and its seal is an unkeyed hash anyone can compute), so every position and length is held to the block before it is used.
//! The reader's one invariant: `at` is never past the end of `data`.
//!
//! Value types read: `u` (the boolean forms and the sized forms 3 to 7), `hp` and `hb`, the signature types `ge gm gf gs gd gp`, `e6`, and `v`.
//! Those are every type the engine writes into a root entry, a spine entry and a furrow.
//! A block holding a value of any other type is refused whole, where the engine's reader would step over an unknown field of any VSF type: a field of a new type added to these documents is a change the seed must learn before it reads such an entry.

/// One block, 4 KiB.
pub const BLOCK: usize = 1 << 12;
pub type Block = [u8; BLOCK];

/// "RÅ<": the only magic.
pub const MAGIC: [u8; 4] = [0x52, 0xC3, 0x85, 0x3C];

/// Where a sealed block's body starts: the magic (4), `hp` with its length and 32 bytes (36), `>` (1).
pub const BODY: usize = 41;

/// The bytes the seal covers, or None for a block that is not sealed.
/// The header of a block that can pass is fixed bytes: `h p 3 31`, the hash, `>`; the one canonical way to write a 32-byte `hp`, and a seal of any other length cannot equal a BLAKE3.
pub fn sealed(block: &Block) -> Option<&[u8]> {
    if block[..4] != MAGIC || block[4..8] != [b'h', b'p', b'3', 31] || block[40] != b'>' {
        return None;
    }
    let body = &block[BODY..];
    if blake3::hash(body).as_bytes()[..] != block[8..40] {
        return None;
    }
    Some(body)
}

/// One value, borrowed from the block. A slice comes with the position of its first byte in the block.
#[derive(Clone, Copy)]
pub enum Value<'a> {
    /// An unsigned that fits 64 bits (a boolean reads as 0 or 1).
    Unsigned(u64),
    /// A 128-bit unsigned that does not fit 64: well formed, and no number to any field here.
    Wide,
    /// A hash: its letter (`p` or `b`) and its bytes.
    Hash(u8, &'a [u8]),
    /// A signature: its letter, its bytes, where they start.
    Signature(u8, &'a [u8], usize),
    /// Eagle time, the 64-bit form.
    Time,
    /// A wrapped value (`v`): its bytes, where they start.
    Wrapped(&'a [u8], usize),
}

/// A cursor over a block's bytes.
#[derive(Clone, Copy)]
pub struct Fields<'a> {
    data: &'a [u8],
    at: usize,
    /// Set when the bytes at the cursor were not a well-formed pair: the block is refused.
    pub malformed: bool,
}

impl<'a> Fields<'a> {
    /// The pairs of a sealed block of schema `schema`, or None when the block is unsealed or of another schema.
    pub fn open(block: &'a Block, schema: &[u8]) -> Option<Fields<'a>> {
        sealed(block)?;
        let mut f = Fields { data: &block[..], at: BODY, malformed: false };
        if f.name()? != schema {
            return None;
        }
        Some(f)
    }

    /// Where the cursor stands in the block: the first byte of the next pair, or of the padding after the last.
    pub fn position(&self) -> usize {
        self.at
    }

    /// A cursor at the end of a block: it yields nothing.
    pub fn ended(block: &'a Block) -> Fields<'a> {
        Fields { data: &block[..], at: BLOCK, malformed: false }
    }

    fn byte(&mut self) -> Option<u8> {
        // WHY: the cursor may stand at the block's end after a value that ran to the last byte. PROOF: `get` refuses that read, where an index would panic the seed on a crafted block.
        let b = *self.data.get(self.at)?;
        self.at += 1;
        Some(b)
    }

    /// The next `n` bytes and where they start.
    fn take(&mut self, n: u64) -> Option<(&'a [u8], usize)> {
        // WHY: `n` is a length read from the block. PROOF: `at` is at most the block's length (the invariant), so the subtraction cannot wrap, and a length above what is left would slice past the block.
        if n > (self.data.len() - self.at) as u64 {
            return None;
        }
        let start = self.at;
        self.at += n as usize;
        Some((&self.data[start..self.at], start))
    }

    /// A bare EWE unsigned: a marker `3` to `6` and that many big-endian bytes, canonical (the narrowest marker that holds the value), as vsf's `read_uint` holds every length.
    /// Marker `7` is refused: a canonical 128-bit value is above 2^64, and no length in a 4 KiB block is.
    fn ewe(&mut self) -> Option<u64> {
        let marker = self.byte()?;
        if !(b'3'..=b'6').contains(&marker) {
            return None;
        }
        let width = 1u64 << (marker - b'3');
        let (bytes, _) = self.take(width)?;
        let mut v = 0u64;
        for &b in bytes {
            v = v << 8 | b as u64;
        }
        if marker > b'3' && v >> (width * 4) == 0 {
            return None;
        }
        Some(v)
    }

    /// A length stored as itself less one (hashes, signatures).
    fn ewe_plus_one(&mut self) -> Option<u64> {
        // WHY: the stored value is from the block. PROOF: 2^64 - 1 plus one wraps to a length of zero; `checked_add` refuses it, as vsf's `decode_len_minus_one` does.
        self.ewe()?.checked_add(1)
    }

    /// A `d` value: an ASCII name.
    fn name(&mut self) -> Option<&'a [u8]> {
        if self.byte()? != b'd' {
            return None;
        }
        let n = self.ewe()?;
        let (bytes, _) = self.take(n)?;
        if !bytes.is_ascii() {
            return None;
        }
        Some(bytes)
    }

    fn value(&mut self) -> Option<Value<'a>> {
        match self.byte()? {
            b'u' => {
                let marker = self.byte()?;
                let width = match marker {
                    0 => return Some(Value::Unsigned(0)),
                    255 => return Some(Value::Unsigned(1)),
                    b'0' => {
                        return match self.byte()? {
                            0 => Some(Value::Unsigned(0)),
                            255 => Some(Value::Unsigned(1)),
                            _ => None,
                        };
                    }
                    b'3'..=b'7' => 1u64 << (marker - b'3'),
                    _ => return None,
                };
                let (bytes, _) = self.take(width)?;
                let mut v = 0u128;
                for &b in bytes {
                    v = v << 8 | b as u128;
                }
                Some(if v >> 64 == 0 { Value::Unsigned(v as u64) } else { Value::Wide })
            }
            b'h' => {
                let kind = self.byte()?;
                if kind != b'p' && kind != b'b' {
                    return None;
                }
                let n = self.ewe_plus_one()?;
                Some(Value::Hash(kind, self.take(n)?.0))
            }
            b'g' => {
                let kind = self.byte()?;
                if !matches!(kind, b'e' | b'm' | b'f' | b's' | b'd' | b'p') {
                    return None;
                }
                let n = self.ewe_plus_one()?;
                let (bytes, start) = self.take(n)?;
                Some(Value::Signature(kind, bytes, start))
            }
            b'e' => {
                if self.byte()? != b'6' {
                    return None;
                }
                self.take(8)?;
                Some(Value::Time)
            }
            b'v' => {
                self.byte()?;
                // The length is in bits; the bytes are the bits rounded up, by a division that cannot wrap.
                let n = self.ewe()?.div_ceil(8);
                let (bytes, start) = self.take(n)?;
                Some(Value::Wrapped(bytes, start))
            }
            _ => None,
        }
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (&'a [u8], Value<'a>);

    /// The next pair, or None at the padding (the first byte that is not `d`), at the block's end, or at bytes that are no pair (`malformed` set).
    fn next(&mut self) -> Option<Self::Item> {
        // WHY: the last value may end at the block's last byte. PROOF: `get` answers None there, and the walk ends as it does at padding.
        if self.malformed || self.data.get(self.at) != Some(&b'd') {
            return None;
        }
        let pair = self.name().and_then(|n| Some((n, self.value()?)));
        self.malformed = pair.is_none();
        pair
    }
}
