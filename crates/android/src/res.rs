//! An APK's resource table (resources.arsc, AOSP's ResourceTypes.h): its value strings, each package's types, and every entry of every configuration, read in place from the table's bytes; and the choice of an entry's configuration for this device (docs/APK.md "Resources").
//!
//! The table is the APK's, untrusted: every offset, size, count and index is checked against the bytes before it is read, and a malformed table is refused with the reason, never patched over.
//! A resource id is 0xPPTTEEEE: the package (0x7f the app's, 0x01 the platform's, which ferros does not hold yet), the type (from 1), the entry.

use alloc::string::String;
use alloc::vec::Vec;

const RES_STRING_POOL: u16 = 0x0001;
const RES_TABLE: u16 = 0x0002;
const RES_TABLE_PACKAGE: u16 = 0x0200;
const RES_TABLE_TYPE: u16 = 0x0201;
/// A string pool's flag: its strings are UTF-8 (else UTF-16).
const UTF8: u32 = 1 << 8;
/// A type chunk's flags: its entries are sparse (index, offset pairs); its offsets are 16 bits (in fours, 0xFFFF none).
const SPARSE: u8 = 0x01;
const OFFSET16: u8 = 0x02;
/// An entry's flags: a map (a style, an attribute's, a plural's: a parent and named values); compact (its value in the entry itself).
const FLAG_COMPLEX: u16 = 0x0001;
const FLAG_COMPACT: u16 = 0x0008;
/// No entry in this configuration.
const NO_ENTRY: u32 = u32::MAX;

/// A Res_value's types (ResourceTypes.h).
pub const TYPE_NULL: u8 = 0x00;
pub const TYPE_REFERENCE: u8 = 0x01;
pub const TYPE_ATTRIBUTE: u8 = 0x02;
pub const TYPE_STRING: u8 = 0x03;
pub const TYPE_FLOAT: u8 = 0x04;
pub const TYPE_DIMENSION: u8 = 0x05;
pub const TYPE_FRACTION: u8 = 0x06;
pub const TYPE_INT_DEC: u8 = 0x10;
pub const TYPE_INT_HEX: u8 = 0x11;
pub const TYPE_INT_BOOLEAN: u8 = 0x12;
pub const TYPE_FIRST_COLOR: u8 = 0x1c;
pub const TYPE_LAST_COLOR: u8 = 0x1f;

/// A typed value: its type (`TYPE_*`) and its 32 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Value {
    pub ty: u8,
    pub data: u32,
}

/// An entry: a simple value, or a map (a style's parent and its (attribute id, value) items).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Simple(Value),
    Map { parent: u32, items: Vec<(u32, Value)> },
}

