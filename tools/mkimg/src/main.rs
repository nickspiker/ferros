//! ferros-mkimg — build flashable images and manage the trust chain.
//!
//! ## Usage
//!
//! ```text
//! # Build flat binary from ELF:
//! ferros-mkimg flat kernel.elf -o ferros.bin
//!
//! # Build Android boot.img for fastboot:
//! ferros-mkimg boot kernel.elf -o ferros.img
//!
//! # Generate the ferros Ed25519 key (keys/ferros.key.vsf, VSF: ferros_kist::secret; and keys/ferros.pub):
//! ferros-mkimg keygen -o keys/
//!
//! # Sign a kernel binary:
//! ferros-mkimg sign-kernel kernel.elf --key keys/ferros.key.vsf -o kernel.signed
//!
//! # Build signed seed boot.img:
//! ferros-mkimg seed seed.elf --key keys/ferros.key.vsf -o seed.img
//!
//! # The signed seed as the flat image the hv gate packs (`gate --ferros`), in place of a boot image:
//! ferros-mkimg seed seed.elf --key keys/ferros.key.vsf --flat -o seed.bin
//!
//! # Generate a random anchor key image:
//! ferros-mkimg anchor-key -o anchor.img
//! ```
//!
//! ## Android Boot Image Format
//!
//! Supports v4 (Android 13 GKI — required for Pixel 8 / Tensor G3):
//!
//! ```text
//! boot_img_hdr_v4: 0x000   8       Magic: "ANDROID!" 0x008   4       kernel_size 0x00C   4       ramdisk_size (0) 0x010   4       os_version (0) 0x014   4       header_size (1584) 0x018   16      reserved (zeros) 0x028   4       header_version (4) 0x02C   1536    cmdline 0x62C   4       signature_size (0)
//! ```
//!
//! Page size is always 4096 for v3/v4. No kernel_addr field — ABL uses the ARM64 Image header's text_offset instead.
//!
//! Tensor G3 ABL requires the kernel payload LZ4-compressed (legacy frame, magic G#02214C18) — see BOOT.md "Tensor G3 ABL facts".
//! `--pad <MiB>` pads the flat binary and patches the ARM64 Image header image_size to match, for bisecting ABL's silent minimum-size rejection.

mod avb;

use std::env;
use std::fs;
use std::io::{self, Write};
use std::process;

use flate2::Compression;
use flate2::write::GzEncoder;

fn main() {
    let args: Vec<String> = env::args().collect();

    if args.len() < 2 {
        usage();
        process::exit(1);
    }

    match args[1].as_str() {
        "flat" => cmd_flat(&args[2..]),
        "boot" => cmd_boot(&args[2..]),
        "keygen" => cmd_keygen(&args[2..]),
        "sign-kernel" => cmd_sign_kernel(&args[2..]),
        "seed" => cmd_seed(&args[2..]),
        "anchor-key" => cmd_anchor_key(&args[2..]),
        "avb-keygen" => cmd_avb_keygen(&args[2..]),
        "vbmeta-info" => cmd_vbmeta_info(&args[2..]),
        "avb-pubkey" => cmd_avb_pubkey(&args[2..]),
        "avb-sign" => cmd_avb_sign(&args[2..]),
        "avb-footer" => cmd_avb_footer(&args[2..]),
        "gate" => cmd_gate(&args[2..]),
        "unpack-kernel" => cmd_unpack_kernel(&args[2..]),
        "vendor-ramdisk" => cmd_vendor_ramdisk(&args[2..]),
        "help" | "--help" | "-h" => usage(),
        _ => {
            eprintln!("Unknown command: {}", args[1]);
            usage();
            process::exit(1);
        }
    }
}

fn usage() {
    eprintln!("ferros-mkimg — build flashable images + trust chain");
    eprintln!();
    eprintln!("Usage:");
    eprintln!("  ferros-mkimg flat <kernel.elf> -o <output.bin>");
    eprintln!("  ferros-mkimg boot <kernel.elf> [--pad <MiB>] -o <output.img>");
    eprintln!("  ferros-mkimg keygen -o <dir/>");
    eprintln!("  ferros-mkimg sign-kernel <kernel.elf> --key <secret .key.vsf> -o <kernel.signed>");
    eprintln!("  ferros-mkimg seed <seed.elf> --key <secret .key.vsf> [--pad <MiB>] -o <seed.img>");
    eprintln!("  ferros-mkimg seed <seed.elf> --key <secret .key.vsf> --flat -o <seed.bin>   (the signed seed as the gate's packed image: gate --ferros <seed.bin>)");
    eprintln!("  ferros-mkimg anchor-key -o <anchor.img>");
    eprintln!("  ferros-mkimg avb-keygen -o <keys dir>                 (RSA-4096 for avb_custom_key, as <dir>/avb.vsf: kgr + kvr)");
    eprintln!("  ferros-mkimg avb-pubkey --key <avb.vsf> -o <avb_custom_key.bin>");
    eprintln!("  ferros-mkimg vbmeta-info <vbmeta.img>");
    eprintln!("  ferros-mkimg gate --hv <hv.bin> --image <Linux Image> [--ferros <ferros.bin>] [--cmdline <s>] -o <boot.img>");
    eprintln!("  ferros-mkimg unpack-kernel --boot <boot.img> -o <Image>");
    eprintln!("  ferros-mkimg vendor-ramdisk <vendor_boot.img> [--index N] --extract <ramdisk> | --replace <ramdisk> -o <out.img>");
    eprintln!("  ferros-mkimg avb-footer --key <avb.vsf> --google-boot <boot.img> --image <boot.img> -o <partition.img>   (the image with its own footer, for an unlocked device)");
    eprintln!("  ferros-mkimg avb-sign --key <avb.vsf> --google-vbmeta <vbmeta.img> --google-boot <boot.img> --gate <gate.img> --out-vbmeta <vbmeta.img> --out-boot <boot.img>");
}

// ---------------------------------------------------------------------------
// ELF parsing (minimal, aarch64 only)
// ---------------------------------------------------------------------------

const ELF_MAGIC: [u8; 4] = [0x7F, b'E', b'L', b'F'];
const PT_LOAD: u32 = 1;

struct ElfSegment {
    vaddr: u64,
    file_offset: u64,
    file_size: u64,
    mem_size: u64,
}

fn parse_elf_segments(data: &[u8]) -> Vec<ElfSegment> {
    // Verify magic
    if data.len() < 64 || data[0..4] != ELF_MAGIC {
        eprintln!("Error: not a valid ELF file");
        process::exit(1);
    }

    // Verify 64-bit, little-endian, aarch64
    if data[4] != 2 {
        eprintln!("Error: not a 64-bit ELF");
        process::exit(1);
    }
    if data[5] != 1 {
        eprintln!("Error: not little-endian");
        process::exit(1);
    }

    let e_phoff = u64::from_le_bytes(data[32..40].try_into().unwrap()) as usize;
    let e_phentsize = u16::from_le_bytes(data[54..56].try_into().unwrap()) as usize;
    let e_phnum = u16::from_le_bytes(data[56..58].try_into().unwrap()) as usize;

    let mut segments = Vec::new();

    for i in 0..e_phnum {
        let off = e_phoff + i * e_phentsize;
        let p_type = u32::from_le_bytes(data[off..off + 4].try_into().unwrap());

        if p_type == PT_LOAD {
            let p_offset = u64::from_le_bytes(data[off + 8..off + 16].try_into().unwrap());
            let p_vaddr = u64::from_le_bytes(data[off + 16..off + 24].try_into().unwrap());
            let p_filesz = u64::from_le_bytes(data[off + 32..off + 40].try_into().unwrap());
            let p_memsz = u64::from_le_bytes(data[off + 40..off + 48].try_into().unwrap());

            segments.push(ElfSegment {
                vaddr: p_vaddr,
                file_offset: p_offset,
                file_size: p_filesz,
                mem_size: p_memsz,
            });
        }
    }

    if segments.is_empty() {
        eprintln!("Error: no PT_LOAD segments found");
        process::exit(1);
    }

    segments.sort_by_key(|s| s.vaddr);
    segments
}

