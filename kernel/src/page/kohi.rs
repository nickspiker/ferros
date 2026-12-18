//! The page's entropy: what the kernel's logic files ask of kohi.rs.
//! The device gathers from three sources of its own (the firmware's generator, the processor's, the counter's jitter) and tests each; a page has the browser's generator and nothing else, taken as it is.

#[link(wasm_import_module = "platform")]
unsafe extern "C" {
    /// `len` bytes at `at` filled from the browser's generator.
    #[link_name = "random"]
    fn host_random(at: *mut u8, len: usize);
}

/// One source's health, the device's shape. The page's one source says present and passing; the two it lacks say absent.
#[derive(Clone, Copy, Default)]
pub struct Health {
    pub present: bool,
    pub rct_fail: bool,
    pub apt_fail: bool,
    pub level_fail: u8,
    pub ones: u32,
    pub us: u32,
}

impl Health {
    pub fn ok(&self) -> bool {
        self.present && !self.rct_fail && !self.apt_fail && self.level_fail == 0
    }
    pub fn packed(&self) -> u32 {
        self.present as u32 | (self.rct_fail as u32) << 1 | (self.apt_fail as u32) << 2 | (self.level_fail as u32) << 8 | (self.ones / 2) << 16
    }
}

/// Words from the browser's generator.
pub(crate) fn trng_words(out: &mut [u64]) -> bool {
    unsafe { host_random(out.as_mut_ptr() as *mut u8, out.len() * 8) };
    true
}

/// The counter's jitter is not read on a page: its clock is the browser's, coarse by design.
pub(crate) fn jitter_deltas(_scratch: &mut [u8], _n: usize, _each: impl FnMut(u64)) -> bool {
    false
}

pub fn wipe_jump_pool() {}

/// A fresh secret under `context` and the sources' health: `derive_key(context, 32 bytes of the browser's generator)`.
pub fn gather(context: &str) -> (Option<[u8; 32]>, [Health; 3]) {
    let mut raw = [0u8; 32];
    unsafe { host_random(raw.as_mut_ptr(), 32) };
    let k = blake3::derive_key(context, &raw);
    crate::keys::wipe(&mut raw);
    (Some(k), [Health { present: true, ..Health::default() }, Health::default(), Health::default()])
}
