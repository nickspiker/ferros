//! A small ELF reader of toka's own, for the one ELF it links: a library built masked (tools/ferros-masked-build.sh, docs/APK.md "The library"), a position-independent AArch64 executable whose `.text` starts at address 0.
//! It reads the section headers and the symbol table, nothing else: the library's image is its allocated sections laid at their addresses (`.bss` as zeros), and its symbols are where toka binds the imports.
//! The file is a build's output, but a file all the same: every offset, size and index in it is checked before use, and one that points past the file refuses it with the reason (Rule 0: external input).

/// Section types and flags the reader looks at (the ELF specification's values).
const SHT_SYMTAB: u32 = 2;
const SHT_NOBITS: u32 = 8;
const SHF_ALLOC: u64 = 2;
const SHF_EXECINSTR: u64 = 4;
/// AArch64's machine number.
const EM_AARCH64: u16 = 183;
/// A section header's and a symbol's sizes in ELF64.
const SHDR: usize = 64;
const SYM: usize = 24;
/// The page the library's data must start on, past its text: the kernel maps the text's pages read-only and executable.
const PAGE: u64 = 1 << 12;

/// The library as toka places it: its image from address 0 (text, then its data on later pages, then `.bss` as zeros), how many of those bytes are instructions, and its defined symbols by name.
pub struct Library {
    pub image: Vec<u8>,
    pub text_len: usize,
    pub symbols: Vec<(String, u64)>,
}

impl Library {
    /// A defined symbol's address in the library's image (linear: an import is looked up once per link).
    pub fn symbol(&self, name: &str) -> Option<u64> {
        self.symbols.iter().find(|(n, _)| n == name).map(|&(_, v)| v)
    }
}

struct Section {
    name: u32,
    ty: u32,
    flags: u64,
    addr: u64,
    offset: u64,
    size: u64,
    link: u32,
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, String> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| format!("the ELF ends inside a field at byte G#{at:X}"))
}
fn u32_at(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| format!("the ELF ends inside a field at byte G#{at:X}"))
}
fn u64_at(b: &[u8], at: usize) -> Result<u64, String> {
    b.get(at..at + 8).map(|s| u64::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| format!("the ELF ends inside a field at byte G#{at:X}"))
}
/// The NUL-terminated name at `at` in a string table.
fn name_at(table: &[u8], at: u32) -> Result<String, String> {
    let from = table.get(at as usize..).ok_or_else(|| format!("a name at G#{at:X}, past its string table"))?;
    let end = from.iter().position(|&c| c == 0).ok_or("a name with no end in its string table")?;
    String::from_utf8(from[..end].to_vec()).map_err(|_| "a name that is not UTF-8".to_string())
}

/// Read a masked library's ELF: 64-bit, little-endian, AArch64; one executable section, `.text`, at address 0; every other allocated section on a page past it.
pub fn read(bytes: &[u8]) -> Result<Library, String> {
    if bytes.get(0..4) != Some(b"\x7FELF".as_slice()) || bytes.get(4) != Some(&2) || bytes.get(5) != Some(&1) {
        return Err("not a 64-bit little-endian ELF".into());
    }
    if u16_at(bytes, 18)? != EM_AARCH64 {
        return Err("not an AArch64 ELF".into());
    }
    let shoff = u64_at(bytes, 40)? as usize;
    let shentsize = u16_at(bytes, 58)? as usize;
    let shnum = u16_at(bytes, 60)? as usize;
    let shstrndx = u16_at(bytes, 62)? as usize;
    if shentsize != SHDR {
        return Err(format!("section headers of {shentsize} bytes, not ELF64's {SHDR}"));
    }
    let mut sections = Vec::with_capacity(shnum);
    for k in 0..shnum {
        let h = shoff + k * SHDR;
        sections.push(Section {
            name: u32_at(bytes, h)?,
            ty: u32_at(bytes, h + 4)?,
            flags: u64_at(bytes, h + 8)?,
            addr: u64_at(bytes, h + 16)?,
            offset: u64_at(bytes, h + 24)?,
            size: u64_at(bytes, h + 32)?,
            link: u32_at(bytes, h + 40)?,
        });
    }
    // WHY the checked sum and the `.get`: a section's offset and size are the file's words, and their sum may pass the file's end or wrap; either is a refusal, never a read past the file.
    let data = |s: &Section| -> Result<&[u8], String> {
        let (from, n) = (s.offset as usize, s.size as usize);
        bytes.get(from..from.checked_add(n).ok_or("a section past any file")?).ok_or_else(|| format!("a section's bytes at G#{from:X}, {n} long, past the file's end"))
    };
    let shstr = data(sections.get(shstrndx).ok_or("no section-name table")?)?;

    // The text: the one executable section, at address 0.
    let mut text = None;
    for s in &sections {
        if s.flags & SHF_ALLOC != 0 && s.flags & SHF_EXECINSTR != 0 {
            let name = name_at(shstr, s.name)?;
            if name != ".text" || text.is_some() {
                return Err(format!("an executable section {name} beside .text (the masked build's payload.ld puts all code in .text)"));
            }
            if s.addr != 0 {
                return Err(format!(".text at G#{:X}, not 0 (the library's linker script starts it there)", s.addr));
            }
            text = Some(s.size);
        }
    }
    let text_len = text.ok_or("no .text")?;
    let data_from = text_len.next_multiple_of(PAGE);

    // The image: every allocated section at its address, the data on its own pages.
    let mut image = vec![];
    for s in sections.iter().filter(|s| s.flags & SHF_ALLOC != 0) {
        if s.flags & SHF_EXECINSTR == 0 && s.size != 0 && s.addr < data_from {
            return Err(format!("{} at G#{:X} shares the text's pages (it must start at or past G#{data_from:X})", name_at(shstr, s.name)?, s.addr));
        }
        // WHY the checked sum: the address and the size are the file's words; a sum that wraps would size the image from a wrapped end.
        let end = s.addr.checked_add(s.size).ok_or("a section past the address space")? as usize;
        if image.len() < end {
            image.resize(end, 0);
        }
        if s.ty != SHT_NOBITS {
            image[s.addr as usize..end].copy_from_slice(data(s)?);
        }
    }

    // The defined symbols, from the symbol table and its strings.
    let mut symbols = vec![];
    for s in sections.iter().filter(|s| s.ty == SHT_SYMTAB) {
        let strtab = data(sections.get(s.link as usize).ok_or("a symbol table naming no string table")?)?;
        let table = data(s)?;
        for e in table.chunks_exact(SYM) {
            let shndx = u16::from_le_bytes([e[6], e[7]]);
            if shndx == 0 {
                continue;
            }
            let name = name_at(strtab, u32::from_le_bytes(e[0..4].try_into().unwrap()))?;
            if !name.is_empty() {
                symbols.push((name, u64::from_le_bytes(e[8..16].try_into().unwrap())));
            }
        }
    }
    Ok(Library { image, text_len: text_len as usize, symbols })
}
