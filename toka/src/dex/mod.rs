//! The DEX front end (docs/APK.md): an app's classes.dex read, scanned for the library it needs, and compiled to a masked image like a WebAssembly module's.
//!
//! The parser is ferros's own, from AOSP's dex-format page: the header (its Adler-32 and SHA-1 checked), the string, type, proto, field and method tables, the class definitions thru class_data_item's ULEB128 encoding, and each method's code_item.
//! Every offset, size, count and index a DEX carries is untrusted input: each is checked before it is used (a `.get()` or an explicit test on the reader, which refuses with the byte it stopped at), never trusted to land inside the file.
//! A DEX that breaks the format is refused with the reason, never patched over.

pub mod abi;
pub mod classes;
pub mod compile;
pub mod axml;
pub mod insn;
pub mod merge;
pub mod reach;
pub mod refs;
pub mod scan;
pub mod sha1;
#[cfg(test)]
mod tests;

/// Why a DEX was refused: the byte it was refused at, and the reason.
#[derive(Debug, Clone)]
pub struct Error {
    pub at: usize,
    pub why: String,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "DEX refused at byte G#{:X}: {}", self.at, self.why)
    }
}

pub type Result<T> = core::result::Result<T, Error>;

fn refuse<T>(at: usize, why: impl Into<String>) -> Result<T> {
    Err(Error { at, why: why.into() })
}

/// The marker for "no index" in a u32 index field (superclass, source file).
pub const NO_INDEX: u32 = u32::MAX;
/// The header's size for versions 035 to 039, and the endian tag d8 writes (little-endian).
const HEADER_SIZE: u32 = 0x70;
const ENDIAN_CONSTANT: u32 = 0x1234_5678;

/// Access flags the compiler reads (AOSP's access_flags table).
pub const ACC_PRIVATE: u32 = 0x2;
pub const ACC_STATIC: u32 = 0x8;
pub const ACC_FINAL: u32 = 0x10;
pub const ACC_NATIVE: u32 = 0x100;
pub const ACC_INTERFACE: u32 = 0x200;
pub const ACC_ABSTRACT: u32 = 0x400;
pub const ACC_CONSTRUCTOR: u32 = 0x1_0000;

/// A string from string_ids, as its UTF-16 code units (a Java string's own form) and as text (U+FFFD for a lone surrogate, which only a string constant may hold: names and descriptors are checked to have none).
#[derive(Clone, Debug)]
pub struct DexString {
    pub units: Vec<u16>,
    pub text: String,
    /// Whether `text` is exact (no lone surrogate was replaced).
    pub exact: bool,
}

#[derive(Clone, Debug)]
pub struct Proto {
    pub shorty: u32,
    /// The return type (a type_ids index).
    pub ret: u32,
    /// The parameter types (type_ids indices), in order.
    pub params: Vec<u32>,
}

/// A field_id_item: the class it is referenced thru, its type, its name.
#[derive(Clone, Copy, Debug)]
pub struct FieldId {
    pub class: u32,
    pub ty: u32,
    pub name: u32,
}

