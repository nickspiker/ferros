//! dex-scan: the library surface an app needs (docs/APK.md "The measure"), from its classes.dex or its APK.
//!
//! Usage: dex-scan <classes.dex|app.apk>

use std::process::exit;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path] = args.as_slice() else {
        eprintln!("usage: dex-scan <classes.dex|app.apk>");
        exit(2)
    };
    let raw = std::fs::read(path).unwrap_or_else(|e| {
        eprintln!("dex-scan: {path}: {e}");
        exit(2)
    });
    let bytes = toka::dex::dex_bytes(raw).unwrap_or_else(|e| {
        eprintln!("dex-scan: {path}: {e}");
        exit(1)
    });
    let dex = toka::dex::parse(&bytes).unwrap_or_else(|e| {
        eprintln!("dex-scan: {path}: {e}");
        exit(1)
    });
    let surface = toka::dex::scan::scan(&dex).unwrap_or_else(|e| {
        eprintln!("dex-scan: {path}: {e}");
        exit(1)
    });
    println!("{path}: {} bytes", bytes.len());
    print!("{}", toka::dex::scan::report(&dex, &surface));
}