/// Convert ELF to flat binary — concatenate all PT_LOAD segments into a single contiguous image starting at the lowest vaddr.
fn elf_to_flat(elf_data: &[u8]) -> Vec<u8> {
    let segments = parse_elf_segments(elf_data);
    let base_addr = segments[0].vaddr;

    // Calculate total size needed
    let last = segments.last().unwrap();
    let total_size = (last.vaddr - base_addr + last.mem_size) as usize;

    let mut flat = vec![0u8; total_size];

    for seg in &segments {
        let dest_offset = (seg.vaddr - base_addr) as usize;
        let src_start = seg.file_offset as usize;
        let src_end = src_start + seg.file_size as usize;

        if src_end <= elf_data.len() {
            flat[dest_offset..dest_offset + seg.file_size as usize]
                .copy_from_slice(&elf_data[src_start..src_end]);
        }

        eprintln!(
            "  LOAD: vaddr=G#{:08x} filesz={} memsz={} -> offset G#{:x}",
            seg.vaddr, seg.file_size, seg.mem_size, dest_offset
        );
    }

    eprintln!("  Flat binary: {} bytes ({:.1} KB)", flat.len(), flat.len() as f64 / 1024.0);
    flat
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

fn cmd_flat(args: &[String]) {
    let (input, output) = parse_io_args(args);
    let elf_data = fs::read(&input).unwrap_or_else(|e| {
        eprintln!("Error reading {}: {}", input, e);
        process::exit(1);
    });

    eprintln!("Converting ELF to flat binary: {}", input);
    let flat = elf_to_flat(&elf_data);
    write_output(&output, &flat);
    eprintln!("Wrote {} -> {}", input, output);
}

fn cmd_boot(args: &[String]) {
    let (args, pad_mib) = extract_pad(args);
    let (input, output) = parse_io_args(&args);
    let elf_data = fs::read(&input).unwrap_or_else(|e| {
        eprintln!("Error reading {}: {}", input, e);
        process::exit(1);
    });

    eprintln!("Building Android boot image: {}", input);
    let mut flat = elf_to_flat(&elf_data);
    if let Some(mib) = pad_mib {
        flat = pad_kernel(flat, mib);
    }
    let boot_img = make_boot_img(&flat);
    write_output(&output, &boot_img);
    eprintln!("Wrote boot.img -> {} ({} bytes)", output, boot_img.len());
}

/// Split off `--pad <MiB>` from an arg list so positional parsing stays simple.
fn extract_pad(args: &[String]) -> (Vec<String>, Option<usize>) {
    let mut out = Vec::with_capacity(args.len());
    let mut pad = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--pad" && i + 1 < args.len() {
            pad = args[i + 1].parse::<usize>().ok();
            if pad.is_none() {
                eprintln!("Error: --pad expects a size in MiB, got '{}'", args[i + 1]);
                process::exit(1);
            }
            i += 2;
        } else {
            out.push(args[i].clone());
            i += 1;
        }
    }
    (out, pad)
}

/// Pad a flat kernel binary with zeros to `pad_mib` MiB and patch the ARM64 Image header's image_size (offset G#10) to match.
/// ABL silently rejects small kernels (12KB failed, 37MB ran — see BOOT.md); patching image_size is what makes the pad experiment test the suspected header validation, not just the file size.
fn pad_kernel(mut flat: Vec<u8>, pad_mib: usize) -> Vec<u8> {
    let target = pad_mib * 1024 * 1024;
    if flat.len() >= target {
        eprintln!("  Pad: binary already {} bytes >= {} MiB, leaving as-is", flat.len(), pad_mib);
        return flat;
    }
    if flat.len() < 0x40 || &flat[0x38..0x3C] != b"ARM\x64" {
        eprintln!("Error: flat binary has no ARM64 Image header magic at G#38 — cannot pad/patch image_size");
        process::exit(1);
    }
    flat.resize(target, 0);
    let sz = flat.len() as u64;
    flat[0x10..0x18].copy_from_slice(&sz.to_le_bytes());
    eprintln!("  Padded to {} MiB, image_size patched to G#{:X}", pad_mib, sz);
    flat
}

fn cmd_anchor_key(args: &[String]) {
    let output = if args.len() >= 2 && args[0] == "-o" {
        args[1].clone()
    } else {
        "anchor.img".to_string()
    };

    // Generate 32 bytes of random key material. On a real system this would use /dev/urandom or a CSPRNG. For dev, we use a deterministic-but-unique seed from the timestamp.
    let mut key = [0u8; 32];

    // Read from /dev/urandom
    if let Ok(urandom) = fs::read("/dev/urandom") {
        key.copy_from_slice(&urandom[..32]);
    } else {
        // Fallback: use process ID and timestamp as entropy
        let pid = process::id();
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        for i in 0..32 {
            key[i] = ((time >> (i % 16 * 8)) ^ (pid as u128)) as u8;
        }
    }

    // Anchor key image format: [0..8]   magic: "FEANCH01" (ferros anchor v01) [8..40]  32-byte anchor key [40..48] ring_size as u64 LE (default 4096 slots) [48..64] reserved (zeros)
    let mut img = vec![0u8; 64];
    img[0..8].copy_from_slice(b"FEANCH01");
    img[8..40].copy_from_slice(&key);
    let ring_size: u64 = 4096;
    img[40..48].copy_from_slice(&ring_size.to_le_bytes());

    write_output(&output, &img);
    eprintln!("Wrote anchor key image -> {} (32-byte key, {} ring slots)", output, ring_size);
    eprintln!("Flash with: fastboot flash ferros_anchor {}", output);
}

// ---------------------------------------------------------------------------
// Android boot image construction
// ---------------------------------------------------------------------------

/// Build an Android boot image (v2 format) wrapping a gzip-compressed kernel.
///
/// This matches the format confirmed working on FP5 (QCM6490) per U-Boot docs: mkbootimg --pagesize 4096 --header_version 2 --kernel_offset 0x00008000
///
/// ABL detects gzip magic (0x1f8b) and decompresses before loading. After decompression, it reads the ARM64 Image header's text_offset.
///
/// boot_img_hdr_v0/v1/v2 layout: 0x000  8     magic "ANDROID!" 0x008  4     kernel_size 0x00C  4     kernel_addr (base + kernel_offset) 0x010  4     ramdisk_size (0) 0x014  4     ramdisk_addr 0x018  4     second_size (0) 0x01C  4     second_addr 0x020  4     tags_addr 0x024  4     page_size (4096) 0x028  4     header_version (2) 0x02C  4     os_version (0) 0x030  16    name 0x040  512   cmdline 0x240  32    id 0x260  1024  extra_cmdline -- v1 fields -- 0x660  4     recovery_dtbo_size (0) 0x664  8     recovery_dtbo_offset (0) 0x66C  4     header_size -- v2 fields -- 0x670  4     dtb_size (0) 0x674  8     dtb_addr (0)
fn make_boot_img(kernel: &[u8]) -> Vec<u8> {
    // The cold ferros image: os_version as GrapheneOS wrote it, no command line.
    eprintln!("  Kernel: {} bytes (uncompressed)", kernel.len());
    let kernel = lz4_legacy_compress(kernel);
    eprintln!("  Kernel: {} bytes (LZ4 legacy)", kernel.len());
    boot_img_v4(&kernel, 0x200001A3, "")
}

/// A boot image v4 around an already LZ4-legacy kernel, no ramdisk: the header (magic, kernel_size, ramdisk_size 0, os_version, header_size 1584, header_version 4, cmdline, signature_size 0) padded to a 4 KiB page, then the kernel padded to a page.
fn boot_img_v4(kernel: &[u8], os_version: u32, cmdline: &str) -> Vec<u8> {
    // Pixel 8 ABL requires boot image header v4 (GKI 2.0 format). v4 extends v3 with a signature_size field at the end.
    //
    // boot_img_hdr_v4 layout: 0x000  8     magic "ANDROID!" 0x008  4     kernel_size 0x00C  4     ramdisk_size (0) 0x010  4     os_version 0x014  4     header_size (1584) 0x018  16    reserved (zeros) 0x028  4     header_version (4) 0x02C  1536  cmdline (zeros) 0x62C  4     signature_size (0 — v4 addition) Total header: 1584 bytes, padded to 4096
    const PAGE_SIZE: usize = 4096;
    const HEADER_VERSION: u32 = 4;
    const HEADER_SIZE: u32 = 1584;

    // Tensor G3 ABL requires the kernel LZ4-compressed (legacy frame): it decompresses, then jumps to the ARM64 Image entry (BOOT.md "Tensor G3 ABL facts").

    // Build the header (padded to page_size)
    let mut header = vec![0u8; PAGE_SIZE];

    header[0..8].copy_from_slice(b"ANDROID!");
    write_le32(&mut header, 0x008, kernel.len() as u32);      // kernel_size
    write_le32(&mut header, 0x00C, 0);                        // ramdisk_size
    write_le32(&mut header, 0x010, os_version);
    write_le32(&mut header, 0x014, HEADER_SIZE);               // header_size
    // 0x018..0x028: reserved (zeros)
    write_le32(&mut header, 0x028, HEADER_VERSION);            // header_version = 4
    // 0x02C..0x62C: cmdline (1536 bytes, NUL-terminated)
    assert!(cmdline.len() < 1536, "cmdline over 1535 bytes");
    header[0x02C..0x02C + cmdline.len()].copy_from_slice(cmdline.as_bytes());
    write_le32(&mut header, 0x62C, 0);                        // signature_size = 0

    // Pad kernel to page boundary
    let kernel_pages = (kernel.len() + PAGE_SIZE - 1) / PAGE_SIZE;
    let mut kernel_padded = vec![0u8; kernel_pages * PAGE_SIZE];
    kernel_padded[..kernel.len()].copy_from_slice(&kernel);

    let mut img = header;
    img.extend_from_slice(&kernel_padded);

    eprintln!("  Boot image v4: {} header + {} kernel = {} total",
        PAGE_SIZE, kernel_padded.len(), img.len());

    img
}

/// LZ4 legacy frame (magic G#02214C18 on the wire, u32 G#184C2102 LE): magic, then per 8 MiB input block a u32 LE compressed size + raw LZ4 block.
/// This is the only compression Tensor ABL accepts for the kernel payload.
fn lz4_legacy_compress(data: &[u8]) -> Vec<u8> {
    const LZ4_LEGACY_MAGIC: u32 = 0x184C2102;
    const LZ4_LEGACY_BLOCK: usize = 8 * 1024 * 1024;

    let mut out = Vec::with_capacity(data.len() / 2 + 16);
    out.extend_from_slice(&LZ4_LEGACY_MAGIC.to_le_bytes());
    for chunk in data.chunks(LZ4_LEGACY_BLOCK) {
        let block = lz4_flex::block::compress(chunk);
        out.extend_from_slice(&(block.len() as u32).to_le_bytes());
        out.extend_from_slice(&block);
    }
    out
}

