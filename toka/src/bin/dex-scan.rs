//! dex-scan: the library surface an app needs (docs/APK.md "The measure"), from its classes.dex or its APK.
//!
//! Usage: dex-scan <classes.dex|app.apk>
//! An APK's every DEX file is read as one program (classes.dex, classes2.dex, ...; toka/src/dex/merge.rs), and its manifest for the launch path.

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
    let (files, manifest) = toka::dex::program_files(raw).unwrap_or_else(|e| {
        eprintln!("dex-scan: {path}: {e}");
        exit(1)
    });
    let mut dexes = vec![];
    for (k, bytes) in files.iter().enumerate() {
        let name = if k == 0 { "classes.dex".to_string() } else { format!("classes{}.dex", k + 1) };
        dexes.push(toka::dex::parse(bytes).unwrap_or_else(|e| {
            eprintln!("dex-scan: {path}: {name}: {e}");
            exit(1)
        }));
    }
    let dex = toka::dex::merge::merge(dexes).unwrap_or_else(|e| {
        eprintln!("dex-scan: {path}: {e}");
        exit(1)
    });
    let launch = manifest.map(|m| {
        toka::dex::axml::launch(&m).unwrap_or_else(|e| {
            eprintln!("dex-scan: {path}: {e}");
            exit(1)
        })
    });
    let surface = toka::dex::scan::scan(&dex).unwrap_or_else(|e| {
        eprintln!("dex-scan: {path}: {e}");
        exit(1)
    });
    let sizes: Vec<String> = files.iter().map(|f| f.len().to_string()).collect();
    println!("{path}: {} DEX file(s) of {} bytes", files.len(), sizes.join(" + "));
    print!("{}", toka::dex::scan::report(&dex, &surface, launch.as_ref()));
}
