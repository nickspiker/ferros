//! The CSF firmware image (Arm's mali_csffw-r52p0.bin, the interface this service speaks), read whole into `gpu-mem` so its sections can be copied from it to where the MCU sees them.
//! Since 2026-12-07 from the device's own vendor partition first (`/firmware/mali_csffw-r52p0.bin`, the kernel's grant of the firmware slot's vendor, docs/FLASHER.md section 0), the vault's `gpu.fw` only when vendor has none: a production install never put that copy in the vault (the Pro, 2026-12-07: "gpu: no gpu.fw in the vault").
//! husky's base carries r52p0; akita's carries r54p1 and later only, so the 8a still runs the vault's copy until this service learns r54.

use crate::mem::{Mem, PAGE};

/// The file on the vendor partition, by the CSF interface this service speaks.
pub const VENDOR_PATH: &[u8] = b"/firmware/mali_csffw-r52p0.bin";

/// The image in memory: its address and length.
pub struct Image {
    pub at: usize,
    pub len: usize,
}

impl Image {
    pub fn bytes(&self) -> &[u8] {
        unsafe { core::slice::from_raw_parts(self.at as *const u8, self.len) }
    }
    pub fn u32_at(&self, off: usize) -> u32 {
        let b = self.bytes();
        u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
    }
}

/// Where the image came from.
#[derive(Clone, Copy, PartialEq)]
pub enum From {
    Vendor,
    Vault,
}

/// The image from the vendor partition grant `vendor`, else from the vault scope `store`, into freshly allocated pages, 4 KiB a read. None when neither has it.
/// Each read lands in a buffer in the arc and is copied on from there: a syscall's buffer is an offset into the arc, and `gpu-mem` lies outside it (a read straight into it was taken as an offset and overwrote this process's own code, 2026-11-04).
pub fn load(vendor: u64, store: u64, m: &mut Mem) -> Option<(Image, From)> {
    if let Some(img) = from_vendor(vendor, m) {
        return Some((img, From::Vendor));
    }
    from_vault(store, m).map(|img| (img, From::Vault))
}

/// The partition reader's ops (the kernel's partfs `part_call`): [1] + path answers the size in 8 bytes, [2] + offset + path the bytes from there.
fn from_vendor(vendor: u64, m: &mut Mem) -> Option<Image> {
    let mut req = [0u8; 9 + VENDOR_PATH.len()];
    req[0] = 1;
    req[1..1 + VENDOR_PATH.len()].copy_from_slice(VENDOR_PATH);
    let mut r = [0u8; 8];
    if ferros_sys::call(vendor, &req[..1 + VENDOR_PATH.len()], &mut r) != 8 {
        return None;
    }
    let len = u64::from_le_bytes(r) as usize;
    let at = m.alloc(len.div_ceil(PAGE));
    req[0] = 2;
    req[9..].copy_from_slice(VENDOR_PATH);
    let mut buf = [0u8; PAGE];
    let mut off = 0;
    while off < len {
        req[1..9].copy_from_slice(&(off as u64).to_le_bytes());
        let n = (len - off).min(PAGE);
        let got = ferros_sys::call(vendor, &req, &mut buf[..n]);
        if got == 0 || got == ferros_sys::ERR {
            // The pages stay taken: the vault's copy goes into fresh ones, and this process starts once a boot.
            return None;
        }
        let got = got as usize;
        unsafe { core::ptr::copy_nonoverlapping(buf.as_ptr(), (at + off) as *mut u8, got) };
        off += got;
    }
    Some(Image { at, len })
}

fn from_vault(store: u64, m: &mut Mem) -> Option<Image> {
    let mut head = [0u8; 4];
    let len = ferros_sys::store_get_at(store, b"fw", 0, &mut head)?;
    let at = m.alloc(len.div_ceil(PAGE));
    let mut buf = [0u8; PAGE];
    let mut off = 0;
    while off < len {
        let n = (len - off).min(PAGE);
        ferros_sys::store_get_at(store, b"fw", off, &mut buf[..n])?;
        unsafe { core::ptr::copy_nonoverlapping(buf.as_ptr(), (at + off) as *mut u8, n) };
        off += n;
    }
    Some(Image { at, len })
}