/// A method_id_item: the class it is referenced thru, its proto, its name.
#[derive(Clone, Copy, Debug)]
pub struct MethodId {
    pub class: u32,
    pub proto: u32,
    pub name: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct EncodedField {
    pub field: u32,
    pub access: u32,
}

/// A try_item: the code units `start .. start + count` are covered by handler `handler` (an index into `Code::handlers`).
#[derive(Clone, Copy, Debug)]
pub struct Try {
    pub start: u32,
    pub count: u32,
    pub handler: usize,
}

/// An encoded_catch_handler: typed catches in order (type_ids index, handler address), then the catch-all's address if any.
#[derive(Clone, Debug)]
pub struct Handler {
    /// Its byte offset in encoded_catch_handler_list, which try_items name it by.
    pub offset: u32,
    pub catches: Vec<(u32, u32)>,
    pub catch_all: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Code {
    pub registers: u16,
    pub ins: u16,
    pub outs: u16,
    pub tries: Vec<Try>,
    pub handlers: Vec<Handler>,
    /// The instruction words (16-bit code units), decoded by `insn::decode`.
    pub insns: Vec<u16>,
    /// Where the instructions start in the file, for refusals that name a byte.
    pub insns_at: usize,
    /// The DEX file the instructions came from, whose tables their indices name (`Dex::pools`): 0 for a program of one file.
    pub pool: u32,
}

#[derive(Clone, Debug)]
pub struct EncodedMethod {
    pub method: u32,
    pub access: u32,
    /// None for an abstract or native method.
    pub code: Option<Code>,
}

/// A static field's initial value (encoded_value, the kinds a static field may hold).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    /// byte, short, char, int, long: the value, sign- or zero-extended as its kind says.
    Int(i64),
    Float(u32),
    Double(u64),
    String(u32),
    Type(u32),
    Null,
    Boolean(bool),
    /// A kind a static field's initial value may not hold here (field, method, enum, array, annotation, method type or handle): its value_type, refused when compiling.
    Other(u8),
}

#[derive(Clone, Debug)]
pub struct ClassDef {
    /// The class (a type_ids index).
    pub class: u32,
    pub access: u32,
    pub superclass: Option<u32>,
    pub interfaces: Vec<u32>,
    pub source_file: Option<u32>,
    pub static_fields: Vec<EncodedField>,
    pub instance_fields: Vec<EncodedField>,
    pub direct_methods: Vec<EncodedMethod>,
    pub virtual_methods: Vec<EncodedMethod>,
    /// The static fields' initial values, in static_fields' order (fewer than the fields: the rest start at zero).
    pub static_values: Vec<Value>,
}

/// A DEX read whole: its tables resolved, every index checked against its table.
#[derive(Clone, Debug)]
pub struct Dex {
    /// The format version from the magic, 35 to 39.
    pub version: u32,
    pub checksum: u32,
    pub signature: [u8; 20],
    pub strings: Vec<DexString>,
    /// Each type's descriptor (a strings index).
    pub types: Vec<u32>,
    pub protos: Vec<Proto>,
    pub fields: Vec<FieldId>,
    pub methods: Vec<MethodId>,
    pub classes: Vec<ClassDef>,
    /// A program of several DEX files merged (merge.rs): per file, each of its own table indices' place in the merged tables, which the indices inside its instructions still name; empty for one file, whose instructions name these tables as they stand.
    pub pools: Vec<Pool>,
}

/// One file's indices in a merged program's tables: its string, type, proto, field and method indices, each to the merged table's.
#[derive(Clone, Debug, Default)]
pub struct Pool {
    pub strings: Vec<u32>,
    pub types: Vec<u32>,
    pub protos: Vec<u32>,
    pub fields: Vec<u32>,
    pub methods: Vec<u32>,
}

/// Which table an index an instruction carries names.
#[derive(Clone, Copy, Debug)]
pub enum Table {
    String,
    Type,
    Field,
    Method,
}

/// A bounds-checked little-endian reader over the file: every read past the end is a refusal naming where it stopped.
struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn slice(&self, at: usize, len: usize, what: &str) -> Result<&'a [u8]> {
        // WHY: `at` and `len` come from the DEX's own offsets and sizes (untrusted): a range past the end is a malformed file, refused, not a read outside the buffer.
        match at.checked_add(len).and_then(|end| self.bytes.get(at..end)) {
            Some(s) => Ok(s),
            None => refuse(at, format!("{what}: {len} bytes at G#{at:X} run past the file's end (G#{:X})", self.bytes.len())),
        }
    }
    fn u16(&self, at: usize, what: &str) -> Result<u16> {
        let s = self.slice(at, 2, what)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }
    fn u32(&self, at: usize, what: &str) -> Result<u32> {
        let s = self.slice(at, 4, what)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn u8(&self, at: usize, what: &str) -> Result<u8> {
        Ok(self.slice(at, 1, what)?[0])
    }
    /// A ULEB128 of at most five bytes (a u32), its value and the offset after it; an overlong or oversized one is refused.
    fn uleb(&self, at: &mut usize, what: &str) -> Result<u32> {
        let start = *at;
        let mut v: u64 = 0;
        for k in 0..5 {
            let b = self.u8(*at, what)?;
            *at += 1;
            v |= u64::from(b & 0x7F) << (7 * k);
            if b & 0x80 == 0 {
                return u32::try_from(v).or_else(|_| refuse(start, format!("{what}: a ULEB128 past 32 bits")));
            }
        }
        refuse(start, format!("{what}: a ULEB128 longer than five bytes"))
    }
    /// A SLEB128 of at most five bytes (an i32).
    fn sleb(&self, at: &mut usize, what: &str) -> Result<i32> {
        let start = *at;
        let mut v: i64 = 0;
        for k in 0..5 {
            let b = self.u8(*at, what)?;
            *at += 1;
            v |= i64::from(b & 0x7F) << (7 * k);
            if b & 0x80 == 0 {
                let bits = 7 * (k + 1);
                // Sign-extend from the last byte's top bit.
                let v = (v << (64 - bits)) >> (64 - bits);
                return i32::try_from(v).or_else(|_| refuse(start, format!("{what}: a SLEB128 past 32 bits")));
            }
        }
        refuse(start, format!("{what}: a SLEB128 longer than five bytes"))
    }
}

