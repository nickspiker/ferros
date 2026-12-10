fn main() {
    // FERROS_PRODUCTION, as the kernel's and the seed's build.rs take it (cfg ferros_production): in a production seed `Trust` has no unsigned value at all.
    // Only for the bare-metal build, the seed's: the host tools and the tests of this crate read development vaults whatever the environment holds.
    println!("cargo:rustc-check-cfg=cfg(ferros_production)");
    println!("cargo:rerun-if-env-changed=FERROS_PRODUCTION");
    if std::env::var("FERROS_PRODUCTION").is_ok() && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        println!("cargo:rustc-cfg=ferros_production");
    }
}
