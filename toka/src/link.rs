//! The toka image: functions laid out, their references resolved, every instruction held to the sandbox checker (docs/TOKA.md "The image").
//!
//! Layout, from the image's start (which the kernel places at arc offset G#1000, a 4 KiB boundary, so ADRP's pages are the arc's):
//! the header (ferros_rt's: a branch to the entry, flags, "ferrosRT", the zeroed tail's size; 56 bytes, padded to 64); the code (the entry first, each function on a 16-byte boundary, padding `brk #0`); from the next 4 KiB page the globals area; each table; each memory's size cell; each data segment's bytes; then each memory, on a 64 KiB boundary, its active segments in place.
//! Everything is reached PC-relatively, so the image runs wherever its arc is.

use crate::environ::*;
use crate::module::Module;
use crate::elf::Library;
use crate::{Compiled, Mask, Options};
use cranelift_codegen::binemit;
use cranelift_codegen::ir::UserExternalName;

/// A reference out of a function, by name.
#[derive(Clone, Debug)]
pub struct Reloc {
    pub offset: u32,
    pub kind: binemit::Reloc,
    pub target: UserExternalName,
    pub addend: i64,
}

pub struct Function {
    pub name: UserExternalName,
    pub offset: usize,
    pub len: usize,
}

pub struct Image {
    pub bytes: Vec<u8>,
    /// How many bytes from the start are instructions (the span the checker covers, and the capsule declares).
    pub text_len: usize,
    pub functions: Vec<Function>,
    /// Instructions the checker accepted.
    pub checked: usize,
    /// The zeroed bytes past the image the kernel maps at spawn (the header's tail word): memory 0's reserve beyond what the image carries.
    pub tail: u64,
    /// Names the image calls that nothing in it defines (a DEX's library members): each bound to one `brk #1` stub until the library is linked in, listed here; empty for a WebAssembly module, and for an app whose library defines every member it calls.
    pub unresolved: Vec<String>,
    /// A linked library's place: its first byte's offset in the image and its text's length (0, 0 without one).
    pub library: (usize, usize),
}

/// `brk #0`: padding the checker accepts and that ends the process if ever reached.
const BRK_0: u32 = 0xD420_0000;
const MEMORY_ALIGN: usize = 1 << 16;
/// The kernel's page in the arc: what the text's mapping is rounded to.
const PAGE: usize = 1 << 12;

fn align(x: usize, a: usize) -> usize {
    (x + a - 1) & !(a - 1)
}

fn sandbox_mode(m: Mask) -> ferros_sandbox::Mode {
    match m {
        Mask::Ring => ferros_sandbox::Mode::Ring,
        Mask::Fixed(k) => ferros_sandbox::Mode::Fixed(k),
    }
}

/// The header and the code: the bytes so far, and each function's place.
fn lay_out_code(compiled: &[Compiled]) -> (Vec<u8>, Vec<Function>) {
    // The header (ferros_sys `entry!`'s layout): word 0 the branch to the entry (patched below), the flags word (0: no growing heap), "ferrosRT" at 8, the tail at 16, zeros to 56, then `brk #0` to 64. The checker steps over words 1 to 13.
    let mut bytes: Vec<u8> = vec![0; 56];
    bytes[8..16].copy_from_slice(b"ferrosRT");
    bytes.extend_from_slice(&BRK_0.to_le_bytes());
    bytes.extend_from_slice(&BRK_0.to_le_bytes());
    let mut functions = vec![];
    for c in compiled {
        while bytes.len() % 16 != 0 {
            bytes.extend_from_slice(&BRK_0.to_le_bytes());
        }
        functions.push(Function {
            name: c.name.clone(),
            offset: bytes.len(),
            len: c.code.len(),
        });
        bytes.extend_from_slice(&c.code);
    }
    (bytes, functions)
}