/// A table's (size, offset) from the header, its whole extent checked to lie in the file.
fn table(r: &Reader, at: usize, item: usize, what: &str) -> Result<(usize, usize)> {
    let size = r.u32(at, what)? as usize;
    let off = r.u32(at + 4, what)? as usize;
    // WHY: a table's extent is the DEX's own claim; checking it whole here lets the items be read with the reader's own checks only.
    let len = size.checked_mul(item).ok_or(Error { at, why: format!("{what}: {size} items overflow") })?;
    r.slice(off, len, what)?;
    Ok((size, off))
}

/// Check an index into a table of `len` (WHY: every index in a DEX is the file's claim; one past its table is a malformed file, refused here so later lookups index directly).
fn index(at: usize, idx: u32, len: usize, what: &str) -> Result<u32> {
    if (idx as usize) < len {
        Ok(idx)
    } else {
        refuse(at, format!("{what} {idx} is past its table ({len} entries)"))
    }
}

/// MUTF-8 (DEX's modified UTF-8: NUL as two bytes, a supplementary character as its two surrogates of three bytes each) to UTF-16 code units, up to the terminating zero byte.
fn mutf8(r: &Reader, mut at: usize, declared: u32) -> Result<Vec<u16>> {
    let start = at;
    let mut units = vec![];
    loop {
        let a = r.u8(at, "string_data")?;
        at += 1;
        let unit = match a {
            0 => break,
            0x01..=0x7F => u16::from(a),
            0xC0..=0xDF => {
                let b = r.u8(at, "string_data")?;
                at += 1;
                if b & 0xC0 != 0x80 {
                    return refuse(at - 1, "string_data: a broken two-byte MUTF-8 sequence");
                }
                (u16::from(a & 0x1F) << 6) | u16::from(b & 0x3F)
            }
            0xE0..=0xEF => {
                let b = r.u8(at, "string_data")?;
                let c = r.u8(at + 1, "string_data")?;
                at += 2;
                if b & 0xC0 != 0x80 || c & 0xC0 != 0x80 {
                    return refuse(at - 2, "string_data: a broken three-byte MUTF-8 sequence");
                }
                (u16::from(a & 0x0F) << 12) | (u16::from(b & 0x3F) << 6) | u16::from(c & 0x3F)
            }
            _ => return refuse(at - 1, format!("string_data: byte G#{a:02X} starts no MUTF-8 sequence")),
        };
        units.push(unit);
    }
    if units.len() != declared as usize {
        return refuse(start, format!("string_data: {} UTF-16 units where its size says {declared}", units.len()));
    }
    Ok(units)
}

/// An encoded_value (a static field's initial value) at `at`, advancing past it.
fn encoded_value(r: &Reader, at: &mut usize) -> Result<Value> {
    let start = *at;
    let head = r.u8(*at, "encoded_value")?;
    *at += 1;
    let (kind, arg) = (head & 0x1F, head >> 5);
    let n = usize::from(arg) + 1;
    // The value's bytes, little-endian, as an unsigned u64 of n bytes.
    let raw = |n: usize, at: &mut usize| -> Result<u64> {
        let s = r.slice(*at, n, "encoded_value")?;
        *at += n;
        Ok(s.iter().rev().fold(0u64, |v, &b| (v << 8) | u64::from(b)))
    };
    let sign = |v: u64, n: usize| ((v << (64 - 8 * n)) as i64) >> (64 - 8 * n);
    Ok(match kind {
        0x00 | 0x02 | 0x04 | 0x06 => {
            let widest = match kind {
                0x00 => 1,
                0x02 => 2,
                0x04 => 4,
                _ => 8,
            };
            if n > widest {
                return refuse(start, format!("encoded_value: {n} bytes for a kind of {widest}"));
            }
            Value::Int(sign(raw(n, at)?, n))
        }
        0x03 => {
            if n > 2 {
                return refuse(start, "encoded_value: a char of more than two bytes");
            }
            Value::Int(raw(n, at)? as i64)
        }
        // A float or double holds its high-order bytes: the rest are zero on the right.
        0x10 => {
            if n > 4 {
                return refuse(start, "encoded_value: a float of more than four bytes");
            }
            Value::Float((raw(n, at)? << (8 * (4 - n))) as u32)
        }
        0x11 => Value::Double(raw(n, at)? << (8 * (8 - n))),
        0x17 => {
            if n > 4 {
                return refuse(start, "encoded_value: a string index of more than four bytes");
            }
            Value::String(raw(n, at)? as u32)
        }
        0x18 => {
            if n > 4 {
                return refuse(start, "encoded_value: a type index of more than four bytes");
            }
            Value::Type(raw(n, at)? as u32)
        }
        0x1E => Value::Null,
        0x1F => Value::Boolean(arg != 0),
        0x15 | 0x16 | 0x19 | 0x1A | 0x1B => {
            raw(n, at)?;
            Value::Other(kind)
        }
        // An array or an annotation has no place among static initial values here; its nested encoding is not walked.
        0x1C | 0x1D => return refuse(start, format!("encoded_value: kind G#{kind:02X} (an array or annotation) as a static field's initial value")),
        _ => return refuse(start, format!("encoded_value: unknown kind G#{kind:02X}")),
    })
}

