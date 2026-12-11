//! The descriptors a texture instruction reads (owner, 2026-12-10: "we need the sampler anyways, I just do not want any polygonal floating point triangle raster disaster", "the sampler needs figured out"): a job's resource table, a texture, its plane and a sampler, as the words the texture unit takes them in.
//!
//! What a `TEX_SINGLE` or `TEX_FETCH` reads, from the job down (Mesa's panvk, which is where every layout here comes from, each citing its lines of genxml/v11.xml):
//! - the job's resource table (the command stream's SRT register, [`srt`]): entries of [`ENTRY`] bytes, each a table of descriptors by its address and its size.
//! - a descriptor table: descriptors of [`DESC`] bytes, a texture or a sampler each, named by the instruction's handle (`tex_handle`: a table and an index for the texture, a table and an index for the sampler).
//! - the texture ([`Texture`]): its format and size, and the address of its planes, one descriptor a level and a layer; a 2D texture of one level has one.
//! - the plane ([`Plane`]): where the texels are, and the bytes from one row to the next.
//! - the sampler ([`Sampler`]): the filter, what a place off the edge reads, and whether the coordinates run 0 to 1 or in texels.
//!
//! Nothing here draws a triangle: the texture unit is a message from a compute kernel's instruction, as the load/store unit is, and reads memory thru the job's own address space.
//! Only what a 2D texture of one level in rows needs is here, in the two formats the owner's values come in (16 bits a channel, one channel or four).
//! Each descriptor packs ([`Texture::words`]) and reads back ([`Texture::read`]): the emulator (sim.rs) reads what a kernel's client wrote with the same code that wrote it, so the two cannot differ in a field's place.
//! Not yet run on the device.

/// The bytes of a descriptor (a texture, a plane, a sampler): 8 words, aligned to 32 bytes (v11.xml:1393, 1589, 1620).
pub const DESC: usize = 32;
/// The bytes of a resource table's entry: 4 words (v11.xml:2371).
pub const ENTRY: usize = 16;
/// The resource table's alignment (v11.xml:2371, `align="64"`): its low six bits carry the count of its entries (`srt`).
pub const TABLE_ALIGN: u64 = 64;

/// The descriptor's kind in its first four bits (v11.xml:42, "Descriptor Type").
const SAMPLER: u32 = 1;
const TEXTURE: u32 = 2;
const PLANE: u32 = 10;

/// A texture's texels.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    /// One channel of 16 bits, 0 to 65535 read as 0 to 1; green and blue read 0 and alpha 1.
    R16,
    /// Four channels of 16 bits each, red first, each 0 to 65535 read as 0 to 1.
    Rgba16,
}

impl Format {
    /// The bytes of a texel.
    pub const fn texel_bytes(self) -> u32 {
        match self {
            Format::R16 => 2,
            Format::Rgba16 => 8,
        }
    }
    /// The channels a texel stores.
    pub const fn channels(self) -> u32 {
        match self {
            Format::R16 => 1,
            Format::Rgba16 => 4,
        }
    }
    /// The texture's "Pixel Format" (22 bits): the component order, the format at bit 12 and sRGB at bit 20, none here (pan_format.h `MALI_PACK_FMT`).
    /// R16 UNORM is format 164 in the order RGB1, 16 (pan_format.c:470 names R001, which v9 and later take as RGB1, pan_format.h:320); RGBA16 UNORM is format 188 in the order RGBA, 0 (pan_format.c:513; v11.xml:219, 239, 291).
    const fn pixel(self) -> u32 {
        match self {
            Format::R16 => 16 | 164 << 12,
            Format::Rgba16 => 188 << 12,
        }
    }
    /// The plane's "Clump Format": RAW16 for 2 bytes a texel, RAW64 for 8 (v11.xml:1443; pan_texture.c `pan_clump_format`, a format with no special clump is raw by its size).
    const fn clump(self) -> u32 {
        match self {
            Format::R16 => 1,
            Format::Rgba16 => 3,
        }
    }
}