/// Every function's references resolved in place, each target's offset found by `find`.
fn resolve(bytes: &mut [u8], compiled: &[Compiled], functions: &[Function], find: impl Fn(&UserExternalName) -> Result<usize, String>) -> Result<(), String> {
    for (c, f) in compiled.iter().zip(functions) {
        for r in &c.relocs {
            let p = f.offset + r.offset as usize;
            let s = (find(&r.target)? as i64 + r.addend) as u64;
            let mut insn = u32::from_le_bytes(bytes[p..p + 4].try_into().unwrap());
            match r.kind {
                binemit::Reloc::Arm64Call => {
                    let d = s as i64 - p as i64;
                    if d % 4 != 0 || d >= 1 << 27 || d < -(1 << 27) {
                        return Err(format!("a call out of BL's reach ({d} bytes; the text is {} bytes, BL reaches 2^27 either way)", bytes.len()));
                    }
                    insn = (insn & 0xFC00_0000) | ((d >> 2) as u32 & 0x03FF_FFFF);
                }
                binemit::Reloc::Aarch64AdrPrelPgHi21 => {
                    let pages = ((s & !0xFFF) as i64 - (p as u64 & !0xFFF) as i64) >> 12;
                    let v = pages as u32;
                    insn = (insn & 0x9F00_001F) | ((v & 3) << 29) | (((v >> 2) & 0x7_FFFF) << 5);
                }
                binemit::Reloc::Aarch64AddAbsLo12Nc => {
                    insn = (insn & 0xFFC0_03FF) | (((s & 0xFFF) as u32) << 10);
                }
                other => return Err(format!("a relocation toka does not resolve: {other:?}")),
            }
            bytes[p..p + 4].copy_from_slice(&insn.to_le_bytes());
        }
    }
    Ok(())
}

/// A growing heap's ceiling in the header (ferros_sys `HEAP_DEVICE`, docs/NO-CEILINGS.md step 3): 2^47, more than any device holds; the kernel takes the least of it and its pool, and refuses each grow past the free frames as it comes.
pub const HEAP_DEVICE: u64 = 1 << 47;

/// The header's branch to the entry (the first function), or `brk #0` for a library; the tail word; with `grows` the growing heap's flag and ceiling (ferros_sys `entry!`'s `grows` form: bit 0 of the word at 4, the ceiling at 48); then the checker over every function and over the whole text.
fn finish(mut bytes: Vec<u8>, functions: Vec<Function>, text_len: usize, tail: u64, unresolved: Vec<String>, library: (usize, usize), grows: bool, opts: &Options) -> Result<Image, String> {
    let word0 = if opts.library { BRK_0 } else { 0x1400_0000u32 | (functions[0].offset as u32 >> 2) };
    bytes[0..4].copy_from_slice(&word0.to_le_bytes());
    bytes[16..24].copy_from_slice(&tail.to_le_bytes());
    if grows {
        bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
        bytes[48..56].copy_from_slice(&HEAP_DEVICE.to_le_bytes());
    }
    // The checker, function by function, so a refusal names its function.
    let mode = sandbox_mode(opts.mask);
    let mut checked = 0;
    let mut refused = vec![];
    for f in &functions {
        let span = align(f.len, 4);
        match ferros_sandbox::check_image_with(&bytes[f.offset..f.offset + span], mode, opts.bti) {
            Ok(n) => checked += n,
            Err(v) => refused.push(format!("{:?} at +G#{:X}: G#{:08X} {:?}", f.name, v.offset, v.insn, v.why)),
        }
    }
    if !refused.is_empty() {
        return Err(format!("the checker refused {} function(s):\n{}", refused.len(), refused.join("\n")));
    }
    // And the whole text as the kernel checks it at stow, the header included.
    ferros_sandbox::check_image_with(&bytes[..text_len], mode, opts.bti).map_err(|v| format!("the checker refused the image at +G#{:X}: G#{:08X} {:?}", v.offset, v.insn, v.why))?;
    Ok(Image { bytes, text_len, functions, checked, tail, unresolved, library })
}