#[allow(dead_code)]
fn gzip_compress(data: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn write_le32(buf: &mut [u8], offset: usize, val: u32) {
    buf[offset..offset + 4].copy_from_slice(&val.to_le_bytes());
}

/// Simple hash for the boot image ID field. Not cryptographic — just for identification in fastboot output.
#[allow(dead_code)]
fn simple_hash(data: &[u8]) -> [u8; 32] {
    let mut hash = [0u8; 32];
    for (i, &byte) in data.iter().enumerate() {
        hash[i % 32] ^= byte;
        hash[(i + 7) % 32] = hash[(i + 7) % 32].wrapping_add(byte);
    }
    hash
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn parse_io_args(args: &[String]) -> (String, String) {
    if args.is_empty() {
        eprintln!("Error: missing input file");
        usage();
        process::exit(1);
    }

    let input = args[0].clone();
    let output = if args.len() >= 3 && args[1] == "-o" {
        args[2].clone()
    } else {
        // Default output name
        let stem = input.rsplit('/').next().unwrap_or(&input);
        let stem = stem.split('.').next().unwrap_or(stem);
        format!("{}.bin", stem)
    };

    (input, output)
}

fn write_output(path: &str, data: &[u8]) {
    if path == "-" {
        io::stdout().write_all(data).unwrap();
    } else {
        fs::write(path, data).unwrap_or_else(|e| {
            eprintln!("Error writing {}: {}", path, e);
            process::exit(1);
        });
    }
}

/// Find a named argument value: --key <val> or -k <val>.
fn find_arg<'a>(args: &'a [String], long: &str, short: &str) -> Option<&'a str> {
    for i in 0..args.len().saturating_sub(1) {
        if args[i] == long || args[i] == short {
            return Some(&args[i + 1]);
        }
    }
    None
}

/// Load Ed25519 secret key from file (64 bytes).
/// The signing key from its VSF file (section `developer_key` { label a, seed kge }), read thru ferros_kist::secret, the one reader the bridge and kistcat use; only the seed is used here. The file's bytes are wiped once read; a raw key file (this tool's old 64-byte form) is refused, naming the conversion.
fn load_secret_key(path: &str) -> ed25519_compact::SecretKey {
    let mut data = fs::read(path).unwrap_or_else(|e| {
        eprintln!("Error reading key {}: {}", path, e);
        process::exit(1);
    });
    let read = ferros_kist::secret::read(&data);
    data.fill(0);
    let (_, seed) = read.unwrap_or_else(|e| {
        eprintln!("Error: key {}: {}", path, e);
        process::exit(1);
    });
    let seed = ed25519_compact::Seed::new(seed);
    let sk = ed25519_compact::KeyPair::from_seed(seed).sk;
    seed.wipe();
    sk
}

// ---------------------------------------------------------------------------
// ELF symbol table parsing
// ---------------------------------------------------------------------------

const SHT_SYMTAB: u32 = 2;

/// Find a symbol's virtual address in an ELF file by name.
fn elf_find_symbol(elf_data: &[u8], name: &str) -> Option<u64> {
    if elf_data.len() < 64 || elf_data[0..4] != ELF_MAGIC { return None; }

    let e_shoff = u64::from_le_bytes(elf_data[40..48].try_into().ok()?) as usize;
    let e_shentsize = u16::from_le_bytes(elf_data[58..60].try_into().ok()?) as usize;
    let e_shnum = u16::from_le_bytes(elf_data[60..62].try_into().ok()?) as usize;

    // Find SHT_SYMTAB and its string table
    for i in 0..e_shnum {
        let sh = e_shoff + i * e_shentsize;
        if sh + e_shentsize > elf_data.len() { break; }

        let sh_type = u32::from_le_bytes(elf_data[sh + 4..sh + 8].try_into().ok()?);
        if sh_type != SHT_SYMTAB { continue; }

        let sh_offset = u64::from_le_bytes(elf_data[sh + 24..sh + 32].try_into().ok()?) as usize;
        let sh_size = u64::from_le_bytes(elf_data[sh + 32..sh + 40].try_into().ok()?) as usize;
        let sh_entsize = u64::from_le_bytes(elf_data[sh + 56..sh + 64].try_into().ok()?) as usize;
        let sh_link = u32::from_le_bytes(elf_data[sh + 40..sh + 44].try_into().ok()?) as usize;

        if sh_entsize == 0 { continue; }

        // Get string table for this symtab
        let strtab_sh = e_shoff + sh_link * e_shentsize;
        let strtab_off = u64::from_le_bytes(
            elf_data[strtab_sh + 24..strtab_sh + 32].try_into().ok()?
        ) as usize;

        // Iterate symbols
        let num_syms = sh_size / sh_entsize;
        for j in 0..num_syms {
            let sym = sh_offset + j * sh_entsize;
            if sym + sh_entsize > elf_data.len() { break; }

            let st_name = u32::from_le_bytes(
                elf_data[sym..sym + 4].try_into().ok()?
            ) as usize;
            let st_value = u64::from_le_bytes(
                elf_data[sym + 8..sym + 16].try_into().ok()?
            );

            // Read null-terminated name from strtab
            let name_start = strtab_off + st_name;
            if name_start >= elf_data.len() { continue; }
            let name_end = elf_data[name_start..]
                .iter()
                .position(|&b| b == 0)
                .map(|p| name_start + p)
                .unwrap_or(elf_data.len());
            let sym_name = std::str::from_utf8(&elf_data[name_start..name_end]).ok()?;

            if sym_name == name {
                return Some(st_value);
            }
        }
    }
    None
}

