//! The page's thermal zones: the device has seven sensors and a policy over them; a page has none, and the count stands so what is sized by it compiles.

pub const ZONES: usize = 7;

/// No zone is read, so none is hottest and nothing is held back.
pub fn hottest() -> Option<(usize, u8)> {
    None
}

pub fn throttled() -> bool {
    false
}