pub fn link(module: &Module<'_>, plan: &Plan, compiled: Vec<Compiled>, opts: &Options) -> Result<Image, String> {
    let (mut bytes, functions) = lay_out_code(&compiled);
    let text_len = bytes.len();

    // The data areas, from the page after the code: the kernel maps the declared text's pages read-only and executable, the rest of its last page with them (2026-11-26, the first run on the Pro: the `syscall_x1` cell 8 bytes past the code took a write permission fault), as payload.ld aligns .rodata.
    bytes.resize(align(bytes.len(), PAGE), 0);
    let mut symbols: Vec<(UserExternalName, usize)> = functions.iter().map(|f| (f.name.clone(), f.offset)).collect();
    let mut put = |bytes: &mut Vec<u8>, sym: u32, at_align: usize, data: &[u8]| -> usize {
        bytes.resize(align(bytes.len(), at_align), 0);
        let at = bytes.len();
        symbols.push((UserExternalName::new(NS_DATA, sym), at));
        bytes.extend_from_slice(data);
        at
    };
    let mut globals = vec![];
    for g in &module.globals {
        globals.extend_from_slice(&g.init);
    }
    put(&mut bytes, DATA_GLOBALS, 16, &globals);
    put(&mut bytes, DATA_SYSCALL_X1, 8, &[0u8; 8]);
    let mut table_at = vec![];
    for (t, table) in module.tables.iter().enumerate() {
        let at = put(&mut bytes, DATA_TABLE | t as u32, 16, &vec![0u8; table.slots.len() * TABLE_ENTRY as usize]);
        table_at.push(at);
    }
    // A shared memory (a handle) has no cell and no place in the image: its size is its pair's, its bytes its server's.
    for (m, mem) in module.memories.iter().enumerate().filter(|(_, x)| x.handle.is_none()) {
        put(&mut bytes, DATA_MEMORY_PAGES | m as u32, 8, &mem.initial.to_le_bytes());
    }
    for (k, d) in module.data.iter().enumerate() {
        put(&mut bytes, DATA_SEGMENT | k as u32, 16, &d.bytes);
    }
    let mut memory_at = vec![0usize; module.memories.len()];
    let own: Vec<usize> = (0..module.memories.len()).filter(|&m| module.memories[m].handle.is_none()).collect();
    for (k, &m) in own.iter().enumerate() {
        bytes.resize(align(bytes.len(), MEMORY_ALIGN), 0);
        let at = bytes.len();
        symbols.push((UserExternalName::new(NS_DATA, DATA_MEMORY | m as u32), at));
        memory_at[m] = at;
        // The next memory starts past this one's whole reserve; the image itself ends at the last byte a segment writes.
        if k + 1 < own.len() {
            bytes.resize(at + (1usize << opts.memory_reserve_log2), 0);
        }
    }
    for d in &module.data {
        if let Some((m, offset)) = d.active {
            let at = memory_at[m.as_u32() as usize] + offset as usize;
            if bytes.len() < at + d.bytes.len() {
                bytes.resize(at + d.bytes.len(), 0);
            }
            bytes[at..at + d.bytes.len()].copy_from_slice(&d.bytes);
        }
    }

    let find = |name: &UserExternalName| -> Result<usize, String> {
        symbols
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, at)| *at)
            .ok_or_else(|| match name.namespace {
                NS_FUNC if (name.index as usize) < module.num_imported_funcs() => {
                    let i = &module.imports[name.index as usize];
                    format!("import {}.{} has nothing to bind to (toka's intrinsics come with the image, docs/TOKA.md)", i.module, i.name)
                }
                _ => format!("no symbol {name:?}"),
            })
    };

    // The tables: each slot the callee's canonical type and its offset from the table's start.
    for (t, table) in module.tables.iter().enumerate() {
        for (k, slot) in table.slots.iter().enumerate() {
            let at = table_at[t] + k * TABLE_ENTRY as usize;
            let (ty, rel) = match slot {
                None => (NULL_TYPE, 0i32),
                Some(f) => {
                    let target = find(&UserExternalName::new(NS_FUNC, f.as_u32()))?;
                    let ty = plan.canonical_type[module.functions[f.as_u32() as usize].as_u32() as usize];
                    (ty, i32::try_from(target as i64 - table_at[t] as i64).map_err(|_| "a table entry out of reach")?)
                }
            };
            bytes[at..at + 4].copy_from_slice(&ty.to_le_bytes());
            bytes[at + 4..at + 8].copy_from_slice(&rel.to_le_bytes());
        }
    }

    resolve(&mut bytes, &compiled, &functions, find)?;

    // The tail: memory 0's reserve past the image's end, zeroed by the kernel at spawn.
    let tail = match own.first() {
        Some(&m) => {
            let end = memory_at[m] + (1usize << opts.memory_reserve_log2);
            // A data segment past memory 0's reserve made the image longer than the memory may ever be: refused, never a tail that wraps.
            if bytes.len() > end {
                return Err(format!("a data segment ends past memory 0's reserve (2^{} bytes): raise --reserve", opts.memory_reserve_log2));
            }
            (end - bytes.len()) as u64
        }
        None => 0,
    };
    finish(bytes, functions, text_len, tail, vec![], (0, 0), false, opts)
}