/// What a sample off the texture's edge reads (v11.xml:461, "Wrap Mode").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wrap {
    /// The texture again, over and over.
    Repeat = 8,
    /// The edge's own texel.
    Edge = 9,
    /// The texture mirrored, then again.
    Mirror = 12,
}

impl Wrap {
    /// Texel `i` of `n` along one way as this wrap reads it.
    /// WHY the clamp in `Edge`: it is the wrap itself, the texture unit's rule for a place off the texture (the edge's own texel), not a guard on an index.
    pub const fn texel(self, i: i64, n: i64) -> i64 {
        match self {
            Wrap::Repeat => i.rem_euclid(n),
            Wrap::Edge => {
                if i < 0 {
                    0
                } else if i >= n {
                    n - 1
                } else {
                    i
                }
            }
            Wrap::Mirror => {
                let m = i.rem_euclid(2 * n);
                if m >= n { 2 * n - 1 - m } else { m }
            }
        }
    }
}

/// A place along a texture given in 2^-12 of a texel, in the 2^-8 of a texel the filter works in: to the nearest, a tie to the even one, for a linear filter (the sampler's "round to nearest even"); down for a nearest one.
/// The emulator's model (sim.rs) and a CPU's reference for the device share it; the precision is Mesa's account (panvk_vX_sampler.c:120-124), and the Pro's ramp agreed with it at every one of 2^12 places (2026-12-10: 257 values, the changes at 9, 24, 41, 56).
pub const fn fixed(p: i64, nearest: bool) -> i64 {
    let (q, r) = (p >> 4, p & 15);
    if nearest { q } else { q + (r > 8 || (r == 8 && q & 1 == 1)) as i64 }
}

/// A 16-bit channel as the f32 a texture instruction gives: 0 to 65535 as 0 to 1.
pub fn unorm(v: u16) -> f32 {
    (v as f64 / 65535.) as f32
}

/// A nearest sample at the place (`fx`, `fy`) in 2^-8 of a texel (`fixed`) of a texture of `size` texels: the texel it falls in, `texel(x, y)` its four channels (the ones its format has none of as the texture's order gives them: 0, and 65535 for alpha).
pub fn nearest(fx: i64, fy: i64, size: (i64, i64), wrap: Wrap, texel: impl Fn(i64, i64) -> [u16; 4]) -> [f32; 4] {
    texel(wrap.texel(fx >> 8, size.0), wrap.texel(fy >> 8, size.1)).map(unorm)
}

/// A linear sample at the place (`fx`, `fy`) in 2^-8 of a texel: the four texels whose centres lie round it, half a texel back, each weighed by a whole number of 256ths, the four summing to 256; the sum exact and rounded once to f32.
/// The weights are the Pro's (Mali-G715, 2026-12-10), not the two fractions' products: the far texel's is the product of the fractions rounded to 8 bits, a half up, and the other three are what keeps each fraction's own sum (the two right texels' weights sum to `a`, the two lower ones' to `b`).
/// How that was found: gputest's input 17 put a 64 by 64 gradient thru the Pro's sampler at 2^14 places and counted against exact products 11153 places apart, the most by 33257 of 2^24, the first at 388 (15639, 34761 and 1 with repeat in normalized coordinates); of the rules tried on the host this one alone gives those six numbers (tests/tex.rs `the_weights_are_the_pros`; rounding the product to even gives 34762 for the fifth).
/// With one fraction 0 the weights are the other's 8 bits themselves, which is why a ramp along one axis could not show it.
/// Run again on the Pro with this rule (2026-12-11, forge 697e94a9), the gradient's 2^14 places were this function's to the bit, with edge in texels and with repeat in normalized coordinates.
pub fn linear(fx: i64, fy: i64, size: (i64, i64), wrap: Wrap, texel: impl Fn(i64, i64) -> [u16; 4]) -> [f32; 4] {
    let (fx, fy) = (fx - 128, fy - 128);
    let (x, y, a, b) = (fx >> 8, fy >> 8, (fx & 255) as u64, (fy & 255) as u64);
    let (x0, x1, y0, y1) = (wrap.texel(x, size.0), wrap.texel(x + 1, size.0), wrap.texel(y, size.1), wrap.texel(y + 1, size.1));
    let (t00, t10, t01, t11) = (texel(x0, y0), texel(x1, y0), texel(x0, y1), texel(x1, y1));
    // The far texel's weight; never more than either fraction (a * b + 128 is at most 255 * a + 128, under 256 * (a + 1)), and 256 + w is never less than a + b ((256 - a) * (256 - b) is not negative), so the three differences below are whole numbers from 0.
    let w = (a * b + 128) >> 8;
    core::array::from_fn(|i| {
        let sum = t00[i] as u64 * (256 + w - a - b) + t10[i] as u64 * (a - w) + t01[i] as u64 * (b - w) + t11[i] as u64 * w;
        (sum as f64 / (256. * 65535.)) as f32
    })
}