/// Find a symbol whose name ends with the given suffix (for Rust-mangled names). E.g. suffix "PUBKEY" matches "_ZN11ferros_seed6PUBKEY17h...E".
fn elf_find_symbol_suffix(elf_data: &[u8], suffix: &str) -> Option<u64> {
    if elf_data.len() < 64 || elf_data[0..4] != ELF_MAGIC { return None; }

    let e_shoff = u64::from_le_bytes(elf_data[40..48].try_into().ok()?) as usize;
    let e_shentsize = u16::from_le_bytes(elf_data[58..60].try_into().ok()?) as usize;
    let e_shnum = u16::from_le_bytes(elf_data[60..62].try_into().ok()?) as usize;

    for i in 0..e_shnum {
        let sh = e_shoff + i * e_shentsize;
        if sh + e_shentsize > elf_data.len() { break; }

        let sh_type = u32::from_le_bytes(elf_data[sh + 4..sh + 8].try_into().ok()?);
        if sh_type != SHT_SYMTAB { continue; }

        let sh_offset = u64::from_le_bytes(elf_data[sh + 24..sh + 32].try_into().ok()?) as usize;
        let sh_size = u64::from_le_bytes(elf_data[sh + 32..sh + 40].try_into().ok()?) as usize;
        let sh_entsize = u64::from_le_bytes(elf_data[sh + 56..sh + 64].try_into().ok()?) as usize;
        let sh_link = u32::from_le_bytes(elf_data[sh + 40..sh + 44].try_into().ok()?) as usize;

        if sh_entsize == 0 { continue; }

        let strtab_sh = e_shoff + sh_link * e_shentsize;
        let strtab_off = u64::from_le_bytes(
            elf_data[strtab_sh + 24..strtab_sh + 32].try_into().ok()?
        ) as usize;

        let num_syms = sh_size / sh_entsize;
        for j in 0..num_syms {
            let sym = sh_offset + j * sh_entsize;
            if sym + sh_entsize > elf_data.len() { break; }

            let st_name = u32::from_le_bytes(
                elf_data[sym..sym + 4].try_into().ok()?
            ) as usize;
            let st_value = u64::from_le_bytes(
                elf_data[sym + 8..sym + 16].try_into().ok()?
            );

            let name_start = strtab_off + st_name;
            if name_start >= elf_data.len() { continue; }
            let name_end = elf_data[name_start..]
                .iter()
                .position(|&b| b == 0)
                .map(|p| name_start + p)
                .unwrap_or(elf_data.len());
            let sym_name = std::str::from_utf8(&elf_data[name_start..name_end]).ok()?;

            // Rust mangling: look for the suffix between length prefix and hash suffix e.g. _ZN11ferros_seed6PUBKEY17h...E contains "PUBKEY"
            if sym_name.contains(suffix) && st_value != 0 {
                return Some(st_value);
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Synthesizer commands
// ---------------------------------------------------------------------------

const SIGNED_TRAILER_MAGIC: &[u8; 8] = b"FERROSIG";

/// Generate the ferros Ed25519 key: `<dir>/ferros.key.vsf` (ferros_kist::secret's form, label FERROS_PROJECT; owner-only from creation) and its public key `<dir>/ferros.pub`. Refuses if either exists: a key is never overwritten.
fn cmd_keygen(args: &[String]) {
    let dir = if args.len() >= 2 && args[0] == "-o" {
        args[1].clone()
    } else {
        "keys".to_string()
    };

    fs::create_dir_all(&dir).unwrap_or_else(|e| {
        eprintln!("Error creating {}: {}", dir, e);
        process::exit(1);
    });

    let secret_path = format!("{}/ferros.key.vsf", dir);
    let pub_path = format!("{}/ferros.pub", dir);
    let new_file = |path: &str, mode: u32| {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(path).unwrap_or_else(|e| {
            eprintln!("Error: {}: {} (an existing key is never overwritten)", path, e);
            process::exit(1);
        })
    };

    let seed = ed25519_compact::Seed::generate();
    let pk = ed25519_compact::KeyPair::from_seed(seed).pk;
    let doc = ferros_kist::secret::document(ferros_kist::secret::FERROS_LABEL, &*seed, vsf::eagle_time_oscillations());
    seed.wipe();
    let doc = doc.unwrap_or_else(|e| {
        eprintln!("Error: the key document: {}", e);
        process::exit(1);
    });
    let mut secret = new_file(&secret_path, 0o600);
    std::io::Write::write_all(&mut secret, &doc).unwrap_or_else(|e| {
        eprintln!("Error writing {}: {}", secret_path, e);
        process::exit(1);
    });
    drop(secret);
    // Read back: the file on disk must make the same public key.
    if load_secret_key(&secret_path).public_key() != pk {
        eprintln!("Error: {}: the key read back is not the one generated: unusable", secret_path);
        process::exit(1);
    }
    let mut public = new_file(&pub_path, 0o644);
    std::io::Write::write_all(&mut public, pk.as_ref()).unwrap_or_else(|e| {
        eprintln!("Error writing {}: {}", pub_path, e);
        process::exit(1);
    });

    let fingerprint = blake3::hash(pk.as_ref());
    eprintln!("Generated Ed25519 key (VSF, label {})", ferros_kist::secret::FERROS_LABEL);
    eprintln!("  Secret: {}", secret_path);
    eprintln!("  Public: {}", pub_path);
    eprintln!("  Fingerprint: {}", &fingerprint.to_hex()[..16]);
}

/// The ferros signature on a seed or a kernel: Ed25519 over the label, one zero byte and the BLAKE3 (`ferros_seedcore::message`), never over the bare hash.
/// The seed's self-check and its kernel check verify exactly these bytes, by the same function.
fn sign_labelled(sk: &ed25519_compact::SecretKey, label: &[u8], hash: &[u8; 32]) -> [u8; 64] {
    *sk.sign(ferros_seedcore::message(label, hash).as_bytes(), None)
}

/// Sign a kernel binary: ELF → flat → BLAKE3 → Ed25519 over the labelled hash → .signed package.
fn cmd_sign_kernel(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: ferros-mkimg sign-kernel <kernel.elf> --key <secret> -o <output>");
        process::exit(1);
    }

    let input = &args[0];
    let output = find_arg(args, "-o", "-o").unwrap_or("kernel.signed");
    let key_path = find_arg(args, "--key", "-k");

    let elf_data = fs::read(input).unwrap_or_else(|e| {
        eprintln!("Error reading {}: {}", input, e);
        process::exit(1);
    });

    eprintln!("Signing kernel: {}", input);
    let flat = elf_to_flat(&elf_data);

    let hash = blake3::hash(&flat);
    eprintln!("  BLAKE3: {}", &hash.to_hex()[..16]);

    let mut sig = [0u8; 64];
    if let Some(kp) = key_path {
        let sk = load_secret_key(kp);
        sig = sign_labelled(&sk, ferros_seedcore::KERNEL_LABEL, hash.as_bytes());
        eprintln!("  Ed25519: signed");
    } else {
        eprintln!("  Ed25519: unsigned (dev build)");
    }

    // Build .signed package: [flat][size:u32 LE][hash:32][sig:64][FERROSIG]
    let mut signed = flat.clone();
    signed.extend_from_slice(&(flat.len() as u32).to_le_bytes());
    signed.extend_from_slice(hash.as_bytes());
    signed.extend_from_slice(&sig);
    signed.extend_from_slice(SIGNED_TRAILER_MAGIC);

    write_output(output, &signed);
    eprintln!("Wrote {} ({} bytes, kernel {} bytes)",
        output, signed.len(), flat.len());
}

/// The symbol a seed built with FERROS_PRODUCTION carries (seed/src/main.rs `FERROS_SEED_PRODUCTION`).
const PRODUCTION_SYMBOL: &str = "FERROS_SEED_PRODUCTION";

/// Why `seed` will not make this image, if it will not: a production seed is given a key, and the key patched into it is not all zeros.
/// The seed itself halts on a zero key (SEED INTEGRITY FAILURE); this keeps such an image from being made at all.
/// `key` is the public key that would be patched in, None when no `--key` was given. A development seed is never refused.
fn production_refusal(production: bool, key: Option<&[u8; 32]>) -> Option<&'static str> {
    match (production, key) {
        (false, _) => None,
        (true, None) => Some("a production seed (built with FERROS_PRODUCTION) is not made without a key: give --key"),
        (true, Some(key)) if *key == [0u8; 32] => Some("a production seed is not made with a public key of all zeros"),
        (true, Some(_)) => None,
    }
}

/// The seed's key and signature put into its flat image: the public key at `pubkey_off`, then the Ed25519 signature at `sig_off` over the labelled BLAKE3 of the first `bss_off` bytes, taken while the signature's 64 bytes are zero.
/// That range, `_start` to `__bss_start`, is what the seed's stub copies and what its self-check hashes (seed/src/main.rs `self_verify`).
fn sign_seed(flat: &mut [u8], pubkey_off: usize, sig_off: usize, bss_off: usize, sk: &ed25519_compact::SecretKey) -> blake3::Hash {
    flat[pubkey_off..pubkey_off + 32].copy_from_slice(sk.public_key().as_ref());
    flat[sig_off..sig_off + 64].fill(0);
    let hash = blake3::hash(&flat[..bss_off]);
    let signature = sign_labelled(sk, ferros_seedcore::SEED_LABEL, hash.as_bytes());
    flat[sig_off..sig_off + 64].copy_from_slice(&signature);
    hash
}

/// The seed's own self-check, run on the host over an image about to be written: `range` is the seed from its first byte to `__bss_start`, hashed with the signature's 64 bytes taken as zero, and the signature held to the key the image itself carries, under the seed's label.
/// The same steps as seed/src/main.rs `self_verify` with the same verifier (`ferros_seedcore::signed`); an image that fails here would halt at G#5EED_00F1 on the device.
fn seed_self_check(range: &[u8], pubkey_off: usize, sig_off: usize) -> bool {
    let key: [u8; 32] = range[pubkey_off..pubkey_off + 32].try_into().unwrap();
    let mut hasher = blake3::Hasher::new();
    hasher.update(&range[..sig_off]);
    hasher.update(&[0u8; 64]);
    hasher.update(&range[sig_off + 64..]);
    ferros_seedcore::signed(ferros_seedcore::SEED_LABEL, &key, hasher.finalize().as_bytes(), &range[sig_off..sig_off + 64])
}

/// Build the signed seed: ELF → patch pubkey+sig → boot.img, or with `--flat` the seed's own bytes as the hv gate packs them.
/// `--flat` writes the seed from its first byte to `__bss_start`, the range the signature covers and nothing after it: the gate copies those bytes to G#8008_0000 and enters them as the bootloader enters a boot image (hv/src/gate.rs `start_ferros`), and the seed's stub copies exactly that range to its link address and zeroes .bss itself.
fn cmd_seed(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: ferros-mkimg seed <seed.elf> --key <secret> [--pad <MiB>] [--flat] -o <output>");
        process::exit(1);
    }

    let (args, pad_mib) = extract_pad(args);
    let flat_out = args.iter().any(|a| a == "--flat");
    let args: Vec<String> = args.into_iter().filter(|a| a != "--flat").collect();
    let args = &args[..];
    // `--pad` grows a boot image past the bootloader's smallest; the gate's packed image has no such floor, and padding would put unsigned bytes after the signed range.
    if flat_out && pad_mib.is_some() {
        eprintln!("Error: --flat takes no --pad");
        process::exit(1);
    }
    // WHY: the command line is the person's, and `--flat` alone leaves no input once it is taken out. PROOF: `args[0]` below would panic in place of the message.
    if args.is_empty() {
        eprintln!("Error: missing input file");
        process::exit(1);
    }
    let input = &args[0];
    let output = find_arg(args, "-o", "-o").unwrap_or(if flat_out { "seed.bin" } else { "seed.img" });
    let key_path = find_arg(args, "--key", "-k");

    let elf_data = fs::read(input).unwrap_or_else(|e| {
        eprintln!("Error reading {}: {}", input, e);
        process::exit(1);
    });

    eprintln!("Building signed seed: {}", input);

    // Find PUBKEY, SEED_SIG, and __bss_start in the ELF symbol table. Rust mangles statics, so search by suffix.
    let pubkey_addr = elf_find_symbol_suffix(&elf_data, "PUBKEY").unwrap_or_else(|| {
        eprintln!("Error: PUBKEY symbol not found in ELF");
        process::exit(1);
    });
    let sig_addr = elf_find_symbol_suffix(&elf_data, "SEED_SIG").unwrap_or_else(|| {
        eprintln!("Error: SEED_SIG symbol not found in ELF");
        process::exit(1);
    });
    let bss_start_addr = elf_find_symbol(&elf_data, "__bss_start").unwrap_or_else(|| {
        eprintln!("Error: __bss_start symbol not found in ELF");
        process::exit(1);
    });

    let mut flat = elf_to_flat(&elf_data);

    // Pad BEFORE hashing/signing: the image_size patch at G#10 is inside the signed _start..__bss_start range, so it must be in place when the hash is computed (and the loaded in-memory copy carries the same bytes, keeping self_verify consistent).
    if let Some(mib) = pad_mib {
        flat = pad_kernel(flat, mib);
    }

    // Convert symbol addresses to flat binary offsets
    let segments = parse_elf_segments(&elf_data);
    let base_addr = segments[0].vaddr;
    let pubkey_off = (pubkey_addr - base_addr) as usize;
    let sig_off = (sig_addr - base_addr) as usize;
    let bss_off = (bss_start_addr - base_addr) as usize;

    eprintln!("  PUBKEY offset: G#{:X} (vaddr G#{:X})", pubkey_off, pubkey_addr);
    eprintln!("  SEED_SIG offset: G#{:X} (vaddr G#{:X})", sig_off, sig_addr);
    eprintln!("  __bss_start offset: G#{:X} (vaddr G#{:X})", bss_off, bss_start_addr);

    // Bounds check
    if pubkey_off + 32 > flat.len() || sig_off + 64 > flat.len() {
        eprintln!("Error: symbol offsets exceed binary size");
        process::exit(1);
    }
    if bss_off > flat.len() || sig_off + 64 > bss_off {
        eprintln!("Error: __bss_start must be after SEED_SIG");
        process::exit(1);
    }

    // A production seed (built with FERROS_PRODUCTION: it carries this symbol) never leaves here unkeyed.
    let production = elf_find_symbol(&elf_data, PRODUCTION_SYMBOL).is_some();
    if production {
        eprintln!("  Production seed ({} in the ELF)", PRODUCTION_SYMBOL);
    }
    if let Some(why) = production_refusal(production, key_path.map(|kp| *load_secret_key(kp).public_key()).as_ref()) {
        eprintln!("Error: {}", why);
        process::exit(1);
    }

    if let Some(kp) = key_path {
        let sk = load_secret_key(kp);
        // Hash only _start..__bss_start (file-backed data, excludes BSS/stack). Matches seed's self_verify() which hashes the same range. Signature region is still zero (matches self_verify's zeroing logic).
        let hash = sign_seed(&mut flat, pubkey_off, sig_off, bss_off, &sk);
        eprintln!("  Patched pubkey at G#{:X}", pubkey_off);
        eprintln!("  BLAKE3 (..bss): {}", &hash.to_hex()[..16]);
        eprintln!("  Patched signature at G#{:X}", sig_off);
        // The image held to the seed's own self-check before it goes anywhere: one that fails it would halt on the device at G#5EED_00F1.
        if !seed_self_check(&flat[..bss_off], pubkey_off, sig_off) {
            eprintln!("Error: the signed seed does not pass its own self-check; nothing written");
            process::exit(1);
        }
    } else {
        eprintln!("  Unsigned dev build (pubkey and sig zeroed)");
    }

    if flat_out {
        write_output(output, &flat[..bss_off]);
        eprintln!("Wrote the seed's flat image -> {} ({} bytes: _start to __bss_start, the self-check's range)", output, bss_off);
        return;
    }

    // Wrap as boot.img
    let boot_img = make_boot_img(&flat);
    write_output(output, &boot_img);
    eprintln!("Wrote seed.img -> {} ({} bytes)", output, boot_img.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A production seed is refused without a key and with a key of all zeros; a development seed is made either way.
    #[test]
    fn a_production_seed_is_not_made_with_a_zero_key() {
        let key = [7u8; 32];
        assert!(production_refusal(true, None).is_some());
        assert!(production_refusal(true, Some(&[0u8; 32])).is_some());
        assert!(production_refusal(true, Some(&key)).is_none());
        assert!(production_refusal(false, None).is_none());
        assert!(production_refusal(false, Some(&[0u8; 32])).is_none());
        assert!(production_refusal(false, Some(&key)).is_none());
    }

    /// What `seed` and `sign-kernel` sign is what the seed verifies, each under its own label, and neither is a signature over the bare hash.
    #[test]
    fn the_signatures_are_over_labelled_hashes() {
        use ferros_seedcore::{signed, KERNEL_LABEL, SEED_LABEL};
        let pair = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([7; 32]));
        let hash = *blake3::hash(b"an image").as_bytes();
        let kernel = sign_labelled(&pair.sk, KERNEL_LABEL, &hash);
        let seed = sign_labelled(&pair.sk, SEED_LABEL, &hash);
        assert!(signed(KERNEL_LABEL, &pair.pk, &hash, &kernel));
        assert!(signed(SEED_LABEL, &pair.pk, &hash, &seed));
        assert!(!signed(KERNEL_LABEL, &pair.pk, &hash, &seed));
        assert!(!signed(SEED_LABEL, &pair.pk, &hash, &kernel));
        let signature = ed25519_compact::Signature::from_slice(&kernel).unwrap();
        assert!(pair.pk.verify(hash, &signature).is_err());
    }

    /// The seed as the gate packs it: a flat image signed by `sign_seed`, cut at `__bss_start` as `seed --flat` writes it, packed by `gate_blob`, found again the way hv/src/gate.rs `ferros_image` finds it, and held to the seed's own self-check under a key made here.
    /// Then the same with one byte changed in the packed range, with the key of another pair, and with the signature of a kernel: none passes.
    #[test]
    fn the_packed_seed_passes_its_own_self_check() {
        let pair = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([0x5E; 32]));
        // A stand-in for the seed's flat image: G#2_0000 bytes to `__bss_start` and .bss after it, the key and the signature where a linker might put them (the key on a 32-byte boundary, the signature on a 64-byte one, both inside the range).
        let (bss_off, pubkey_off, sig_off) = (0x2_0000usize, 0x1_F000usize, 0x1_F040usize);
        let mut flat = vec![0u8; bss_off + 0x4_4000];
        for (i, b) in flat[..bss_off].iter_mut().enumerate() {
            *b = (i * 7 + (i >> 9)) as u8;
        }
        flat[pubkey_off..pubkey_off + 32].fill(0);
        flat[sig_off..sig_off + 64].fill(0);
        sign_seed(&mut flat, pubkey_off, sig_off, bss_off, &pair.sk);
        assert_eq!(&flat[pubkey_off..pubkey_off + 32], pair.pk.as_ref());
        let seed = &flat[..bss_off];
        assert!(seed_self_check(seed, pubkey_off, sig_off));

        // A stand-in hv and Linux Image with the header words `gate_blob` and the gate read: the Image's image_size G#20_0000 at offset 16, the hv's declared size the pad and that, rounded up to 2 MiB.
        let image_size = 0x20_0000usize;
        let mut img = vec![0u8; 0x1000];
        img[16..24].copy_from_slice(&(image_size as u64).to_le_bytes());
        let mut hv = vec![0u8; 64];
        hv[16..24].copy_from_slice(&(((GATE_PAD + image_size + 0x1F_FFFF) & !0x1F_FFFF) as u64).to_le_bytes());
        let blob = gate_blob(&hv, &img, Some(seed)).unwrap();

        // hv/src/gate.rs `ferros_image`: the blob is loaded at G#8008_0000, so the Image is at G#8020_0000 (the blob's offset `GATE_PAD`), and the header is at the Image's place plus its image_size rounded up to 2 MiB.
        let packed = |blob: &[u8]| -> Vec<u8> {
            let size = u64::from_le_bytes(blob[GATE_PAD + 16..GATE_PAD + 24].try_into().unwrap()) as usize;
            let chunk = GATE_PAD + ((size + 0x1F_FFFF) & !0x1F_FFFF);
            assert_eq!(&blob[chunk..chunk + 8], b"FERROSGT");
            let len = u64::from_le_bytes(blob[chunk + 8..chunk + 16].try_into().unwrap()) as usize;
            blob[chunk + 0x1000..chunk + 0x1000 + len].to_vec()
        };
        let got = packed(&blob);
        assert_eq!(got.len(), bss_off);
        assert_eq!(got, seed);
        assert!(seed_self_check(&got, pubkey_off, sig_off));

        // One byte of the packed range changed: the self-check fails.
        let mut spoiled = got.clone();
        spoiled[0x1234] ^= 1;
        assert!(!seed_self_check(&spoiled, pubkey_off, sig_off));
        // Another pair's key in the image, the signature left: fails.
        let other = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([0x5F; 32]));
        let mut rekeyed = got.clone();
        rekeyed[pubkey_off..pubkey_off + 32].copy_from_slice(other.pk.as_ref());
        assert!(!seed_self_check(&rekeyed, pubkey_off, sig_off));
        // The same key's signature over the same hash under the kernel's label: not a seed's signature.
        let mut zeroed = got.clone();
        zeroed[sig_off..sig_off + 64].fill(0);
        let hash = *blake3::hash(&zeroed).as_bytes();
        let mut relabelled = got.clone();
        relabelled[sig_off..sig_off + 64].copy_from_slice(&sign_labelled(&pair.sk, ferros_seedcore::KERNEL_LABEL, &hash));
        assert!(!seed_self_check(&relabelled, pubkey_off, sig_off));
        // An image too long for the room below ABL's ramdisks is refused, and an hv built for another Image is refused.
        assert!(gate_blob(&hv, &img, Some(&vec![0u8; GATE_RAMDISKS - GATE_LOAD])).is_err());
        hv[16..24].copy_from_slice(&0u64.to_le_bytes());
        assert!(gate_blob(&hv, &img, Some(seed)).is_err());
    }

    /// Round-trip the LZ4 legacy frame: compress >8 MiB (forces multiple blocks), re-parse the frame, decompress each block, compare byte-exact.
    #[test]
    fn lz4_legacy_roundtrip() {
        const BLOCK: usize = 8 * 1024 * 1024;
        let mut data = vec![0u8; BLOCK + BLOCK / 2];
        for (i, b) in data.iter_mut().enumerate() {
            *b = ((i * 31) ^ (i >> 8)) as u8;
        }

        let frame = lz4_legacy_compress(&data);
        assert_eq!(&frame[0..4], &0x184C2102u32.to_le_bytes());

        let mut out = Vec::new();
        let mut pos = 4;
        while pos + 4 <= frame.len() {
            let csize = u32::from_le_bytes(frame[pos..pos + 4].try_into().unwrap()) as usize;
            pos += 4;
            let block = lz4_flex::block::decompress(&frame[pos..pos + csize], BLOCK).unwrap();
            out.extend_from_slice(&block);
            pos += csize;
        }
        assert_eq!(out, data);
    }
}