/// A data area for `link_data`: its symbol (in `NS_DATA`), its alignment, its bytes.
pub struct Blob {
    pub sym: u32,
    pub align: usize,
    pub bytes: Vec<u8>,
}

/// A 32-bit cell `at` bytes into blob `blob`, filled with `target`'s offset less `base`'s once both are placed (a vtable slot: the method's offset from the class table).
pub struct Fixup {
    pub blob: u32,
    pub at: usize,
    pub target: UserExternalName,
    pub base: UserExternalName,
}

/// What a front end other than WebAssembly's hands the linker: its data areas in order, the cells that point into the code, the heap that follows the image, the names it imports, and the library that defines them.
pub struct Data<'a> {
    pub blobs: Vec<Blob>,
    pub fixups: Vec<Fixup>,
    /// The heap's symbol: placed on the page after the image's last byte, its reserve (2^`opts.memory_reserve_log2` bytes) the zeroed tail the kernel maps past the image.
    pub heap: u32,
    /// The imported names, by index in `NS_IMPORT`: each call of one lands on the library's member of that name (dex/abi.rs `symbol`), or on the function named `unresolved_stub` where no library defines it.
    pub imports: Vec<String>,
    pub unresolved_stub: UserExternalName,
    /// A masked library (crate/android's ELF, elf.rs) whose text joins the image's and whose data follows it, and whose symbols the imports and `NS_LIBRARY` names bind to.
    pub library: Option<&'a Library>,
    /// The zeroed bytes the kernel maps past the image: the bump heap's reserve, or 0 where the library's collector holds the heap.
    pub tail: u64,
}