/// The resource table as the command stream's SRT register names it: its address with the count of its entries in the low six bits (panvk_vX_cmd_desc_state.c:272, `ptr.gpu | res_count`).
pub const fn srt(table: u64, entries: u32) -> u64 {
    // WHY: the count shares the address's low six bits, which an aligned address leaves zero; a table off its alignment or a count of 64 would name another table or another count.
    assert!(table % TABLE_ALIGN == 0 && entries < TABLE_ALIGN as u32, "valhall: a resource table is 64-aligned and has under 64 entries");
    table | entries as u64
}

/// A resource table's entry (v11.xml:2371-2375, "Resource"): a table of descriptors at `address`, `bytes` long; the address in 56 bits from word 0, "contains descriptors" at word 1 bit 24, the size in words 2 and 3.
/// An entry of no bytes says it holds no descriptors, as Mesa writes an unused one (panvk_vX_cmd_desc_state.c:262-266).
pub const fn entry(address: u64, bytes: u64) -> [u32; 4] {
    // WHY: the address field is 56 bits; a wider one would set the flag beside it.
    assert!(address >> 56 == 0, "valhall: a descriptor table's address has 56 bits");
    [address as u32, (address >> 32) as u32 | ((bytes > 0) as u32) << 24, bytes as u32, (bytes >> 32) as u32]
}

/// An entry read: the table's address and its bytes, or None for one that holds no descriptors.
pub const fn entry_read(w: [u32; 4]) -> Option<(u64, u64)> {
    if w[1] >> 24 & 1 == 0 {
        return None;
    }
    Some((w[0] as u64 | ((w[1] & 0xFF_FFFF) as u64) << 32, w[2] as u64 | (w[3] as u64) << 32))
}

/// A 2D texture of one level and one layer (v11.xml:1589-1607, "Texture"; filled as pan_texture.c:1315-1338 fills it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Texture {
    pub format: Format,
    /// Texels across and down, 1 to 65536 each.
    pub width: u32,
    pub height: u32,
    /// The address of its one plane descriptor ([`Plane`]).
    pub plane: u64,
}

impl Texture {
    /// The descriptor's words.
    /// - word 0: the kind (texture, 2) at bit 0, the dimension at bit 4 (2D, 2: v11.xml:453), the pixel format at bit 10.
    /// - word 1: the width less one at bit 0, the height less one at bit 16.
    /// - word 2: the swizzle at bit 0, three bits a channel (red 0, green 1, blue 2, alpha 3: each channel its own); "texel interleave" at bit 12 clear, the texels being in rows (pan_texture.c:1327); the levels less one at bit 16, 0.
    /// - word 3: the least and the most level of detail and the sample count's log 2, all 0.
    /// - words 4 and 5: the planes' address. Word 6: the array's layers less one, 0. Word 7: the depth less one, 0.
    pub const fn words(&self) -> [u32; 8] {
        // WHY: each size is stored less one in 16 bits; 0 would store 65535 and anything past 65536 would spill into the field beside it.
        assert!(self.width >= 1 && self.width <= 1 << 16 && self.height >= 1 && self.height <= 1 << 16, "valhall: a texture is 1 to 65536 texels each way");
        [TEXTURE | 2 << 4 | self.format.pixel() << 10, (self.width - 1) | (self.height - 1) << 16, 1 << 3 | 2 << 6 | 3 << 9, 0, self.plane as u32, (self.plane >> 32) as u32, 0, 0]
    }