/// A bounds-checked little-endian reader: every read past the end is a refusal naming where it stopped.
#[derive(Clone, Copy)]
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn slice(&self, at: usize, len: usize) -> Result<&'a [u8], String> {
        // WHY: `at` and `len` are the table's own offsets and sizes (untrusted); a range past the end is a malformed table.
        at.checked_add(len).and_then(|e| self.0.get(at..e)).ok_or_else(|| alloc::format!("resources.arsc: {len} bytes at G#{at:X} run past its end (G#{:X})", self.0.len()))
    }
    fn u8(&self, at: usize) -> Result<u8, String> {
        Ok(self.slice(at, 1)?[0])
    }
    fn u16(&self, at: usize) -> Result<u16, String> {
        let s = self.slice(at, 2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }
    fn u32(&self, at: usize) -> Result<u32, String> {
        let s = self.slice(at, 4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
}

/// A chunk's (type, header size, size) at `at`, its whole extent checked to lie in the bytes and its header inside it.
fn chunk(r: Reader, at: usize) -> Result<(u16, usize, usize), String> {
    let (ty, header, size) = (r.u16(at)?, r.u16(at + 2)? as usize, r.u32(at + 4)? as usize);
    if header < 8 || header > size {
        return Err(alloc::format!("resources.arsc: a chunk at G#{at:X} with a header of {header} bytes in {size}"));
    }
    r.slice(at, size)?;
    Ok((ty, header, size))
}

/// A string pool, read in place: its strings' offsets and their encoding.
#[derive(Clone, Copy)]
pub struct Pool<'a> {
    r: Reader<'a>,
    count: usize,
    offsets: usize,
    strings: usize,
    utf8: bool,
}

impl<'a> Pool<'a> {
    fn at(r: Reader<'a>, at: usize) -> Result<Pool<'a>, String> {
        let (ty, header, _) = chunk(r, at)?;
        if ty != RES_STRING_POOL {
            return Err(alloc::format!("resources.arsc: no string pool at G#{at:X}"));
        }
        let count = r.u32(at + 8)? as usize;
        let flags = r.u32(at + 16)?;
        let strings = at + r.u32(at + 20)? as usize;
        // The offsets table's whole extent, the pool's own claim.
        r.slice(at + header, count.checked_mul(4).ok_or("resources.arsc: a string count overflows")?)?;
        Ok(Pool { r, count, offsets: at + header, strings, utf8: flags & UTF8 != 0 })
    }

    /// A string pool chunk at `at` in `bytes` (a binary XML file's).
    pub fn read_at(bytes: &'a [u8], at: usize) -> Result<Pool<'a>, String> {
        Pool::at(Reader(bytes), at)
    }

    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// String `k` as UTF-16 code units (Java's form); a string past the pool is refused.
    pub fn units(&self, k: usize) -> Result<Vec<u16>, String> {
        if k >= self.count {
            return Err(alloc::format!("resources.arsc: string {k} of a pool of {}", self.count));
        }
        let r = self.r;
        let p = self.strings.checked_add(r.u32(self.offsets + 4 * k)? as usize).ok_or("resources.arsc: a string offset overflows")?;
        if self.utf8 {
            // Two lengths, each one byte or two (top bit set): the UTF-16 length, then the UTF-8 bytes.
            let mut q = p;
            let skip = |q: &mut usize| -> Result<usize, String> {
                let a = r.u8(*q)? as usize;
                *q += 1;
                if a & 0x80 != 0 {
                    let b = r.u8(*q)? as usize;
                    *q += 1;
                    Ok(((a & 0x7F) << 8) | b)
                } else {
                    Ok(a)
                }
            };
            skip(&mut q)?;
            let n = skip(&mut q)?;
            let bytes = r.slice(q, n)?;
            Ok(String::from_utf8_lossy(bytes).encode_utf16().collect())
        } else {
            let mut n = r.u16(p)? as usize;
            let mut q = p + 2;
            if n & 0x8000 != 0 {
                n = ((n & 0x7FFF) << 16) | r.u16(q)? as usize;
                q += 2;
            }
            let b = r.slice(q, 2 * n)?;
            Ok(b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect())
        }
    }

    /// String `k` as Rust's text.
    pub fn text(&self, k: usize) -> Result<String, String> {
        Ok(char::decode_utf16(self.units(k)?).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect())
    }
}

/// A configuration (ResTable_config's fields this reader matches on; 0 is "any" in each).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub language: [u8; 2],
    pub country: [u8; 2],
    pub orientation: u8,
    pub density: u16,
    pub sdk: u16,
    pub screen_layout: u8,
    pub ui_mode: u8,
    pub smallest_width_dp: u16,
    pub width_dp: u16,
    pub height_dp: u16,
}

/// The device a configuration is chosen for (`Device::choose`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device {
    pub language: [u8; 2],
    pub country: [u8; 2],
    /// 1 portrait, 2 landscape (ResTable_config's).
    pub orientation: u8,
    pub density: u16,
    pub sdk: u16,
    /// The night bits of uiMode: 0x10 not night, 0x20 night.
    pub night: u8,
    pub smallest_width_dp: u16,
    pub width_dp: u16,
    pub height_dp: u16,
}

/// uiMode's night bits; screenLayout's layout-direction bits (0x40 LTR, 0x80 RTL).
const UI_NIGHT_MASK: u8 = 0x30;
const UI_TYPE_MASK: u8 = 0x0F;
const LAYOUT_DIR_MASK: u8 = 0xC0;
const LAYOUT_DIR_RTL: u8 = 0x80;

impl Device {
    /// Whether every qualifier `c` sets fits this device (a configuration that fits may be chosen; one that does not never is).
    pub fn fits(&self, c: &Config) -> bool {
        (c.language == [0, 0] || c.language == self.language)
            && (c.country == [0, 0] || c.country == self.country)
            && (c.orientation == 0 || c.orientation == self.orientation)
            && (c.sdk == 0 || c.sdk <= self.sdk)
            && (c.ui_mode & UI_NIGHT_MASK == 0 || c.ui_mode & UI_NIGHT_MASK == self.night)
            // A UI type (car, television, watch, ...) other than the phone's own (1, normal) is not this device.
            && (c.ui_mode & UI_TYPE_MASK == 0 || c.ui_mode & UI_TYPE_MASK == 1)
            && (c.screen_layout & LAYOUT_DIR_MASK != LAYOUT_DIR_RTL)
            && (c.smallest_width_dp == 0 || c.smallest_width_dp <= self.smallest_width_dp)
            && (c.width_dp == 0 || c.width_dp <= self.width_dp)
            && (c.height_dp == 0 || c.height_dp <= self.height_dp)
    }

    /// Whether `a` is a better fit than `b` (both fit), by Android's order of precedence: the locale, the smallest width, the width, the height, the orientation, the night mode, the density (the nearest, a higher one before a lower at the same distance, as Android prefers scaling down), the SDK level.
    pub fn better(&self, a: &Config, b: &Config) -> bool {
        let rank = |c: &Config| -> [u32; 7] {
            [
                (c.language != [0, 0]) as u32 * 2 + (c.country != [0, 0]) as u32,
                u32::from(c.smallest_width_dp),
                u32::from(c.width_dp),
                u32::from(c.height_dp),
                (c.orientation != 0) as u32,
                (c.ui_mode & UI_NIGHT_MASK != 0) as u32,
                0,
            ]
        };
        let (ra, rb) = (rank(a), rank(b));
        if ra != rb {
            return ra > rb;
        }
        if a.density != b.density {
            let d = |c: &Config| -> (u32, u32) {
                // Any density (0) counts as the medium one, 160, as Android's does; a closer one wins, a higher one at the same distance.
                let x = if c.density == 0 { 160 } else { u32::from(c.density) };
                (x.abs_diff(u32::from(self.density)), u32::MAX - x)
            };
            return d(a) < d(b);
        }
        a.sdk > b.sdk
    }
}

/// One type chunk: a configuration and where its entries are.
#[derive(Clone, Copy)]
struct TypeChunk {
    config: Config,
    entries: usize,
    count: usize,
    flags: u8,
    offsets: usize,
}

/// One package: its id, its key strings, and per type id (from 1) its chunks.
struct Package<'a> {
    id: u8,
    /// Its name (the package's UTF-16 name in its header) and its type names' pool.
    name: String,
    type_names: Pool<'a>,
    keys: Pool<'a>,
    types: Vec<Vec<TypeChunk>>,
}

