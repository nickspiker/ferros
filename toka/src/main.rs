//! toka: compile a WebAssembly module (.wasm, or .wat text), or with `--dex` an app's classes.dex or APK (docs/APK.md), into a masked ferros image the sandbox checker has passed (docs/TOKA.md).
//!
//! Usage: toka <in.wasm|in.wat> [-o <out.bin>] [--fixed K] [--bti] [--reserve LOG2] [--lib]
//!        toka --dex <classes.dex|app.apk> [-o <out.bin>] [--entry 'Lpkg/Class;.method'] [--fixed K] [--bti] [--reserve LOG2]
//!        toka --dex <classes.dex|app.apk> --with <library.elf> [--activity 'Lpkg/Class;'] [-o <out.bin>] [--text-len-out <file>] [--reserve LOG2]
//! `--with` links the app against a masked library (crates/android's ELF, docs/APK.md "The library"): its members bound by symbol, its host loop the entry. `--text-len-out` writes the image's instruction bytes as decimal digits, for `ferros-bridge capsule --text-len`.

use std::process::exit;
use toka::{Mask, Options};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = Options::default();
    let mut input = None;
    let mut out = None;
    let mut dex = false;
    let mut entry: Option<String> = None;
    let mut with: Option<String> = None;
    let mut activity: Option<String> = None;
    let mut text_len_out: Option<String> = None;
    let mut k = 0;
    while k < args.len() {
        match args[k].as_str() {
            "-o" => {
                k += 1;
                out = args.get(k).cloned();
            }
            "--fixed" => {
                k += 1;
                let v: u32 = args.get(k).and_then(|v| v.parse().ok()).filter(|v| (16..=40).contains(v)).unwrap_or_else(|| usage("--fixed needs K, 16 to 40"));
                opts.mask = Mask::Fixed(v);
            }
            "--bti" => opts.bti = true,
            "--dex" => dex = true,
            "--entry" => {
                k += 1;
                entry = Some(args.get(k).cloned().unwrap_or_else(|| usage("--entry needs a static method, Lpkg/Class;.method")));
            }
            "--lib" => opts.library = true,
            "--with" => {
                k += 1;
                with = Some(args.get(k).cloned().unwrap_or_else(|| usage("--with needs the library's ELF")));
            }
            "--activity" => {
                k += 1;
                activity = Some(args.get(k).cloned().unwrap_or_else(|| usage("--activity needs a class, Lpkg/Class;")));
            }
            "--text-len-out" => {
                k += 1;
                text_len_out = Some(args.get(k).cloned().unwrap_or_else(|| usage("--text-len-out needs a file")));
            }
            "--reserve" => {
                k += 1;
                opts.memory_reserve_log2 = args.get(k).and_then(|v| v.parse().ok()).unwrap_or_else(|| usage("--reserve needs a power of two"));
            }
            a if input.is_none() => input = Some(a.to_string()),
            a => usage(&format!("unexpected argument {a}")),
        }
        k += 1;
    }
    let input = input.unwrap_or_else(|| usage("no input"));
    let raw = std::fs::read(&input).unwrap_or_else(|e| {
        eprintln!("toka: {input}: {e}");
        exit(2)
    });
    if entry.is_some() && !dex {
        usage("--entry names a DEX's static method: give --dex");
    }
    if with.is_some() && (!dex || entry.is_some()) {
        usage("--with links a DEX's app against its library, whose host loop is the entry: give --dex, and no --entry");
    }
    let library = with.as_ref().map(|path| {
        let elf = std::fs::read(path).unwrap_or_else(|e| {
            eprintln!("toka: {path}: {e}");
            exit(2)
        });
        toka::elf::read(&elf).unwrap_or_else(|e| {
            eprintln!("toka: {path}: {e}");
            exit(1)
        })
    });
    let result = if let Some(lib) = &library {
        toka::dex::compile::compile_app(&raw, &opts, lib, activity.as_deref())
    } else if dex {
        toka::dex::compile::compile(&raw, &opts, entry.as_deref())
    } else {
        let bytes = if input.ends_with(".wat") { wat_to_wasm(&input) } else { raw };
        toka::compile(&bytes, &opts)
    };
    match result {
        Ok(image) => {
            if let Some(out) = out {
                std::fs::write(&out, &image.bytes).unwrap_or_else(|e| {
                    eprintln!("toka: {out}: {e}");
                    exit(2)
                });
            }
            if let Some(path) = &text_len_out {
                std::fs::write(path, image.text_len.to_string()).unwrap_or_else(|e| {
                    eprintln!("toka: {path}: {e}");
                    exit(2)
                });
            }
            if image.library.1 != 0 {
                eprintln!("the library: {} bytes of text at +G#{:X}, its host loop the entry", image.library.1, image.library.0);
            }
            eprintln!(
                "{input}: {} functions, {} bytes of code, {} instructions, 0 refused; image {} bytes, tail {} bytes; capsule with --masked --text-len {}{}",
                image.functions.len(),
                image.text_len,
                image.checked,
                image.bytes.len(),
                image.tail,
                image.text_len,
                if opts.bti { " --bti" } else { "" }
            );
            if !image.unresolved.is_empty() {
                if image.library.1 != 0 {
                    eprintln!("{} unresolved, each a stub that names it on the console (the library lacks it):", image.unresolved.len());
                } else {
                    eprintln!("{} unresolved, each bound to the brk #1 stub until a library defines it:", image.unresolved.len());
                }
                for name in &image.unresolved {
                    eprintln!("  {name}");
                }
            }
        }
        Err(e) => {
            eprintln!("toka: {input}: {e}");
            exit(1)
        }
    }
}

/// .wat through wasm-tools (a developer's tool; the device takes binary modules only).
fn wat_to_wasm(path: &str) -> Vec<u8> {
    let out = std::process::Command::new("wasm-tools").args(["parse", path]).output().unwrap_or_else(|e| {
        eprintln!("toka: wasm-tools: {e}");
        exit(2)
    });
    if !out.status.success() {
        eprintln!("toka: {}", String::from_utf8_lossy(&out.stderr));
        exit(1)
    }
    out.stdout
}

fn usage(why: &str) -> ! {
    eprintln!("toka: {why}\nusage: toka <in.wasm|in.wat> [-o <out.bin>] [--fixed K] [--bti] [--reserve LOG2] [--lib]\n       toka --dex <classes.dex|app.apk> [-o <out.bin>] [--entry 'Lpkg/Class;.method'] [--fixed K] [--bti] [--reserve LOG2]\n       toka --dex <classes.dex|app.apk> --with <library.elf> [--activity 'Lpkg/Class;'] [-o <out.bin>] [--text-len-out <file>] [--reserve LOG2]");
    exit(2)
}
