fn main() {
    let ld = std::path::Path::new("payloads/map/payload.ld");
    // The native image's link: its script, position independence and the relocations left for `relocate`. A WebAssembly build (docs/TOKA.md) links as a module and takes none of them.
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64") {
        println!("cargo:rustc-link-arg=-T{}", ld.display());
        // Position-independent link: absolute addresses in data become .rela.dyn entries that ferros_sys::relocate() applies at entry (the vtables of `dyn` traits, for one — fontdue's outline builder faulted at an unrelocated one on 2026-10-16).
        println!("cargo:rustc-link-arg=-pie");
        println!("cargo:rustc-link-arg=--no-dynamic-linker");
        println!("cargo:rustc-link-arg=-z");
        println!("cargo:rustc-link-arg=norelro");
        // The absolute words live in .rodata; lld only leaves relocations in a read-only section with `-z notext`.
        println!("cargo:rustc-link-arg=-z");
        println!("cargo:rustc-link-arg=notext");
        println!("cargo:rerun-if-changed={}", ld.display());
    }
    // FERROS_PRODUCTION, as the kernel's build.rs takes it (cfg ferros_production; docs/FLASHER.md "Production images"): a production map has no Android page and no path to the Android requests, which a production kernel compiles out and no longer acts on.
    // The same variable `DEV` reads (option_env!), so the two never disagree.
    println!("cargo:rustc-check-cfg=cfg(ferros_production)");
    println!("cargo:rerun-if-env-changed=FERROS_PRODUCTION");
    if std::env::var("FERROS_PRODUCTION").is_ok() {
        println!("cargo:rustc-cfg=ferros_production");
    }
}