/// The table, read: its value strings and its packages.
pub struct Table<'a> {
    r: Reader<'a>,
    pub strings: Pool<'a>,
    packages: Vec<Package<'a>>,
}

/// A ResTable_config at `at` (its size first: older tables carry fewer fields, each missing field "any").
fn config(r: Reader, at: usize) -> Result<Config, String> {
    let size = r.u32(at)? as usize;
    r.slice(at, size)?;
    let f8 = |o: usize| if o < size { r.u8(at + o) } else { Ok(0) };
    let f16 = |o: usize| if o + 1 < size { r.u16(at + o) } else { Ok(0) };
    Ok(Config {
        language: [f8(8)?, f8(9)?],
        country: [f8(10)?, f8(11)?],
        orientation: f8(12)?,
        density: f16(14)?,
        sdk: f16(24)?,
        screen_layout: f8(28)?,
        ui_mode: f8(29)?,
        smallest_width_dp: f16(30)?,
        width_dp: f16(32)?,
        height_dp: f16(34)?,
    })
}

impl<'a> Table<'a> {
    /// The table in `bytes`: its header, its value strings, each package with its key strings and its type chunks.
    pub fn read(bytes: &'a [u8]) -> Result<Table<'a>, String> {
        let r = Reader(bytes);
        let (ty, header, size) = chunk(r, 0)?;
        if ty != RES_TABLE {
            return Err("resources.arsc: not a resource table".into());
        }
        let mut at = header;
        let mut strings = None;
        let mut packages = Vec::new();
        while at < size {
            let (ty, h, sz) = chunk(r, at)?;
            match ty {
                RES_STRING_POOL => strings = Some(Pool::at(r, at)?),
                RES_TABLE_PACKAGE => packages.push(Table::package(r, at, h, sz)?),
                _ => {}
            }
            at += sz;
        }
        let strings = strings.ok_or("resources.arsc: no value string pool")?;
        Ok(Table { r, strings, packages })
    }

    fn package(r: Reader<'a>, at: usize, header: usize, size: usize) -> Result<Package<'a>, String> {
        let id = r.u32(at + 8)? as u8;
        // The name: up to 128 UTF-16 units after the id, ended by a zero.
        let units: Vec<u16> = (0..128).map(|k| r.u16(at + 12 + 2 * k)).collect::<Result<_, _>>()?;
        let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        let name = String::from_utf16_lossy(&units[..end]);
        let type_names = Pool::at(r, at + r.u32(at + 8 + 4 + 256)? as usize)?;
        let keys = Pool::at(r, at + r.u32(at + 8 + 4 + 256 + 8)? as usize)?;
        let mut types: Vec<Vec<TypeChunk>> = Vec::new();
        let mut p = at + header;
        while p < at + size {
            let (ty, h, sz) = chunk(r, p)?;
            if ty == RES_TABLE_TYPE {
                let tid = r.u8(p + 8)? as usize;
                if tid == 0 {
                    return Err(alloc::format!("resources.arsc: a type chunk of type 0 at G#{p:X}"));
                }
                let flags = r.u8(p + 9)?;
                let count = r.u32(p + 12)? as usize;
                let entries = p + r.u32(p + 16)? as usize;
                let cfg = config(r, p + 20)?;
                // The offsets' whole extent, the chunk's claim.
                let per = if flags & (SPARSE | OFFSET16) != 0 && flags & SPARSE == 0 { 2 } else { 4 };
                r.slice(p + h, count.checked_mul(per).ok_or("resources.arsc: an entry count overflows")?)?;
                if types.len() < tid {
                    types.resize_with(tid, Vec::new);
                }
                types[tid - 1].push(TypeChunk { config: cfg, entries, count, flags, offsets: p + h });
            }
            // A type spec, the type and key pools, a library or overlay chunk: nothing this reader needs from them.
            p += sz;
        }
        Ok(Package { id, name, type_names, keys, types })
    }

    /// Entry `e`'s offset in chunk `t`, or None where the configuration has none.
    fn offset(&self, t: &TypeChunk, e: usize) -> Result<Option<usize>, String> {
        let r = self.r;
        if t.flags & SPARSE != 0 {
            // (entry index u16, offset in fours u16), sorted by index.
            let (mut lo, mut hi) = (0, t.count);
            while lo < hi {
                let mid = (lo + hi) >> 1;
                let idx = r.u16(t.offsets + 4 * mid)? as usize;
                if idx == e {
                    return Ok(Some(4 * r.u16(t.offsets + 4 * mid + 2)? as usize));
                }
                if idx < e { lo = mid + 1 } else { hi = mid }
            }
            return Ok(None);
        }
        if e >= t.count {
            return Ok(None);
        }
        if t.flags & OFFSET16 != 0 {
            let o = r.u16(t.offsets + 2 * e)?;
            return Ok((o != 0xFFFF).then_some(4 * o as usize));
        }
        let o = r.u32(t.offsets + 4 * e)?;
        Ok((o != NO_ENTRY).then_some(o as usize))
    }

    /// The entry at `at`: its key string's index and its value or map.
    fn entry_at(&self, at: usize) -> Result<(usize, Entry), String> {
        let r = self.r;
        let size = r.u16(at)? as usize;
        let flags = r.u16(at + 2)?;
        if flags & FLAG_COMPACT != 0 {
            // A compact entry: its key in the first half-word, its value's type in the flags' high byte, its data in the next word.
            return Ok((size, Entry::Simple(Value { ty: (flags >> 8) as u8, data: r.u32(at + 4)? })));
        }
        let key = r.u32(at + 4)? as usize;
        if flags & FLAG_COMPLEX == 0 {
            let v = at + size;
            return Ok((key, Entry::Simple(Value { ty: r.u8(v + 3)?, data: r.u32(v + 4)? })));
        }
        let parent = r.u32(at + 8)?;
        let n = r.u32(at + 12)? as usize;
        let mut items = Vec::with_capacity(n.min(1 << 10));
        let mut p = at + size;
        for _ in 0..n {
            let name = r.u32(p)?;
            items.push((name, Value { ty: r.u8(p + 4 + 3)?, data: r.u32(p + 4 + 4)? }));
            p += 12;
        }
        Ok((key, Entry::Map { parent, items }))
    }

    /// The package and type chunks of resource `id`, and its entry index.
    fn chunks(&self, id: u32) -> Option<(&Package<'a>, &Vec<TypeChunk>, usize)> {
        let (pkg, ty, e) = ((id >> 24) as u8, ((id >> 16) & 0xFF) as usize, (id & 0xFFFF) as usize);
        let p = self.packages.iter().find(|p| p.id == pkg)?;
        let list = p.types.get(ty.checked_sub(1)?)?;
        Some((p, list, e))
    }

    /// Every configuration resource `id` has an entry in, with the entry.
    pub fn entries(&self, id: u32) -> Result<Vec<(Config, Entry)>, String> {
        let Some((_, list, e)) = self.chunks(id) else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        for t in list {
            if let Some(o) = self.offset(t, e)? {
                out.push((t.config, self.entry_at(t.entries + o)?.1));
            }
        }
        Ok(out)
    }

    /// Resource `id`'s entry for `device`: the best fitting configuration's (`Device::better`), or None where no configuration fits.
    pub fn resolve(&self, id: u32, device: &Device) -> Result<Option<Entry>, String> {
        let mut best: Option<(Config, Entry)> = None;
        for (c, e) in self.entries(id)? {
            if !device.fits(&c) {
                continue;
            }
            match &best {
                Some((b, _)) if !device.better(&c, b) => {}
                _ => best = Some((c, e)),
            }
        }
        Ok(best.map(|(_, e)| e))
    }

    /// Resource `id`'s package name and type name (the package's type pool, by the type's number), or None for an id the table has no type for.
    pub fn package_name(&self, id: u32) -> Option<String> {
        self.chunks(id).map(|(p, _, _)| p.name.clone())
    }
    pub fn type_name(&self, id: u32) -> Result<Option<String>, String> {
        let Some((p, _, _)) = self.chunks(id) else { return Ok(None) };
        p.type_names.text(((id >> 16) & 0xFF) as usize - 1).map(Some)
    }
    /// The id of the resource named `entry` of type `ty` in package `package` (`Resources.getIdentifier`), or None: each type's entries searched by their key names (linear: an app asks for a handful of names).
    pub fn identifier(&self, package: &str, ty: &str, entry: &str) -> Result<Option<u32>, String> {
        for p in self.packages.iter().filter(|p| p.name == package) {
            for (t, list) in p.types.iter().enumerate() {
                if list.is_empty() || p.type_names.text(t)? != ty {
                    continue;
                }
                let count = list.iter().map(|c| c.count).max().unwrap_or(0);
                for e in 0..count {
                    let id = (u32::from(p.id) << 24) | (((t + 1) as u32) << 16) | e as u32;
                    if self.name(id)?.as_deref() == Some(entry) {
                        return Ok(Some(id));
                    }
                }
            }
        }
        Ok(None)
    }

    /// Resource `id`'s entry name (its key string), for messages and `getResourceEntryName`.
    pub fn name(&self, id: u32) -> Result<Option<String>, String> {
        let Some((p, list, e)) = self.chunks(id) else { return Ok(None) };
        for t in list {
            if let Some(o) = self.offset(t, e)? {
                let (key, _) = self.entry_at(t.entries + o)?;
                return p.keys.text(key).map(Some);
            }
        }
        Ok(None)
    }
}

/// A dimension's value in pixels (Res_value's complex: a unit in the low 4 bits, a radix in bits 4 and 5, a 24-bit mantissa above): px, dp and sp scaled by the device's density (and sp by the font scale, 1 here), pt, in and mm by its dots per inch.
pub fn dimension(data: u32, density: u16) -> f32 {
    let mantissa = (data & 0xFFFF_FF00) as i32 as f32;
    let shift = [8u32, 16, 24, 31][((data >> 4) & 3) as usize];
    let v = mantissa / (1u64 << shift) as f32;
    let dpi = f32::from(density);
    match data & 0xF {
        0 => v,
        1 | 2 => v * dpi / 160.,
        3 => v * dpi / 72.,
        4 => v * dpi,
        5 => v * dpi / 25.4,
        _ => v,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Google Keep's own table (the APK in ferros-ref, never in the repo; the test says so and passes where it is absent): every package and type read, and values aapt2's dump gives.
    #[test]
    fn keeps_table_reads() {
        let path = "/mnt/Harbor/ferros-ref/apk/keep-5.26.461/resources.arsc";
        let Ok(bytes) = std::fs::read(path) else {
            std::eprintln!("{path}: absent (unzip it from Keep's APK to run this test)");
            return;
        };
        let t = Table::read(&bytes).unwrap();
        assert!(t.strings.len() > 1000);
        // anim/abc_fade_in is a file: a string value naming it.
        let e = t.entries(0x7f01_0000).unwrap();
        assert!(!e.is_empty());
        let Entry::Simple(v) = &e[0].1 else { panic!("anim/abc_fade_in is a file") };
        assert_eq!(v.ty, TYPE_STRING);
        assert_eq!(t.strings.text(v.data as usize).unwrap(), "res/y4.xml");
        assert_eq!(t.name(0x7f01_0000).unwrap().as_deref(), Some("abc_fade_in"));
        // dimen/aag_appwidget_flower_toolbar_contained_center_button_min_size is 160dp (aapt2 dump).
        let d = Device { language: *b"en", country: *b"US", orientation: 1, density: 480, sdk: 34, night: 0x10, smallest_width_dp: 412, width_dp: 412, height_dp: 915 };
        let Some(Entry::Simple(v)) = t.resolve(0x7f07_0002, &d).unwrap() else { panic!("a dimension") };
        assert_eq!(v.ty, TYPE_DIMENSION);
        assert_eq!(dimension(v.data, 160), 160.);
        // color/aag_widget_adjusted_color_primary: by default a reference to color/gm3_default_color_primary, at night another, from v31 the platform's (0x0106003f, and night-v31's).
        let all = t.entries(0x7f06_0003).unwrap();
        assert_eq!(all.len(), 4);
        let Some(Entry::Simple(v)) = t.resolve(0x7f06_0003, &d).unwrap() else { panic!("a reference") };
        assert_eq!((v.ty, v.data), (TYPE_REFERENCE, 0x0106_003f));
        let old = Device { sdk: 30, ..d };
        let Some(Entry::Simple(v)) = t.resolve(0x7f06_0003, &old).unwrap() else { panic!("a reference") };
        assert_eq!(v.ty, TYPE_REFERENCE);
        assert_eq!(t.name(v.data).unwrap().as_deref(), Some("gm3_default_color_primary"));
        // Names both ways: the package's and the type's names, and getIdentifier's search.
        assert_eq!(t.package_name(0x7f01_0000).as_deref(), Some("com.google.android.keep"));
        assert_eq!(t.type_name(0x7f01_0000).unwrap().as_deref(), Some("anim"));
        assert_eq!(t.identifier("com.google.android.keep", "anim", "abc_fade_in").unwrap(), Some(0x7f01_0000));
        assert_eq!(t.identifier("com.google.android.keep", "anim", "no_such_name").unwrap(), None);
    }

    /// A dimension's units: 16dp at density 480 is 48 pixels; 12px is 12.
    #[test]
    fn dimensions_scale() {
        // 16 in radix 23p0 (shift 8), unit dp.
        let dp16 = (16 << 8) | 1;
        assert_eq!(dimension(dp16, 480), 48.);
        assert_eq!(dimension(12 << 8, 480), 12.);
    }

    /// A configuration fits where each of its qualifiers does; the closer density and the locale win.
    #[test]
    fn configurations_are_chosen_as_android_does() {
        let d = Device { language: *b"en", country: *b"US", orientation: 1, density: 480, sdk: 34, night: 0x10, smallest_width_dp: 412, width_dp: 412, height_dp: 915 };
        let any = Config::default();
        let night = Config { ui_mode: 0x20, ..any };
        let xx = Config { density: 480, ..any };
        let xxx = Config { density: 640, ..any };
        let fr = Config { language: *b"fr", ..any };
        let en = Config { language: *b"en", ..any };
        let v35 = Config { sdk: 35, ..any };
        assert!(d.fits(&any) && d.fits(&xx) && d.fits(&en) && !d.fits(&night) && !d.fits(&fr) && !d.fits(&v35));
        assert!(d.better(&xx, &xxx) && d.better(&xx, &any) && d.better(&en, &xx));
    }
}