/// A type descriptor's form: a primitive or `V`, `L` a class name `;`, or `[` (at most 255 of them) before a non-void one.
fn valid_descriptor(d: &str) -> bool {
    let s = d.trim_start_matches('[');
    let dims = d.len() - s.len();
    if dims > 255 {
        return false;
    }
    match s.as_bytes() {
        [b'V'] => dims == 0,
        [b'Z' | b'B' | b'S' | b'C' | b'I' | b'J' | b'F' | b'D'] => true,
        [b'L', middle @ .., b';'] => !middle.is_empty() && !middle.contains(&b';'),
        _ => false,
    }
}

fn version_of(magic: &[u8]) -> Option<u32> {
    if &magic[..4] != b"dex\n" || magic[7] != 0 {
        return None;
    }
    let d = |b: u8| b.is_ascii_digit().then(|| u32::from(b - b'0'));
    Some(d(magic[4])? * 100 + d(magic[5])? * 10 + d(magic[6])?)
}

impl Dex {
    pub fn string(&self, idx: u32) -> &str {
        &self.strings[idx as usize].text
    }
    /// A type's descriptor, `Ljava/lang/Object;`, `[F`, `I`.
    pub fn type_desc(&self, ty: u32) -> &str {
        self.string(self.types[ty as usize])
    }
    /// A proto as its descriptor, `(FFFFLandroid/graphics/Paint;)V`.
    pub fn proto_desc(&self, proto: u32) -> String {
        let p = &self.protos[proto as usize];
        let mut s = String::from("(");
        for &t in &p.params {
            s.push_str(self.type_desc(t));
        }
        s.push(')');
        s.push_str(self.type_desc(p.ret));
        s
    }
    pub fn method_name(&self, m: u32) -> &str {
        self.string(self.methods[m as usize].name)
    }
    pub fn field_name(&self, f: u32) -> &str {
        self.string(self.fields[f as usize].name)
    }
    /// `Lorg/ferros/pad/PadView;.onDraw(Landroid/graphics/Canvas;)V`, for messages.
    pub fn method_desc(&self, m: u32) -> String {
        let id = self.methods[m as usize];
        format!("{}.{}{}", self.type_desc(id.class), self.string(id.name), self.proto_desc(id.proto))
    }
    /// `Lorg/ferros/pad/PadView;.span:F`, for messages.
    pub fn field_desc(&self, f: u32) -> String {
        let id = self.fields[f as usize];
        format!("{}.{}:{}", self.type_desc(id.class), self.string(id.name), self.type_desc(id.ty))
    }
    /// The class definition of a type, if the DEX defines it.
    pub fn class_def(&self, ty: u32) -> Option<&ClassDef> {
        self.classes.iter().find(|c| c.class == ty)
    }
    /// An index an instruction of `code` carries, in this program's tables: as it stands for one file, thru its file's pool for a merged program; None for one past its file's table (the instruction's own refusal names it).
    pub fn insn_index(&self, code: &Code, table: Table, idx: u32) -> Option<u32> {
        let Some(p) = self.pools.get(code.pool as usize) else { return Some(idx) };
        let t = match table {
            Table::String => &p.strings,
            Table::Type => &p.types,
            Table::Field => &p.fields,
            Table::Method => &p.methods,
        };
        t.get(idx as usize).copied()
    }
    /// A method's instructions decoded (insn.rs `decode`) with every table index they carry taken to this program's tables (`insn_index`), so everything after reads one program's indices; an index past its own file's table is refused with the code unit it is at.
    pub fn decode_code(&self, code: &Code) -> core::result::Result<Vec<insn::Insn>, String> {
        let mut insns = insn::decode(&code.insns).map_err(|e| e.why)?;
        if self.pools.is_empty() {
            return Ok(insns);
        }
        for i in &mut insns {
            let at = i.at;
            let (table, idx) = match &mut i.op {
                insn::Op::ConstString { string, .. } => (Table::String, string),
                insn::Op::ConstClass { ty, .. } | insn::Op::CheckCast { ty, .. } | insn::Op::InstanceOf { ty, .. } | insn::Op::NewInstance { ty, .. } | insn::Op::NewArray { ty, .. } | insn::Op::FilledNewArray { ty, .. } => (Table::Type, ty),
                insn::Op::InstanceGet { field, .. } | insn::Op::InstancePut { field, .. } | insn::Op::StaticGet { field, .. } | insn::Op::StaticPut { field, .. } => (Table::Field, field),
                insn::Op::Invoke { method, .. } => (Table::Method, method),
                _ => continue,
            };
            *idx = self.insn_index(code, table, *idx).ok_or_else(|| format!("code unit {at}: index {idx} is past its DEX file's {table:?} table"))?;
        }
        Ok(insns)
    }
    /// Every method a class defines, direct first.
    pub fn methods_of<'a>(&'a self, c: &'a ClassDef) -> impl Iterator<Item = &'a EncodedMethod> {
        c.direct_methods.iter().chain(&c.virtual_methods)
    }
}

