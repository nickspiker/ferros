//! dex-scan: the library surface an app needs (docs/APK.md "The measure"), from its classes.dex or its APK.
//!
//! Usage: dex-scan [--launch] <classes.dex|app.apk>
//! An APK's every DEX file is read as one program (classes.dex, classes2.dex, ...; toka/src/dex/merge.rs), and its manifest for the launch path.
//! `--methods` lists every method reference by its index (the program's, merged), which a Java stack on the console names.
//! `--launch` walks the launch path from the manifest's application and launcher (toka/src/dex/reach.rs) and prints what it reaches, in first-reach order (docs/APK.md "The launch path"), every member with its chain; `--launch-short` the chains of the first 256 only (toka/tests/apk/keep-launch.md); `--launch-depth` walks depth first (each call followed when it is met), an approximation of the order the members run in.

use std::process::exit;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let launch_walk = args.first().is_some_and(|a| a == "--launch" || a == "--launch-short" || a == "--launch-depth");
    let short = args.first().is_some_and(|a| a == "--launch-short" || a == "--launch-depth");
    let depth = args.first().is_some_and(|a| a == "--launch-depth");
    let listing = args.first().is_some_and(|a| a == "--methods");
    if launch_walk || listing {
        args.remove(0);
    }
    let [path] = args.as_slice() else {
        eprintln!("usage: dex-scan [--launch | --launch-short | --launch-depth | --methods] <classes.dex|app.apk>");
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
    // Every method reference by its index in the program's tables, as the library's Java stack names them (abi.rs `FRAME_METHOD_SHIFT`).
    if listing {
        for k in 0..dex.methods.len() as u32 {
            println!("A#{k} {}", dex.method_desc(k));
        }
        return;
    }
    if launch_walk {
        let Some(l) = &launch else {
            eprintln!("dex-scan: {path}: --launch needs an APK's manifest");
            exit(2)
        };
        let model = toka::dex::classes::Model::new(&dex).unwrap_or_else(|e| {
            eprintln!("dex-scan: {path}: {e}");
            exit(1)
        });
        let Some((alias, target)) = l.launchers.first() else {
            eprintln!("dex-scan: {path}: the manifest has no launcher activity");
            exit(1)
        };
        let activity = target.as_deref().unwrap_or(alias);
        let phases = toka::dex::reach::launch_phases(l.application.as_deref(), &l.providers, activity);
        let t = std::time::Instant::now();
        let r = toka::dex::reach::walk(&model, &phases, depth);
        eprintln!("dex-scan: the walk took {} ms", t.elapsed().as_millis());
        print!("{}", r.report(&model, &phases, if short { 1 << 8 } else { usize::MAX }));
        return;
    }
    let surface = toka::dex::scan::scan(&dex).unwrap_or_else(|e| {
        eprintln!("dex-scan: {path}: {e}");
        exit(1)
    });
    let sizes: Vec<String> = files.iter().map(|f| f.len().to_string()).collect();
    println!("{path}: {} DEX file(s) of {} bytes", files.len(), sizes.join(" + "));
    print!("{}", toka::dex::scan::report(&dex, &surface, launch.as_ref()));
}
