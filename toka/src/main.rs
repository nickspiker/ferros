//! toka: compile a WebAssembly module (.wasm, or .wat text), or with `--dex` an app's classes.dex or APK (docs/APK.md), into a masked ferros image the sandbox checker has passed (docs/TOKA.md).
//!
//! Usage: toka <in.wasm|in.wat> [-o <out.bin>] [--fixed K] [--bti] [--reserve LOG2] [--lib]
//!        toka --dex <classes.dex|app.apk> [-o <out.bin>] [--entry 'Lpkg/Class;.method'] [--fixed K] [--bti] [--reserve LOG2]

use std::process::exit;
use toka::{Mask, Options};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = Options::default();
    let mut input = None;
    let mut out = None;
    let mut dex = false;
    let mut entry: Option<String> = None;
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
    let result = if dex {
        toka::dex::dex_bytes(raw).and_then(|bytes| toka::dex::compile::compile(&bytes, &opts, entry.as_deref()))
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
                eprintln!("{} unresolved, each bound to the brk #1 stub until the library is linked in:", image.unresolved.len());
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
    eprintln!("toka: {why}\nusage: toka <in.wasm|in.wat> [-o <out.bin>] [--fixed K] [--bti] [--reserve LOG2] [--lib]\n       toka --dex <classes.dex|app.apk> [-o <out.bin>] [--entry 'Lpkg/Class;.method'] [--fixed K] [--bti] [--reserve LOG2]");
    exit(2)
}