/// `Landroid/graphics/Paint$Cap;` as `android.graphics.Paint$Cap`; an array or primitive descriptor as it stands.
pub fn dotted(desc: &str) -> String {
    match desc.strip_prefix('L').and_then(|d| d.strip_suffix(';')) {
        Some(inner) => inner.replace('/', "."),
        None => desc.to_string(),
    }
}

/// Read a DEX: the header checked (magic 035 to 039, little-endian, its size, the file's size, the Adler-32 and the SHA-1), then every table and class.
pub fn parse(bytes: &[u8]) -> Result<Dex> {
    let r = Reader { bytes };
    let magic = r.slice(0, 8, "the magic")?;
    let version = match version_of(magic) {
        Some(v @ 35..=39) => v,
        Some(v) => return refuse(0, format!("DEX version {v:03}: toka reads 035 thru 039")),
        None => return refuse(0, "not a DEX (no `dex\\n0NN\\0` magic)"),
    };
    r.slice(0, HEADER_SIZE as usize, "the header")?;
    let checksum = r.u32(8, "checksum")?;
    let mut signature = [0u8; 20];
    signature.copy_from_slice(r.slice(12, 20, "signature")?);
    let file_size = r.u32(32, "file_size")?;
    if file_size as usize != bytes.len() {
        return refuse(32, format!("file_size says {file_size} bytes, the file has {}", bytes.len()));
    }
    let header_size = r.u32(36, "header_size")?;
    if header_size != HEADER_SIZE {
        return refuse(36, format!("header_size G#{header_size:X}, not G#{HEADER_SIZE:X}"));
    }
    let endian = r.u32(40, "endian_tag")?;
    if endian != ENDIAN_CONSTANT {
        return refuse(40, format!("endian_tag G#{endian:08X}: only little-endian DEX (G#{ENDIAN_CONSTANT:08X}) is read"));
    }
    let sum = sha1::adler32(&bytes[12..]);
    if sum != checksum {
        return refuse(8, format!("checksum G#{checksum:08X}, the file sums to G#{sum:08X}"));
    }
    let digest = sha1::digest(&bytes[32..]);
    if digest != signature {
        return refuse(12, "the SHA-1 signature does not match the file");
    }

    let (n_strings, strings_at) = table(&r, 56, 4, "string_ids")?;
    let (n_types, types_at) = table(&r, 64, 4, "type_ids")?;
    let (n_protos, protos_at) = table(&r, 72, 12, "proto_ids")?;
    let (n_fields, fields_at) = table(&r, 80, 8, "field_ids")?;
    let (n_methods, methods_at) = table(&r, 88, 8, "method_ids")?;
    let (n_classes, classes_at) = table(&r, 96, 32, "class_defs")?;

    let mut strings = Vec::with_capacity(n_strings);
    for k in 0..n_strings {
        let mut at = r.u32(strings_at + 4 * k, "string_ids")? as usize;
        let declared = r.uleb(&mut at, "string_data's size")?;
        let units = mutf8(&r, at, declared)?;
        let mut exact = true;
        let text: String = char::decode_utf16(units.iter().copied())
            .map(|c| {
                c.unwrap_or_else(|_| {
                    exact = false;
                    char::REPLACEMENT_CHARACTER
                })
            })
            .collect();
        strings.push(DexString { units, text, exact });
    }
    // A name or descriptor must be exact text: a lone surrogate is allowed in a string constant only.
    let name = |at: usize, idx: u32, what: &str| -> Result<u32> {
        let idx = index(at, idx, n_strings, what)?;
        if !strings[idx as usize].exact {
            return refuse(at, format!("{what} {idx} holds a lone surrogate"));
        }
        Ok(idx)
    };

    let mut types = Vec::with_capacity(n_types);
    for k in 0..n_types {
        let at = types_at + 4 * k;
        let s = name(at, r.u32(at, "type_ids")?, "a type's descriptor")?;
        if !valid_descriptor(&strings[s as usize].text) {
            return refuse(at, format!("type {k}'s descriptor {:?} is not a type descriptor", strings[s as usize].text));
        }
        types.push(s);
    }
    let type_index = |at: usize, idx: u32, what: &str| index(at, idx, n_types, what);
    // A value's type (a parameter's, a field's) is never void: only a return type may be.
    let value_type = |at: usize, idx: u32, what: &str| -> Result<u32> {
        let t = type_index(at, idx, what)?;
        if strings[types[t as usize] as usize].text == "V" {
            return refuse(at, format!("{what} is void"));
        }
        Ok(t)
    };
    let type_list = |off: u32, what: &str| -> Result<Vec<u32>> {
        if off == 0 {
            return Ok(vec![]);
        }
        let off = off as usize;
        let n = r.u32(off, what)? as usize;
        // A count under 2^32 times 2 is under 2^33: no overflow in a 64-bit usize; the reader checks the extent.
        r.slice(off + 4, 2 * n, what)?;
        (0..n).map(|k| value_type(off + 4 + 2 * k, u32::from(r.u16(off + 4 + 2 * k, what)?), what)).collect()
    };

    let mut protos = Vec::with_capacity(n_protos);
    for k in 0..n_protos {
        let at = protos_at + 12 * k;
        protos.push(Proto {
            shorty: name(at, r.u32(at, "proto_ids")?, "a proto's shorty")?,
            ret: type_index(at + 4, r.u32(at + 4, "proto_ids")?, "a proto's return type")?,
            params: type_list(r.u32(at + 8, "proto_ids")?, "a proto's parameters")?,
        });
    }
    let mut fields = Vec::with_capacity(n_fields);
    for k in 0..n_fields {
        let at = fields_at + 8 * k;
        fields.push(FieldId {
            class: type_index(at, u32::from(r.u16(at, "field_ids")?), "a field's class")?,
            ty: value_type(at + 2, u32::from(r.u16(at + 2, "field_ids")?), "a field's type")?,
            name: name(at + 4, r.u32(at + 4, "field_ids")?, "a field's name")?,
        });
    }
    let mut methods = Vec::with_capacity(n_methods);
    for k in 0..n_methods {
        let at = methods_at + 8 * k;
        methods.push(MethodId {
            class: type_index(at, u32::from(r.u16(at, "method_ids")?), "a method's class")?,
            proto: index(at + 2, u32::from(r.u16(at + 2, "method_ids")?), n_protos, "a method's proto")?,
            name: name(at + 4, r.u32(at + 4, "method_ids")?, "a method's name")?,
        });
    }

    let mut classes = Vec::with_capacity(n_classes);
    for k in 0..n_classes {
        let at = classes_at + 32 * k;
        let class = type_index(at, r.u32(at, "class_defs")?, "a class_def's class")?;
        let access = r.u32(at + 4, "class_defs")?;
        let superclass = match r.u32(at + 8, "class_defs")? {
            NO_INDEX => None,
            s => Some(type_index(at + 8, s, "a class_def's superclass")?),
        };
        let interfaces = type_list(r.u32(at + 12, "class_defs")?, "a class's interfaces")?;
        let source_file = match r.u32(at + 16, "class_defs")? {
            NO_INDEX => None,
            s => Some(index(at + 16, s, n_strings, "a class's source file")?),
        };
        let data_off = r.u32(at + 24, "class_defs")? as usize;
        let values_off = r.u32(at + 28, "class_defs")? as usize;
        let mut def = ClassDef {
            class,
            access,
            superclass,
            interfaces,
            source_file,
            static_fields: vec![],
            instance_fields: vec![],
            direct_methods: vec![],
            virtual_methods: vec![],
            static_values: vec![],
        };
        if data_off != 0 {
            let mut p = data_off;
            let ns = r.uleb(&mut p, "class_data")?;
            let ni = r.uleb(&mut p, "class_data")?;
            let nd = r.uleb(&mut p, "class_data")?;
            let nv = r.uleb(&mut p, "class_data")?;
            for (n, list) in [(ns, &mut def.static_fields), (ni, &mut def.instance_fields)] {
                // Field indices are deltas from the one before, the first from zero.
                let mut idx: u32 = 0;
                for _ in 0..n {
                    let here = p;
                    let diff = r.uleb(&mut p, "encoded_field")?;
                    idx = idx.checked_add(diff).ok_or(Error { at: here, why: "encoded_field: index overflows".into() })?;
                    let access = r.uleb(&mut p, "encoded_field")?;
                    list.push(EncodedField { field: index(here, idx, n_fields, "an encoded field")?, access });
                }
            }
            for (n, virtuals) in [(nd, false), (nv, true)] {
                let mut idx: u32 = 0;
                for _ in 0..n {
                    let here = p;
                    let diff = r.uleb(&mut p, "encoded_method")?;
                    idx = idx.checked_add(diff).ok_or(Error { at: here, why: "encoded_method: index overflows".into() })?;
                    let access = r.uleb(&mut p, "encoded_method")?;
                    let code_off = r.uleb(&mut p, "encoded_method")? as usize;
                    let method = index(here, idx, n_methods, "an encoded method")?;
                    if methods[method as usize].class != class {
                        return refuse(here, format!("class_data defines method {method} of another class"));
                    }
                    let code = if code_off == 0 {
                        if access & (ACC_ABSTRACT | ACC_NATIVE) == 0 {
                            return refuse(here, format!("method {method} has no code and is neither abstract nor native"));
                        }
                        None
                    } else {
                        Some(code_item(&r, code_off, n_types)?)
                    };
                    let m = EncodedMethod { method, access, code };
                    if virtuals { def.virtual_methods.push(m) } else { def.direct_methods.push(m) }
                }
            }
        }
        for f in def.static_fields.iter().chain(&def.instance_fields) {
            if fields[f.field as usize].class != class {
                return refuse(data_off, format!("class_data defines field {} of another class", f.field));
            }
        }
        if values_off != 0 {
            let mut p = values_off;
            let n = r.uleb(&mut p, "static_values")?;
            if n as usize > def.static_fields.len() {
                return refuse(values_off, format!("{n} static values for {} static fields", def.static_fields.len()));
            }
            for _ in 0..n {
                let here = p;
                let v = encoded_value(&r, &mut p)?;
                match v {
                    Value::String(s) => {
                        index(here, s, n_strings, "a static value's string")?;
                    }
                    Value::Type(t) => {
                        type_index(here, t, "a static value's type")?;
                    }
                    _ => {}
                }
                def.static_values.push(v);
            }
        }
        classes.push(def);
    }
    Ok(Dex { version, checksum, signature, strings, types, protos, fields, methods, classes, pools: vec![] })
}