fn arg(args: &[String], name: &str) -> String {
    match args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)) {
        Some(v) => v.clone(),
        None => {
            eprintln!("missing {name}");
            process::exit(1)
        }
    }
}

fn die(what: &str, e: impl std::fmt::Display) -> ! {
    eprintln!("{what}: {e}");
    process::exit(1)
}

fn sha(b: &[u8]) -> String {
    avb::hex(&<sha2::Sha256 as sha2::Digest>::digest(b))
}

/// The owner's AVB key (BOOT.md, "Locked-bootloader endgame"): RSA-4096 because ABL's avb_custom_key takes only RSA, as one VSF document. Refuses to overwrite a key already there.
fn cmd_avb_keygen(args: &[String]) {
    let path = format!("{}/avb.vsf", arg(args, "-o"));
    if fs::metadata(&path).is_ok() {
        die(&path, "exists: not overwriting a signing key");
    }
    let (key, doc) = avb::generate().unwrap_or_else(|e| die("keygen", e));
    fs::write(&path, &doc).unwrap_or_else(|e| die(&path, e));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).ok();
    }
    // Read back: the document on disk must make the same key.
    let again = avb::load(&fs::read(&path).unwrap()).unwrap_or_else(|e| die("the key read back", e));
    if avb::public_key_blob(&again) != avb::public_key_blob(&key) {
        die(&path, "the key read back is not the one generated: unusable");
    }
    eprintln!("Generated RSA-4096 AVB key: {path} ({} bytes, VSF)", doc.len());
    eprintln!("  public-key blob sha256: {}", sha(&avb::public_key_blob(&key)));
}