/// Link a front end's functions and data (the DEX path, docs/APK.md "The runtime model"): the code as `link` lays it, a library's text after it on its own page and the library's data at the same distance past it as its own link put it, the blobs from the next page, the heap on the page after them, every reference resolved, the checker over all of it.
/// The library is placed whole: its text and data keep the distances its own link gave them, and it starts on a page, so every ADRP in it lands as it did; it runs its own relocations at its start (ferros_sys `relocate`, from its `__image_start`).
pub fn link_data(compiled: Vec<Compiled>, data: &Data, opts: &Options) -> Result<Image, String> {
    let (mut bytes, mut functions) = lay_out_code(&compiled);
    let mut place = (0, 0);
    if let Some(lib) = data.library {
        while bytes.len() % PAGE != 0 {
            bytes.extend_from_slice(&BRK_0.to_le_bytes());
        }
        place = (bytes.len(), lib.text_len);
        functions.push(Function { name: UserExternalName::new(NS_LIBRARY, LIB_TEXT), offset: bytes.len(), len: lib.text_len });
        bytes.extend_from_slice(&lib.image[..lib.text_len]);
    }
    let text_len = bytes.len();
    if let Some(lib) = data.library {
        bytes.extend_from_slice(&lib.image[lib.text_len..]);
    }
    bytes.resize(align(bytes.len(), PAGE), 0);
    let mut symbols: Vec<(UserExternalName, usize)> = functions.iter().map(|f| (f.name.clone(), f.offset)).collect();
    // Each import's place: the library's member of its symbol, or the stub (listed as unresolved).
    let mut unresolved = vec![];
    for (k, name) in data.imports.iter().enumerate() {
        match data.library.and_then(|l| l.symbol(&crate::dex::abi::symbol(name))) {
            Some(at) => symbols.push((UserExternalName::new(NS_IMPORT, k as u32), place.0 + at as usize)),
            None => unresolved.push(name.clone()),
        }
    }
    if let Some(lib) = data.library {
        use crate::dex::abi::{ALLOC, ALLOC_QUIET, FMOD, MAIN, MISSING};
        for (name, index, what) in [(MAIN, LIB_MAIN, "its host loop"), (ALLOC, LIB_ALLOC, "its collector's allocator"), (ALLOC_QUIET, LIB_ALLOC_QUIET, "its allocator that never collects"), (FMOD, LIB_FMOD, "Java's floating remainder"), (MISSING, LIB_MISSING, "its word for a member it lacks")] {
            let at = lib.symbol(name).ok_or_else(|| format!("the library defines no {name}, {what}"))?;
            symbols.push((UserExternalName::new(NS_LIBRARY, index), place.0 + at as usize));
        }
    }
    for b in &data.blobs {
        bytes.resize(align(bytes.len(), b.align), 0);
        symbols.push((UserExternalName::new(NS_DATA, b.sym), bytes.len()));
        bytes.extend_from_slice(&b.bytes);
    }
    bytes.resize(align(bytes.len(), PAGE), 0);
    symbols.push((UserExternalName::new(NS_DATA, data.heap), bytes.len()));
    // Sorted by (namespace, index) and searched by halving: a program as big as Keep has a hundred thousand functions and millions of references.
    let mut symbols: Vec<((u32, u32), usize)> = symbols.into_iter().map(|(n, at)| ((n.namespace, n.index), at)).collect();
    symbols.sort_unstable_by_key(|x| x.0);
    let lookup = |name: &UserExternalName| symbols.binary_search_by_key(&(name.namespace, name.index), |x| x.0).ok().map(|k| symbols[k].1);
    let stub = lookup(&data.unresolved_stub).ok_or("the unresolved-import stub is not among the functions")?;
    let find = |name: &UserExternalName| -> Result<usize, String> {
        if let Some(at) = lookup(name) {
            return Ok(at);
        }
        match name.namespace {
            NS_IMPORT if (name.index as usize) < data.imports.len() => Ok(stub),
            _ => Err(format!("no symbol {name:?}")),
        }
    };
    for f in &data.fixups {
        let blob = find(&UserExternalName::new(NS_DATA, f.blob))?;
        let rel = find(&f.target)? as i64 - find(&f.base)? as i64;
        let rel = i32::try_from(rel).map_err(|_| format!("a data cell's target {:?} is out of an i32's reach", f.target))?;
        bytes[blob + f.at..blob + f.at + 4].copy_from_slice(&rel.to_le_bytes());
    }
    resolve(&mut bytes, &compiled, &functions, find)?;
    // A library's own allocations (Rust's, the Java heap's pages among them) grow the arc as they need: the header says the heap grows.
    finish(bytes, functions, text_len, data.tail, unresolved, place, data.library.is_some(), opts)
}