/// A code_item at `off`: its sizes, instructions, tries and handlers, each checked.
fn code_item(r: &Reader, off: usize, n_types: usize) -> Result<Code> {
    let registers = r.u16(off, "code_item")?;
    let ins = r.u16(off + 2, "code_item")?;
    let outs = r.u16(off + 4, "code_item")?;
    let n_tries = r.u16(off + 6, "code_item")? as usize;
    let n_insns = r.u32(off + 12, "code_item")? as usize;
    if ins > registers {
        return refuse(off, format!("code_item: {ins} ins in {registers} registers"));
    }
    let insns_at = off + 16;
    // A count under 2^32 times 2 cannot overflow a 64-bit usize; the reader checks the extent.
    let raw = r.slice(insns_at, 2 * n_insns, "code_item's instructions")?;
    let insns: Vec<u16> = raw.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).collect();
    let mut tries_at = insns_at + 2 * n_insns;
    // Two bytes of padding keep the tries 4-aligned after an odd count of code units.
    if n_tries != 0 && n_insns % 2 == 1 {
        tries_at += 2;
    }
    let mut code = Code { registers, ins, outs, tries: vec![], handlers: vec![], insns, insns_at, pool: 0 };
    if n_tries == 0 {
        return Ok(code);
    }
    let list_at = tries_at + 8 * n_tries;
    let mut p = list_at;
    let n_handlers = r.uleb(&mut p, "encoded_catch_handler_list")?;
    for _ in 0..n_handlers {
        let offset = (p - list_at) as u32;
        let size = r.sleb(&mut p, "encoded_catch_handler")?;
        let mut h = Handler { offset, catches: vec![], catch_all: None };
        for _ in 0..size.unsigned_abs() {
            let here = p;
            let ty = r.uleb(&mut p, "encoded_type_addr_pair")?;
            let addr = r.uleb(&mut p, "encoded_type_addr_pair")?;
            h.catches.push((index(here, ty, n_types, "a catch's type")?, addr));
        }
        if size <= 0 {
            h.catch_all = Some(r.uleb(&mut p, "catch_all_addr")?);
        }
        code.handlers.push(h);
    }
    for k in 0..n_tries {
        let at = tries_at + 8 * k;
        let start = r.u32(at, "try_item")?;
        let count = u32::from(r.u16(at + 4, "try_item")?);
        let handler_off = u32::from(r.u16(at + 6, "try_item")?);
        let Some(handler) = code.handlers.iter().position(|h| h.offset == handler_off) else {
            return refuse(at, format!("try_item names handler offset {handler_off}, which starts no handler"));
        };
        // WHY: a try's range is the file's claim; one past the code would cover instructions that do not exist.
        if u64::from(start) + u64::from(count) > n_insns as u64 {
            return refuse(at, format!("try_item covers code units {start} to {} of {n_insns}", start + count));
        }
        code.tries.push(Try { start, count, handler });
    }
    Ok(code)
}