/// The public-key blob for `fastboot flash avb_custom_key`.
fn cmd_avb_pubkey(args: &[String]) {
    let key = avb::load(&fs::read(arg(args, "--key")).unwrap_or_else(|e| die("key", e))).unwrap_or_else(|e| die("key", e));
    let out = arg(args, "-o");
    let blob = avb::public_key_blob(&key);
    fs::write(&out, &blob).unwrap_or_else(|e| die(&out, e));
    eprintln!("{out}: {} bytes, sha256 {}", blob.len(), sha(&blob));
}

fn cmd_vbmeta_info(args: &[String]) {
    let file = fs::read(args.first().map(String::as_str).unwrap_or("")).unwrap_or_else(|e| die("read", e));
    let (img, footer) = avb::find(&file).unwrap_or_else(|e| die("vbmeta", e));
    let v = avb::parse(img).unwrap_or_else(|e| die("vbmeta", e));
    if let Some(size) = footer {
        println!("footer: image {size} bytes, vbmeta {} bytes", img.len());
    }
    println!("algorithm {}  rollback index {} at location {}  flags {}  libavb {}.{}  release \"{}\"", v.algorithm, v.rollback_index, v.rollback_index_location, v.flags, u32::from_be_bytes(v.header[4..8].try_into().unwrap()), u32::from_be_bytes(v.header[8..12].try_into().unwrap()), v.release);
    println!("hash: {}   signature: {}", match avb::hash_ok(img) { Some(true) => "matches", Some(false) => "DOES NOT MATCH (patched after signing)", None => "none" }, match avb::signature_ok(img) { Ok(true) => "verifies".to_string(), Ok(false) => "DOES NOT VERIFY".to_string(), Err(e) => e });
    println!("public key: {} bytes, sha256 {}", v.public_key.len(), sha(&v.public_key));
    for d in &v.descriptors {
        println!("  {}", avb::describe(d));
    }
}

/// Both images a slot needs, made together so they cannot drift: the gate image as a whole boot partition with its own signed footer, and the top-level vbmeta whose boot chain names the same key. Each is checked as ABL will check it before anything is written.
/// Any boot image as a whole `boot` partition with its own footer and signed vbmeta (avb::boot_partition), the partition as large as Google's boot image, nothing else touched: no top-level vbmeta, no avb_custom_key. For an unlocked device whose `boot` partition still ends in Google's footer (akita, 2026-11-06): flashing a bare image over it leaves that footer pointing at Google's vbmeta offset (G#FD_C000 on akita's slot b), and an image reaching past it buries that vbmeta under its own bytes, so ABL reads "invalid vbmeta header" and refuses the slot (`boot failure`) for that image and every smaller one flashed after it, until Google's whole image goes back. With a footer of its own the image always verifies to a key the device does not chain to, which an unlocked ABL lets boot (orange state); and ABL loads exactly the image's length, which a stale descriptor's would not.
fn cmd_avb_footer(args: &[String]) {
    let key = avb::load(&fs::read(arg(args, "--key")).unwrap_or_else(|e| die("key", e))).unwrap_or_else(|e| die("key", e));
    let google_boot = fs::read(arg(args, "--google-boot")).unwrap_or_else(|e| die("google boot", e));
    let image = fs::read(arg(args, "--image")).unwrap_or_else(|e| die("image", e));
    let out = arg(args, "-o");
    let (gb, _) = avb::find(&google_boot).unwrap_or_else(|e| die("google boot", e));
    let gb = avb::parse(gb).unwrap_or_else(|e| die("google boot", e));
    let salt: [u8; 32] = rand::random();
    let part = avb::boot_partition(&image, google_boot.len(), &gb, &key, &salt).unwrap_or_else(|e| die("boot", e));
    // Read back as ABL will: the footer finds the vbmeta, its hash and signature hold, and its digest is the image's.
    let (bv, size) = avb::find(&part).unwrap_or_else(|e| die("boot (check)", e));
    let bp = avb::parse(bv).unwrap();
    let digest_ok = bp.descriptors.iter().filter_map(|d| avb::hash_of(d)).any(|(name, n, salt, digest)| {
        let mut h = <sha2::Sha256 as sha2::Digest>::new();
        sha2::Digest::update(&mut h, &salt);
        sha2::Digest::update(&mut h, &part[..n as usize]);
        name == "boot" && n as usize == image.len() && Some(n) == size && sha2::Digest::finalize(h).as_slice() == digest.as_slice()
    });
    if avb::hash_ok(bv) != Some(true) || !avb::signature_ok(bv).unwrap_or(false) || !digest_ok {
        die("boot (check)", "the footer's vbmeta does not verify");
    }
    fs::write(&out, &part).unwrap_or_else(|e| die("write", e));
    eprintln!("Wrote {out}: {} bytes of image in a {}-byte partition, footer and vbmeta checked", image.len(), part.len());
}

