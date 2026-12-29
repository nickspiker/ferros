//! The page's storage, under the UFS controller's name: what the kernel asks of `ufs.rs`, answered by a browser page's own file (the demo build, ferros_kernel `ferros_demo`).
//! The device's file drives a UFS host controller; this one keeps the same blocks (4 KiB, by unit and block number) in whatever the page gives behind three imports, so the kernel's vault, log and partition code runs over it as written.

const BLOCK: usize = 4096;

#[link(wasm_import_module = "disk")]
unsafe extern "C" {
    /// `n` blocks of unit `lun` from block `lba` into memory at `dst`; 1 when all were read.
    #[link_name = "read"]
    fn host_read(lun: u32, lba: u32, n: u32, dst: usize) -> u32;
    /// `n` blocks from memory at `src` to unit `lun` at block `lba`; 1 when all were written.
    #[link_name = "write"]
    fn host_write(lun: u32, lba: u32, n: u32, src: usize) -> u32;
    /// Everything written to unit `lun` kept by the page past its own end; 1 when it is.
    #[link_name = "sync"]
    fn host_sync(lun: u32) -> u32;
}

/// The most blocks one command moves, as the device's.
pub const RUN_MAX: usize = 1 << 8;
/// The device learns its controller's table entry size; a page has none to learn, and says the standard one from the start so every run is one command.
pub static PRDT_STRIDE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(16);
pub static RUNS_ON: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);
/// The device's one named block outside a write window (ufs.rs `WRITE_BLOCK`): a page's file has no window and rules no write, so the word is kept for the callers that set it and read by nothing.
pub static WRITE_BLOCK: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// The one-block buffer every single-block command moves thru, as the device's controller has one.
#[repr(align(4096))]
struct Buffer(core::cell::UnsafeCell<[u8; BLOCK]>);
// Callers hold the kernel lock around every command, as on the device.
unsafe impl Sync for Buffer {}
static BUFFER: Buffer = Buffer(core::cell::UnsafeCell::new([0; BLOCK]));

pub struct UfsController;

impl UfsController {
    pub fn new(_base: usize) -> Self {
        UfsController
    }

    /// Read one block of unit 0 into the buffer. 0 = success, as the device's completion status.
    pub fn read_block(&self, lba: u32) -> u8 {
        self.read_block_lun(0, lba)
    }

    pub fn read_block_lun(&self, lun: u8, lba: u32) -> u8 {
        (unsafe { host_read(lun as u32, lba, 1, BUFFER.0.get() as usize) } != 1) as u8
    }

    /// Write the buffer to one block of unit 0. 0 = success.
    pub fn write_block(&self, lba: u32) -> u8 {
        self.write_block_lun(0, lba)
    }

    pub fn write_block_lun(&self, lun: u8, lba: u32) -> u8 {
        (unsafe { host_write(lun as u32, lba, 1, BUFFER.0.get() as usize) } != 1) as u8
    }

    pub fn sync_cache_lun(&self, lun: u8) -> bool {
        unsafe { host_sync(lun as u32) == 1 }
    }

    pub fn read_run_lun(&self, lun: u8, lba: u32, n: usize, dst: usize) -> bool {
        unsafe { host_read(lun as u32, lba, n as u32, dst) == 1 }
    }

    pub fn write_run_lun(&self, lun: u8, lba: u32, n: usize, src: usize) -> bool {
        unsafe { host_write(lun as u32, lba, n as u32, src) == 1 }
    }

    pub fn probe_prdt_stride(&self, _lun: u8, _lba: u32, _scratch: usize) -> u32 {
        16
    }

    pub fn data_buffer(&self) -> &[u8; BLOCK] {
        unsafe { &*BUFFER.0.get() }
    }

    #[allow(clippy::mut_from_ref)]
    pub fn data_buffer_mut(&self) -> &mut [u8; BLOCK] {
        unsafe { &mut *BUFFER.0.get() }
    }

    /// The last command's SCSI status: a page's file has none but good.
    pub fn last_response_status(&self) -> u8 {
        0
    }

    /// The device's attributes and flags (which boot unit, the power-on write protect): a page's file has none, so a read finds nothing, a write of an attribute is refused, and a flag set is taken as done.
    pub fn read_attribute(&self, _idn: u8, _index: u8) -> Option<u32> {
        None
    }

    pub fn write_attribute(&self, _idn: u8, _index: u8, _value: u32) -> bool {
        false
    }

    pub fn set_flag(&self, _idn: u8) -> bool {
        true
    }

    /// The link's sleep: a page's file has no link.
    pub fn h8_wake_now(&self) {}

    pub fn h8_enter_if_idle(&self, _idle_ticks: u64) -> bool {
        false
    }

    /// Since when the link has been awake and idle, for the loop's next deadline: no link, no deadline.
    pub fn h8_awake_since() -> Option<u64> {
        None
    }
}

/// Whether the link sleeps when idle: a page's file has no link to put to sleep.
pub static H8_ENABLED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