/// A DEX's bytes from what was given: a `.dex` as it stands, or an APK (a zip, by its `PK\3\4` start) unpacked to its `classes.dex`.
pub fn dex_bytes(raw: Vec<u8>) -> core::result::Result<Vec<u8>, String> {
    if !raw.starts_with(b"PK\x03\x04") {
        return Ok(raw);
    }
    apk_classes(&raw)
}

#[cfg(feature = "apk")]
fn apk_classes(raw: &[u8]) -> core::result::Result<Vec<u8>, String> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(raw)).map_err(|e| format!("the APK is not a readable zip: {e}"))?;
    if zip.by_name("classes2.dex").is_ok() {
        return Err("the APK has a classes2.dex: multidex comes in a later stage".into());
    }
    let mut f = zip.by_name("classes.dex").map_err(|e| format!("the APK has no classes.dex: {e}"))?;
    let mut out = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut out).map_err(|e| format!("classes.dex in the APK: {e}"))?;
    Ok(out)
}

#[cfg(not(feature = "apk"))]
fn apk_classes(_: &[u8]) -> core::result::Result<Vec<u8>, String> {
    Err("an APK: this toka was built without the `apk` feature (give it the classes.dex)".into())
}

/// What a scan reads from what was given: every DEX of the program (a `.dex` alone, or an APK's classes.dex, classes2.dex, ... in that order, the run ending at the first number missing, as Android reads them), and an APK's AndroidManifest.xml (binary XML) if it has one.
pub fn program_files(raw: Vec<u8>) -> core::result::Result<(Vec<Vec<u8>>, Option<Vec<u8>>), String> {
    if !raw.starts_with(b"PK\x03\x04") {
        return Ok((vec![raw], None));
    }
    apk_program(&raw)
}