fn cmd_avb_sign(args: &[String]) {
    let key = avb::load(&fs::read(arg(args, "--key")).unwrap_or_else(|e| die("key", e))).unwrap_or_else(|e| die("key", e));
    let google_vbmeta = fs::read(arg(args, "--google-vbmeta")).unwrap_or_else(|e| die("google vbmeta", e));
    let google_boot = fs::read(arg(args, "--google-boot")).unwrap_or_else(|e| die("google boot", e));
    let gate = fs::read(arg(args, "--gate")).unwrap_or_else(|e| die("gate", e));
    let (out_vbmeta, out_boot) = (arg(args, "--out-vbmeta"), arg(args, "--out-boot"));
    let top = avb::parse(&google_vbmeta).unwrap_or_else(|e| die("google vbmeta", e));
    let (gb, _) = avb::find(&google_boot).unwrap_or_else(|e| die("google boot", e));
    let gb = avb::parse(gb).unwrap_or_else(|e| die("google boot", e));
    // The boot partition is as large as Google's whole-partition boot image.
    let salt: [u8; 32] = rand::random();
    let boot = avb::boot_partition(&gate, google_boot.len(), &gb, &key, &salt).unwrap_or_else(|e| die("boot", e));
    // With --installed <dir> (the slot's own dtbo/vendor_boot/vendor_kernel_boot/init_boot as `<name>_a.img`, e.g. the 2026-10-28 backup of slot a): the top level also hashes those three as installed, and init_boot is chained to the owner's key and re-signed (--google-init-boot gives its properties and rollback index, --out-init-boot receives it). Without it, Google's descriptors for them stay.
    let installed = args.iter().position(|a| a == "--installed").and_then(|i| args.get(i + 1)).cloned();
    let mut init_boot_out: Option<(String, Vec<u8>, usize)> = None;
    let mut hashed: Vec<(String, Vec<u8>)> = Vec::new();
    let vbmeta = if let Some(dir) = &installed {
        for name in ["dtbo", "vendor_boot", "vendor_kernel_boot"] {
            let data = fs::read(format!("{dir}/{name}_a.img")).unwrap_or_else(|e| die(name, e));
            let n = avb::image_len(&data).unwrap_or_else(|e| die(name, e));
            hashed.push((name.to_string(), data[..n].to_vec()));
        }
        let ib = fs::read(format!("{dir}/init_boot_a.img")).unwrap_or_else(|e| die("init_boot", e));
        let n = avb::image_len(&ib).unwrap_or_else(|e| die("init_boot", e));
        let gib = fs::read(arg(args, "--google-init-boot")).unwrap_or_else(|e| die("google init_boot", e));
        let (gv, _) = avb::find(&gib).unwrap_or_else(|e| die("google init_boot", e));
        let gv = avb::parse(gv).unwrap_or_else(|e| die("google init_boot", e));
        let s: [u8; 32] = rand::random();
        let part = avb::footer_partition("init_boot", &ib[..n], ib.len(), &gv, &key, &s).unwrap_or_else(|e| die("init_boot", e));
        init_boot_out = Some((arg(args, "--out-init-boot"), part, n));
        let refs: Vec<(&str, &[u8])> = hashed.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        let s: [u8; 32] = rand::random();
        avb::top_vbmeta_with(&top, &key, &["boot", "init_boot"], &refs, &s).unwrap_or_else(|e| die("vbmeta", e))
    } else {
        avb::top_vbmeta(&top, &key).unwrap_or_else(|e| die("vbmeta", e))
    };
    // Check both as ABL will: hashes, signatures, the gate's digest, and the boot chain naming the key that signed the footer.
    let blob = avb::public_key_blob(&key);
    let (bv, size) = avb::find(&boot).unwrap_or_else(|e| die("boot (check)", e));
    let bp = avb::parse(bv).unwrap();
    let gate_ok = bp.descriptors.iter().filter_map(|d| avb::hash_of(d)).any(|(name, n, salt, digest)| {
        let mut h = <sha2::Sha256 as sha2::Digest>::new();
        sha2::Digest::update(&mut h, &salt);
        sha2::Digest::update(&mut h, &boot[..n as usize]);
        name == "boot" && Some(n) == size && sha2::Digest::finalize(h).as_slice() == digest.as_slice()
    });
    let tp = avb::parse(&vbmeta).unwrap();
    let chain_ok = tp.descriptors.iter().filter_map(|d| avb::chain_of(d)).any(|(name, k)| name == "boot" && k == blob);
    let checks = [
        ("boot footer hash", avb::hash_ok(bv) == Some(true)),
        ("boot footer signature", avb::signature_ok(bv).unwrap_or(false)),
        ("boot footer key is ours", bp.public_key == blob),
        ("gate digest", gate_ok),
        ("vbmeta hash", avb::hash_ok(&vbmeta) == Some(true)),
        ("vbmeta signature", avb::signature_ok(&vbmeta).unwrap_or(false)),
        ("vbmeta key is ours", tp.public_key == blob),
        ("boot chain names our key", chain_ok),
        ("other descriptors Google's", tp.descriptors.len() == top.descriptors.len()),
    ];
    for (what, ok) in checks {
        if !ok {
            die("check failed, nothing written", what);
        }
    }
    // The installed partitions, checked the same way: each top-level hash against its image, the init_boot chain naming our key, and the re-signed init_boot's own footer.
    let digest_of = |salt: &[u8], data: &[u8]| {
        let mut h = <sha2::Sha256 as sha2::Digest>::new();
        sha2::Digest::update(&mut h, salt);
        sha2::Digest::update(&mut h, data);
        sha2::Digest::finalize(h).to_vec()
    };
    for (name, data) in &hashed {
        let ok = tp.descriptors.iter().filter_map(|d| avb::hash_of(d)).any(|(n, size, salt, digest)| &n == name && size as usize == data.len() && digest_of(&salt, data) == digest);
        if !ok {
            die("check failed, nothing written", format!("{name} hash"));
        }
    }
    if let Some((_, part, n)) = &init_boot_out {
        let (iv, size) = avb::find(part).unwrap_or_else(|e| die("init_boot (check)", e));
        let ip = avb::parse(iv).unwrap();
        let digest_ok = ip.descriptors.iter().filter_map(|d| avb::hash_of(d)).any(|(name, s, salt, digest)| name == "init_boot" && s as usize == *n && Some(s) == size && digest_of(&salt, &part[..*n]) == digest);
        let chain = tp.descriptors.iter().filter_map(|d| avb::chain_of(d)).any(|(name, k)| name == "init_boot" && k == blob);
        for (what, ok) in [("init_boot footer hash", avb::hash_ok(iv) == Some(true)), ("init_boot footer signature", avb::signature_ok(iv).unwrap_or(false)), ("init_boot footer key is ours", ip.public_key == blob), ("init_boot digest", digest_ok), ("init_boot chain names our key", chain)] {
            if !ok {
                die("check failed, nothing written", what);
            }
        }
    }
    if let Some((path, part, n)) = &init_boot_out {
        fs::write(path, part).unwrap_or_else(|e| die(path, e));
        eprintln!("init_boot: {path} ({} bytes: image {n} bytes, re-signed)", part.len());
    }
    for (name, data) in &hashed {
        eprintln!("hashed: {name} as installed ({} bytes)", data.len());
    }
    fs::write(&out_boot, &boot).unwrap_or_else(|e| die(&out_boot, e));
    fs::write(&out_vbmeta, &vbmeta).unwrap_or_else(|e| die(&out_vbmeta, e));
    eprintln!("boot:   {out_boot} ({} bytes: gate {} bytes + footer vbmeta {} bytes, rollback {} at location {})", boot.len(), gate.len(), bv.len(), bp.rollback_index, bp.rollback_index_location);
    eprintln!("vbmeta: {out_vbmeta} ({} bytes, {} descriptors, rollback {} at location {})", vbmeta.len(), tp.descriptors.len(), tp.rollback_index, tp.rollback_index_location);
    eprintln!("key:    sha256 {}", sha(&blob));
    eprintln!("checked: {}", checks.iter().map(|(w, _)| *w).collect::<Vec<_>>().join(", "));
}

/// LZ4 legacy frame to its bytes: magic, then per block a u32 LE compressed size and a raw LZ4 block of at most 8 MiB out (a repeated magic between blocks is skipped, as concatenated frames carry one).
fn lz4_legacy_decompress(d: &[u8]) -> Result<Vec<u8>, String> {
    const MAGIC: u32 = 0x184C2102;
    if d.len() < 4 || u32::from_le_bytes(d[0..4].try_into().unwrap()) != MAGIC {
        return Err("not an LZ4 legacy frame".into());
    }
    let mut out = Vec::new();
    let mut p = 4;
    while p + 4 <= d.len() {
        let n = u32::from_le_bytes(d[p..p + 4].try_into().unwrap()) as usize;
        p += 4;
        if n as u32 == MAGIC {
            continue;
        }
        if n == 0 || p + n > d.len() {
            break;
        }
        out.extend_from_slice(&lz4_flex::block::decompress(&d[p..p + n], 8 << 20).map_err(|e| e.to_string())?);
        p += n;
    }
    Ok(out)
}

/// `unpack-kernel --boot <boot.img> -o <Image>`: the kernel of a boot image v4, out of its LZ4 legacy frame (what husky-hv.sh used Google's unpack_bootimg.py and Python's lz4 for).
/// `vendor-ramdisk <vendor_boot.img> [--index N] --extract <ramdisk>` or `... --replace <ramdisk> -o <out.img>`: one ramdisk of a vendor boot image v4 (`vendor_boot`, `vendor_kernel_boot`) taken out, or put back in its place, everything else kept byte for byte: what tools/husky-probe-boot.sh needed of AOSP's unpack_bootimg.py and mkbootimg.py (Python, which ferros does not run).
/// The layout (the header's fields at the offsets `avb::image_len` reads, each section padded to page_size): the header; the vendor ramdisks back to back (vendor_ramdisk_size bytes); the DTB; the ramdisk table (entry_num entries of entry_size bytes: size at 0, offset into the ramdisk section at 4, then type, name and board id, kept); the bootconfig.
/// A replaced ramdisk moves the ones after it: the table's offsets and vendor_ramdisk_size are rewritten to match, as mkbootimg lays them.
fn cmd_vendor_ramdisk(args: &[String]) {
    let path = args.first().filter(|a| !a.starts_with('-')).unwrap_or_else(|| die("vendor-ramdisk", "<vendor_boot.img> [--index N] --extract <ramdisk> | --replace <ramdisk> -o <out.img>"));
    let img = fs::read(path).unwrap_or_else(|e| die(path, e));
    let len = avb::image_len(&img).unwrap_or_else(|e| die(path, e));
    if &img[0..8] != b"VNDRBOOT" {
        die(path, "not a vendor boot image");
    }
    let le = |at: usize| u32::from_le_bytes(img[at..at + 4].try_into().unwrap()) as usize;
    let page = le(12);
    let up = |n: usize| n.div_ceil(page) * page;
    let (rd_size, header, dtb, table, entries, entry_size) = (le(24), le(2096), le(2100), le(2112), le(2116), le(2120));
    let rd_at = up(header);
    let dtb_at = rd_at + up(rd_size);
    let table_at = dtb_at + up(dtb);
    // The bootconfig runs from here to `len`; `image_len` has checked every section lies inside the file.
    let bc_at = table_at + up(table);
    if entries * entry_size > table || entry_size < 8 {
        die(path, format!("a ramdisk table of {entries} entries of {entry_size} bytes in {table} bytes"));
    }
    // Each entry's (size, offset into the ramdisk section), checked against the section: the image is external input.
    let ent: Vec<(usize, usize)> = (0..entries).map(|i| (le(table_at + i * entry_size), le(table_at + i * entry_size + 4))).collect();
    if let Some((s, o)) = ent.iter().find(|(s, o)| o + s > rd_size) {
        die(path, format!("a ramdisk of {s} bytes at {o} runs past the {rd_size}-byte section"));
    }
    let index = if args.iter().any(|a| a == "--index") { arg(args, "--index").parse::<usize>().unwrap_or_else(|e| die("--index", e)) } else { 0 };
    if index >= entries {
        die("--index", format!("{index}, but the image holds {entries} ramdisks"));
    }
    let piece = |i: usize| &img[rd_at + ent[i].1..rd_at + ent[i].1 + ent[i].0];
    if args.iter().any(|a| a == "--extract") {
        let out = arg(args, "--extract");
        fs::write(&out, piece(index)).unwrap_or_else(|e| die(&out, e));
        eprintln!("{out}: ramdisk {index} of {entries}, {} bytes", ent[index].0);
        return;
    }
    let new = fs::read(arg(args, "--replace")).unwrap_or_else(|e| die("--replace", e));
    let out = arg(args, "-o");
    let mut rd = Vec::new();
    let mut tab = img[table_at..table_at + up(table)].to_vec();
    for i in 0..entries {
        let data = if i == index { &new[..] } else { piece(i) };
        tab[i * entry_size..i * entry_size + 4].copy_from_slice(&(data.len() as u32).to_le_bytes());
        tab[i * entry_size + 4..i * entry_size + 8].copy_from_slice(&(rd.len() as u32).to_le_bytes());
        rd.extend_from_slice(data);
    }
    let mut o = img[..rd_at].to_vec();
    o[24..28].copy_from_slice(&(rd.len() as u32).to_le_bytes());
    let rd_len = rd.len();
    o.extend_from_slice(&rd);
    o.resize(rd_at + up(rd_len), 0);
    o.extend_from_slice(&img[dtb_at..table_at]);
    o.extend_from_slice(&tab);
    o.extend_from_slice(&img[bc_at..len]);
    fs::write(&out, &o).unwrap_or_else(|e| die(&out, e));
    eprintln!("{out}: ramdisk {index} of {entries} now {} bytes (was {}), the image {} bytes (was {len})", new.len(), ent[index].0, o.len());
}

