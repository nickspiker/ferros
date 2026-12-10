fn main() {
    let ld = std::path::Path::new("seed/aarch64.ld");
    println!("cargo:rustc-link-arg=-T{}", ld.display());
    println!("cargo:rerun-if-changed={}", ld.display());
    // FERROS_PRODUCTION, as the kernel's build.rs takes it (cfg ferros_production): a production seed has no unsigned path, so a key of all zeros halts it at its self-check, and it carries the symbol ferros-mkimg reads to refuse it a zero key (docs/SEED.md, "A production seed").
    println!("cargo:rustc-check-cfg=cfg(ferros_production)");
    println!("cargo:rerun-if-env-changed=FERROS_PRODUCTION");
    if std::env::var("FERROS_PRODUCTION").is_ok() {
        println!("cargo:rustc-cfg=ferros_production");
    }
}
