//! A ferros program's image for the demo build, the kernel in a browser page (kernel/src/demo.rs).
//! A device's image is the program's flat code behind a 56-byte header (ferros_sys `entry!`; kernel/src/process.rs `has_image_header`, `image_tail`). A page's is the same header before the WebAssembly module the same payload builds to, position independent, so the kernel sizes and maps its arc as it does a device's and the page's worker starts the module where the kernel put it (tools/web-kernel/host/os-worker.js).
//! The header, by byte: 0 nothing (a device's branch to its entry); 4 the flags word (bit 0 a heap that grows, bits 8 to 13 its start's log2); 8 "ferrosRT"; 16 the zeroed tail before the heap, the module's data plus 16 as a device's .bss plus 16; 24 the module's length; 32 its data's length; 40 its table's length; 48 the heap's ceiling. Words 24 to 40 are spare on a device and read by the page alone.
//! The module says its data and table lengths in its `dylink.0` section, and its heap's words in a section of its own, `ferros.image` (ferros_sys's WebAssembly `entry!`).
//!
//! page-image <module.wasm> <out.bin> [window's log2]
//! The window given is every address the page has for this program, its image, data, stack and heap together; the image's heap ceiling is the lesser of what that leaves and what the program declared. A page's memory is 32 bits wide and every program's window is a power of two of the 1.25 GiB they share (kernel/src/page/cachemap.rs `ARC_VA`, process.rs `arc_alloc_room`), so a ceiling "what the device holds" is cut here to what its build script gives it.
//! The window and not the heap is what is given, since a heap of a whole power of two with an image beside it takes a window of twice that (the map and the device's fgtw found no window free with three such on the page, 2026-12-18).

use std::process::exit;

/// The header's length (process.rs `has_image_header`).
const HEADER: usize = 56;
/// A window's log2 when none is given: 16 MiB.
const WINDOW_LOG2: u32 = 24;
/// What an arc holds besides its image, its zeroed tail and its heap (process.rs `arc_for`: the page before the code, the inline input, the stack and its guard, under 128 KiB together), as the one frame of 2 MiB an arc's size is rounded up to at the most.
const REST: u64 = 1 << 21;

fn fail(why: &str) -> ! {
    eprintln!("page-image: {why}");
    exit(1)
}

/// A file's bytes read in order. Every read is of a file from outside, so each is checked against its end.
struct Bytes<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    fn left(&self) -> usize {
        self.b.len() - self.at
    }
    fn take(&mut self, n: usize) -> &'a [u8] {
        // WHY the check: `n` is a length the file states; past its end is a broken file, said and refused.
        if n > self.left() {
            fail("the module ends inside a section");
        }
        let s = &self.b[self.at..self.at + n];
        self.at += n;
        s
    }
    /// An unsigned LEB128 number of at most 32 bits.
    fn leb(&mut self) -> u32 {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let byte = self.take(1)[0];
            v |= ((byte & 0x7F) as u64) << shift;
            if byte & 0x80 == 0 {
                break;
            }
            shift += 7;
            // WHY the check: a 32-bit number is five bytes at most; a longer run is a broken file, and the shift would pass the word's width.
            if shift > 28 {
                fail("a number in the module is longer than 32 bits");
            }
        }
        v as u32
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        fail("usage: page-image <module.wasm> <out.bin> [window's log2]");
    }
    let module = std::fs::read(&args[1]).unwrap_or_else(|e| fail(&format!("{}: {e}", args[1])));
    let given = args.get(3).map_or(WINDOW_LOG2, |a| a.parse().unwrap_or_else(|_| fail("the window's log2 is a number")));
    // WHY the check: the window is an address count of a 32-bit memory, under 2^32; a larger log2 is a mistake in the build script.
    if given > 31 {
        fail("the window's log2 is at most 31: a page's memory is 32 bits wide");
    }
    let mut r = Bytes { b: &module, at: 0 };
    if r.take(8) != b"\0asm\x01\0\0\0" {
        fail("not a WebAssembly module (its first eight bytes)");
    }
    let (mut data, mut align, mut table) = (None, 0u32, 0u32);
    let (mut flags, mut declared) = (0u32, 0u64);
    while r.left() != 0 {
        let id = r.take(1)[0];
        let len = r.leb() as usize;
        let mut s = Bytes { b: r.take(len), at: 0 };
        // Only the custom sections (0) are read; the rest is the browser's to check.
        if id != 0 {
            continue;
        }
        let n = s.leb() as usize;
        match s.take(n) {
            b"dylink.0" => {
                while s.left() != 0 {
                    let kind = s.take(1)[0];
                    let n = s.leb() as usize;
                    let mut sub = Bytes { b: s.take(n), at: 0 };
                    // Subsection 1: the memory's size and alignment's log2, the table's size and alignment's log2.
                    if kind == 1 {
                        data = Some(sub.leb());
                        align = sub.leb();
                        table = sub.leb();
                    }
                }
            }
            b"ferros.image" => {
                flags = u32::from_le_bytes(s.take(4).try_into().unwrap());
                declared = u64::from_le_bytes(s.take(8).try_into().unwrap());
            }
            _ => {}
        }
    }
    let Some(data) = data else { fail("the module has no dylink.0 section: build it position independent (tools/web-demo.sh)") };
    // The page puts the module's data right after the image, so the image is padded to end on the data's alignment, 16 at the least. An image begins a page into its arc (process.rs `CODE`) and an arc on a frame, so an alignment up to a page holds wherever the arc is; a module whose data wants more is refused here, not started askew.
    if align > 12 {
        fail(&format!("the module's data is aligned to 2^{align}, and an image's place only to 2^12"));
    }
    let pad = 1usize << align.max(4);
    let data = (data as u64).next_multiple_of(16);
    let padded = (HEADER + module.len()).next_multiple_of(pad) as u64;
    // The window's addresses the image, its zeroed tail and the arc's other parts leave for the heap.
    // WHY checked: a module larger than the window given is a mistake in the build script, said here; unchecked, the subtraction wraps and the image declares a heap of nearly 2^64.
    let Some(room) = (1u64 << given).checked_sub(padded + data + 16 + REST) else { fail("the window given is smaller than the module and its data") };
    // The lesser of what the program declared and what its page has addresses for. A program that declared no heap (its own static one) keeps none.
    let ceiling = declared.min(room);
    let mut out = vec![0u8; HEADER];
    out[4..8].copy_from_slice(&flags.to_le_bytes());
    out[8..16].copy_from_slice(b"ferrosRT");
    out[16..24].copy_from_slice(&(data + 16).to_le_bytes());
    out[24..32].copy_from_slice(&(module.len() as u64).to_le_bytes());
    out[32..40].copy_from_slice(&data.to_le_bytes());
    out[40..48].copy_from_slice(&(table as u64).to_le_bytes());
    out[48..56].copy_from_slice(&ceiling.to_le_bytes());
    out.extend_from_slice(&module);
    out.resize(out.len().next_multiple_of(pad), 0);
    std::fs::write(&args[2], &out).unwrap_or_else(|e| fail(&format!("{}: {e}", args[2])));
    println!("page-image: {} -> {}: A#{} bytes, data A#{}, table A#{}, flags G#{flags:X}, heap ceiling G#{ceiling:X}", args[1], args[2], out.len(), data, table);
}