fn cmd_unpack_kernel(args: &[String]) {
    let boot = fs::read(arg(args, "--boot")).unwrap_or_else(|e| die("boot", e));
    let out = arg(args, "-o");
    if boot.len() < 4096 || &boot[0..8] != b"ANDROID!" || u32::from_le_bytes(boot[0x28..0x2C].try_into().unwrap()) != 4 {
        die("boot", "not a boot image v4");
    }
    let ks = u32::from_le_bytes(boot[8..12].try_into().unwrap()) as usize;
    if 4096 + ks > boot.len() {
        die("boot", "kernel_size runs past the image");
    }
    let img = lz4_legacy_decompress(&boot[4096..4096 + ks]).unwrap_or_else(|e| die("kernel", e));
    fs::write(&out, &img).unwrap_or_else(|e| die(&out, e));
    eprintln!("{out}: {} bytes (kernel {} bytes LZ4 legacy)", img.len(), ks);
}

/// The hv's room at the front of the gate's blob, where the bootloader loads the blob, and where its ramdisks begin.
const GATE_PAD: usize = 0x18_0000;
const GATE_LOAD: usize = 0x8008_0000;
const GATE_RAMDISKS: usize = 0x8600_0000;

/// The gate's blob before compression: the hv padded to G#18_0000, the Linux Image, and the packed ferros image (the seed's flat image, or a rescue kernel's) behind its 4 KiB header {"FERROSGT", u64 length}, where hv/src/gate.rs `ferros_image` finds it.
/// The hv is at most `GATE_PAD` bytes and the Image is an ARM64 Image (`cmd_gate` checks both first). An error names the input at fault and why.
fn gate_blob(hv: &[u8], img: &[u8], ferros: Option<&[u8]>) -> Result<Vec<u8>, (&'static str, String)> {
    let image_size = u64::from_le_bytes(img[16..24].try_into().unwrap()) as usize;
    let mut blob = hv.to_vec();
    // The hv's own ARM64 header (offset G#10) says how much ABL must keep clear: the pad and this Linux Image's image_size, rounded up to 2 MiB. The hv's build sets it per board (ferros_hv build.rs), in all four header fields at once; here it is only checked against the Image packed. Patching this one field once left the PE stub's three disagreeing, and akita's bootloader hung before the hv's first instruction (2026-11-06).
    let want = ((GATE_PAD + image_size + 0x1F_FFFF) & !0x1F_FFFF) as u64;
    let have = u64::from_le_bytes(blob[16..24].try_into().unwrap());
    if have != want {
        return Err(("hv", format!("its header declares image_size G#{have:X}, this Image needs G#{want:X} (build the hv for this board: FERROS_HV_BOARD)")));
    }
    blob.resize(GATE_PAD, 0);
    blob.extend_from_slice(img);
    if let Some(fer) = ferros {
        let at = GATE_PAD + ((image_size + 0x1F_FFFF) & !0x1F_FFFF);
        if GATE_LOAD + at + 0x1000 + fer.len() >= GATE_RAMDISKS {
            return Err(("ferros", "the image would reach ABL's ramdisks at G#8600_0000".to_string()));
        }
        blob.resize(at, 0);
        let mut hdr = vec![0u8; 0x1000];
        hdr[0..8].copy_from_slice(b"FERROSGT");
        hdr[8..16].copy_from_slice(&(fer.len() as u64).to_le_bytes());
        blob.extend_from_slice(&hdr);
        blob.extend_from_slice(fer);
    }
    Ok(blob)
}

/// `gate --hv <hv.bin> --image <Linux Image> [--ferros <ferros.bin>] [--cmdline <s>] -o <boot.img>`: the boot gate's image (tools/husky-hv.sh, HV.md), in Rust. The blob is the hv padded to G#18_0000, then the Linux Image (2 MiB aligned at G#8020_0000 once ABL loads the blob at G#8008_0000), then optionally the cold ferros image past Linux's image_size rounded up to 2 MiB, behind a 4 KiB header {"FERROSGT", u64 length} that gate.rs finds. LZ4 legacy, in a boot image v4 with no ramdisk, os_version 0 and the command line given (what mkbootimg.py wrote).
fn cmd_gate(args: &[String]) {
    let hv = fs::read(arg(args, "--hv")).unwrap_or_else(|e| die("hv", e));
    let img = fs::read(arg(args, "--image")).unwrap_or_else(|e| die("image", e));
    let out = arg(args, "-o");
    let cmdline = args.iter().position(|a| a == "--cmdline").and_then(|i| args.get(i + 1)).cloned().unwrap_or_default();
    let ferros = args.iter().position(|a| a == "--ferros").and_then(|i| args.get(i + 1)).map(|p| fs::read(p).unwrap_or_else(|e| die("ferros", e)));
    if hv.len() > GATE_PAD {
        die("hv", format!("{} bytes, over the G#18_0000 pad", hv.len()));
    }
    // The ARM64 Image header: text_offset 0, image_size, flags with bit 3 (4 KiB pages anywhere), magic "ARM\x64".
    let le64 = |at: usize| u64::from_le_bytes(img[at..at + 8].try_into().unwrap()) as usize;
    if img.len() < 64 || &img[56..60] != b"ARM\x64" || le64(8) != 0 || le64(24) & 8 == 0 {
        die("image", "not an ARM64 Image with text_offset 0 and flags bit 3");
    }
    let image_size = le64(16);
    let blob = gate_blob(&hv, &img, ferros.as_deref()).unwrap_or_else(|(what, why)| die(what, why));
    if let Some(fer) = &ferros {
        eprintln!("ferros {} B packed at G#{:X}", fer.len(), GATE_LOAD + GATE_PAD + ((image_size + 0x1F_FFFF) & !0x1F_FFFF));
    }
    let kernel = lz4_legacy_compress(&blob);
    // The frame checked by decompressing it before it goes anywhere (2026-11-19: a gate cut short after it was made, its last LZ4 block truncated, and ABL said "failed to uncompress lz4 kernel": the Pro sat in fastboot).
    match lz4_legacy_decompress(&kernel) {
        Ok(back) if back == blob => {}
        Ok(back) => die("lz4", format!("the frame decompresses to {} bytes, not the blob's {}", back.len(), blob.len())),
        Err(e) => die("lz4", format!("the frame does not decompress: {e}")),
    }
    // --os-version <hex>: the header's os_version (0 unless given, as mkbootimg.py wrote; the cold image carries G#2000_01A3).
    let os_version = args.iter().position(|a| a == "--os-version").and_then(|i| args.get(i + 1)).map(|v| u32::from_str_radix(v.trim_start_matches("G#").trim_start_matches("0x").replace('_', "").as_str(), 16).unwrap_or_else(|e| die("--os-version", e))).unwrap_or(0);
    let boot = boot_img_v4(&kernel, os_version, &cmdline);
    fs::write(&out, &boot).unwrap_or_else(|e| die(&out, e));
    eprintln!("hv {} B, Image {} B (image_size G#{:X}), blob {} B, lz4 {} B, boot {} B", hv.len(), img.len(), image_size, blob.len(), kernel.len(), boot.len());
}
