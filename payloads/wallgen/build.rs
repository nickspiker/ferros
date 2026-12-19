fn main() {
    // The native image's link: its script, position independence and the relocations left for `relocate`. A WebAssembly build (docs/TOKA.md, the demo build's page) links as a module and takes none of them.
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64") {
        let ld = std::path::Path::new("payloads/wallgen/payload.ld");
        println!("cargo:rustc-link-arg=-T{}", ld.display());
        // Position-independent, as the display server links: the console's `core::fmt` vtables are absolute words in data, left as .rela.dyn entries that ferros_sys::relocate() applies at entry (the first build faulted at an unrelocated one, 2026-10-26).
        for a in ["-pie", "--no-dynamic-linker", "-z", "norelro", "-z", "notext"] {
            println!("cargo:rustc-link-arg={a}");
        }
        println!("cargo:rerun-if-changed={}", ld.display());
    }
}