#[cfg(feature = "apk")]
fn apk_program(raw: &[u8]) -> core::result::Result<(Vec<Vec<u8>>, Option<Vec<u8>>), String> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(raw)).map_err(|e| format!("the APK is not a readable zip: {e}"))?;
    let mut read = |name: &str| -> core::result::Result<Option<Vec<u8>>, String> {
        let Ok(mut f) = zip.by_name(name) else { return Ok(None) };
        let mut out = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut out).map_err(|e| format!("{name} in the APK: {e}"))?;
        Ok(Some(out))
    };
    let mut dexes = vec![read("classes.dex")?.ok_or("the APK has no classes.dex")?];
    for n in 2.. {
        match read(&format!("classes{n}.dex"))? {
            Some(d) => dexes.push(d),
            None => break,
        }
    }
    Ok((dexes, read("AndroidManifest.xml")?))
}

/// An APK's files the app reads at run time (docs/APK.md "Resources"): the resource table, every file under res/ and assets/, the manifest, and META-INF/services (Java's ServiceLoader lists), each (its path, its bytes), sorted by path; a DEX alone has none.
pub fn app_files(raw: &[u8]) -> core::result::Result<Vec<(String, Vec<u8>)>, String> {
    if !raw.starts_with(b"PK\x03\x04") {
        return Ok(vec![]);
    }
    apk_files(raw)
}

#[cfg(feature = "apk")]
fn apk_files(raw: &[u8]) -> core::result::Result<Vec<(String, Vec<u8>)>, String> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(raw)).map_err(|e| format!("the APK is not a readable zip: {e}"))?;
    let mut out = vec![];
    for k in 0..zip.len() {
        let mut f = zip.by_index(k).map_err(|e| format!("the APK's entry {k}: {e}"))?;
        let name = f.name().map(String::from).map_err(|e| format!("the APK's entry {k}: {e}"))?;
        let wanted = name == "resources.arsc" || name == "AndroidManifest.xml" || name.starts_with("res/") || name.starts_with("assets/") || name.starts_with("META-INF/services/");
        if !wanted || name.ends_with('/') {
            continue;
        }
        let mut bytes = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut bytes).map_err(|e| format!("{name} in the APK: {e}"))?;
        out.push((name, bytes));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

#[cfg(not(feature = "apk"))]
fn apk_files(_: &[u8]) -> core::result::Result<Vec<(String, Vec<u8>)>, String> {
    Err("an APK: this toka was built without the `apk` feature (give it the classes.dex)".into())
}

#[cfg(not(feature = "apk"))]
fn apk_program(_: &[u8]) -> core::result::Result<(Vec<Vec<u8>>, Option<Vec<u8>>), String> {
    Err("an APK: this toka was built without the `apk` feature (give it the classes.dex)".into())
}
