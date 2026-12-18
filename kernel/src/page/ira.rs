//! The page's ira: what the kernel's logic files ask of ira.rs.
//! The device derives its ira from what is fixed in its own silicon and storage, each source read twice; a page has no such thing, and a demo holds no real identity, so every demo has one ira, the same in every browser, derived from a public phrase.
//! It roots the vault's seal as the device's does, so the vault the page keeps opens again on the next visit.

const DEMO_IRA_CONTEXT: &str = "ferros 2026-12-18 demo ira, public";

/// The demo's ira. Never fails: there is no source to disagree.
pub fn derive_ira() -> Result<[u8; 32], u32> {
    Ok(blake3::derive_key(DEMO_IRA_CONTEXT, b"alumina"))
}

pub fn keep_ira(ira: &mut [u8; 32]) -> bool {
    crate::keys::set(crate::keys::IRA, ira)
}

/// `blake3::derive_key(context, ira)`. None before vault boot has kept one.
pub fn derive(context: &str) -> Option<[u8; 32]> {
    crate::keys::derive(crate::keys::IRA, context)
}

/// The silicon's own values the device's boot report names: a page has none.
pub fn read_ap_hw_tune() -> [u8; 32] {
    [0; 32]
}

pub fn read_asv_tbl() -> [u8; 64] {
    [0; 64]
}

pub fn read_hpm_asv() -> [u8; 64] {
    [0; 64]
}

pub fn read_dvfs_version() -> u8 {
    0
}