    /// The descriptor read back, or what about it is not one this module writes.
    /// WHY every check: the words are whatever a kernel's client left in its memory, and a field read past what this module writes would be taken for one it does.
    pub fn read(w: [u32; 8]) -> Result<Texture, &'static str> {
        if w[0] & 15 != TEXTURE {
            return Err("not a texture descriptor");
        }
        if w[0] >> 4 & 7 != 2 {
            return Err("a texture that is not 2D");
        }
        let format = match w[0] >> 10 {
            p if p == Format::R16.pixel() => Format::R16,
            p if p == Format::Rgba16.pixel() => Format::Rgba16,
            _ => return Err("a texture format that is neither R16 nor RGBA16"),
        };
        if w[2] != (1 << 3 | 2 << 6 | 3 << 9) || w[3] != 0 || w[6] != 0 || w[7] != 0 {
            return Err("a texture with levels, layers, depth, a swizzle or interleaved texels");
        }
        Ok(Texture { format, width: (w[1] & 0xFFFF) + 1, height: (w[1] >> 16) + 1, plane: w[4] as u64 | (w[5] as u64) << 32 })
    }
}

/// A texture's plane, its texels in rows (v11.xml:1620-1633, "Generic Plane"; filled as pan_texture.c:451-460 fills it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Plane {
    pub format: Format,
    pub width: u32,
    pub height: u32,
    /// The bytes from a row's first texel to the next row's, under 2^27 and at least a row's own.
    pub row_bytes: u32,
    /// The address of the first texel, in the job's address space, 48 bits.
    pub texels: u64,
}

impl Plane {
    /// The plane's bytes: every row at its stride.
    pub const fn bytes(&self) -> u64 {
        self.row_bytes as u64 * self.height as u64
    }

    /// The descriptor's words.
    /// - word 0: the kind (plane, 10) at bit 0, the plane type at bit 4 (generic, 1: v11.xml:1423), the clump ordering at bit 8 (linear, 2: v11.xml:1434), the clump format at bit 24.
    /// - word 1: the plane's bytes, their bits from 32 up in word 3 from bit 16.
    /// - words 2 and 3: the texels' address, 48 bits.
    /// - word 4: the row stride in bytes, 27 bits. The slice stride (word 6, its high bits in word 4 from bit 27) is 0 for a 2D plane of one sample a texel (pan_texture.c:421-424).
    /// - word 7: the width less one at bit 0, the height less one at bit 16.
    pub const fn words(&self) -> [u32; 8] {
        // WHY: the sizes as a texture's; the stride has 27 bits and a row shorter than its texels would have the next row's texels read as this one's; the address has 48 bits, with the size's high bits beside them.
        assert!(self.width >= 1 && self.width <= 1 << 16 && self.height >= 1 && self.height <= 1 << 16, "valhall: a plane is 1 to 65536 texels each way");
        assert!(self.row_bytes < 1 << 27 && self.row_bytes >= self.width * self.format.texel_bytes(), "valhall: a plane's row stride is under 2^27 bytes and holds the row");
        assert!(self.texels >> 48 == 0, "valhall: a plane's address has 48 bits");
        let bytes = self.bytes();
        [PLANE | 1 << 4 | 2 << 8 | self.format.clump() << 24, bytes as u32, self.texels as u32, (self.texels >> 32) as u32 | ((bytes >> 32) as u32) << 16, self.row_bytes, 0, 0, (self.width - 1) | (self.height - 1) << 16]
    }

