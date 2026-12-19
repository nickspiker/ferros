fn main() {
    // The native image's link: its script, position independence and the relocations left for `relocate`. A WebAssembly build (docs/TOKA.md, the demo build's page) links as a module and takes none of them.
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64") {
        let ld = std::path::Path::new("payloads/pucks/payload.ld");
        println!("cargo:rustc-link-arg=-T{}", ld.display());
        // Position-independent, as the clock links (payloads/clock/build.rs).
        for a in ["-pie", "--no-dynamic-linker", "-z", "norelro", "-z", "notext"] {
            println!("cargo:rustc-link-arg={a}");
        }
        println!("cargo:rerun-if-changed={}", ld.display());
    }

    // The tide puck's stations: every station document in crates/tide/stations/ and their catalog, bundled whole, so no request ever names a station near the person (PUCKS.md "Its data rides with it, whole").
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dir = manifest.join("../../crates/tide/stations");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut docs: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.to_string_lossy().ends_with(".tide.vsf")).collect();
    docs.sort();
    let mut out = String::from("pub static STATIONS: &[(&str, &[u8])] = &[\n");
    for p in &docs {
        let id = p.file_name().unwrap().to_string_lossy().trim_end_matches(".tide.vsf").to_string();
        out += &format!("    ({id:?}, include_bytes!({:?})),\n", p.canonicalize().unwrap());
    }
    out += "];\n";
    out += &format!("pub static CATALOG: &[u8] = include_bytes!({:?});\n", dir.join("catalog.vsf").canonicalize().unwrap());
    std::fs::write(std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("stations.rs"), out).unwrap();
}