    /// The descriptor read back, or what about it is not one this module writes.
    /// WHY every check: the words are whatever a kernel's client left in its memory, and a field read past what this module writes would be taken for one it does.
    pub fn read(w: [u32; 8]) -> Result<Plane, &'static str> {
        if w[0] & 15 != PLANE {
            return Err("not a plane descriptor");
        }
        if w[0] >> 4 & 15 != 1 || w[0] >> 8 & 15 != 2 {
            return Err("a plane that is not generic with its texels in rows");
        }
        let format = match w[0] >> 24 {
            1 => Format::R16,
            3 => Format::Rgba16,
            _ => return Err("a plane whose clump is neither RAW16 nor RAW64"),
        };
        let p = Plane { format, width: (w[7] & 0xFFFF) + 1, height: (w[7] >> 16) + 1, row_bytes: w[4] & ((1 << 27) - 1), texels: w[2] as u64 | ((w[3] & 0xFFFF) as u64) << 32 };
        if p.row_bytes < p.width * format.texel_bytes() {
            return Err("a plane whose row stride is shorter than its row");
        }
        if w[1] as u64 | ((w[3] >> 16) as u64) << 32 != p.bytes() || w[4] >> 27 != 0 || w[5] != 0 || w[6] != 0 {
            return Err("a plane whose size is not its rows', or with a slice stride");
        }
        Ok(p)
    }
}

/// A sampler (v11.xml:1393-1420, "Sampler"; filled as panvk_vX_sampler.c:112-170 fills it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sampler {
    /// The texel the place falls in, alone; otherwise the four round it, weighed by how near each is.
    pub nearest: bool,
    pub wrap: Wrap,
    /// The coordinates run 0 to 1 across the texture; otherwise they are in texels.
    pub normalized: bool,
}

impl Sampler {
    /// The descriptor's words.
    /// - word 0: the kind (sampler, 1) at bit 0; the reduction at bit 4, the average, 0; the wrap along R, T and S at bits 8, 12 and 16; "round to nearest even" at bit 21, set but for a nearest filter (panvk_vX_sampler.c:120-136: with it a nearest read takes the top 2^-9 of a texel as the next one); seamless cube at bit 23, the default; normalized coordinates at bit 25; nearest when minifying and when magnifying at bits 27 and 28; the mipmap mode at bit 30, nearest, 0 (there is one level).
    /// - word 1: the least and most level of detail, 0, and no compare. Word 2: no bias, anisotropy of one (stored less one). Words 4 to 7: the border's colour, read by no wrap here.
    pub const fn words(&self) -> [u32; 8] {
        let wrap = self.wrap as u32;
        let near = self.nearest as u32;
        [SAMPLER | wrap << 8 | wrap << 12 | wrap << 16 | (1 - near) << 21 | 1 << 23 | (self.normalized as u32) << 25 | near << 27 | near << 28, 0, 0, 0, 0, 0, 0, 0]
    }

    /// The descriptor read back, or what about it is not one this module writes.
    /// WHY every check: the words are whatever a kernel's client left in its memory, and a field read past what this module writes would be taken for one it does.
    pub fn read(w: [u32; 8]) -> Result<Sampler, &'static str> {
        if w[0] & 15 != SAMPLER {
            return Err("not a sampler descriptor");
        }
        let wrap = match w[0] >> 16 & 15 {
            8 => Wrap::Repeat,
            9 => Wrap::Edge,
            12 => Wrap::Mirror,
            _ => return Err("a sampler whose wrap is not repeat, edge or mirror"),
        };
        let s = Sampler { nearest: w[0] >> 27 & 1 == 1, wrap, normalized: w[0] >> 25 & 1 == 1 };
        if w != s.words() {
            return Err("a sampler with a field this module does not write");
        }
        Ok(s)
    }
}
