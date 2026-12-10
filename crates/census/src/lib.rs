//! The Device page's census (docs/DEVICE-PAGE.md; owner, 2026-12-09: "proper system monitor, vault, all the things", "literally tracing out the entire disk and same for ram into the GUI under a view button").
//!
//! Three pure parts, shared by the kernel (which writes) and the deck's program (which reads and draws), each tested on the host:
//! - `doc`: the census as one complete VSF document, who holds each 2 MiB frame of RAM as runs, the processes, the device.
//! - `hilbert`: the curve the frames are laid on, so a process's frames show as a blob and the owner map and the content image overlay.
//! - `rgb`: a byte as RRRGGGBB (the owner: "RRRGGGBB is generally what I assign for bits"), and the bytes under a pixel averaged per channel.
//!
//! And the vault's half, written by the vault process and read by the deck's program:
//! - `vault`: the vault's census (its disk by tenant, as runs) and the plaintext scan's state and finds, each one complete VSF document.
//! - `engine` (feature `engine`, the vault process's alone): the census taken from the engine's own bookkeeping, and what the scan makes of a block.
//!
//! And what the page itself makes of them, pure so the host tests it:
//! - `page`: runs laid on the curve as texels (the RAM's and the disk's), how coarse the disk's picture is, the vault's rows, and the run under a finger.
#![no_std]

extern crate alloc;

pub mod doc;
#[cfg(feature = "engine")]
pub mod engine;
pub mod hilbert;
pub mod page;
pub mod rgb;
pub mod vault;

/// The syscall's ops (kernel process.rs `SYS_CENSUS`, ferros_sys `census`).
pub mod op {
    /// The census document into the caller's buffer.
    pub const DOCUMENT: u64 = 0;
    /// The RAM content image into the caller's buffer.
    pub const IMAGE: u64 = 1;
    /// The vault's census document (`vault`), from the vault process: x2 the buffer's room, x3 the offset into the document; answered the document's whole length, its bytes from the offset written (one transfer at most).
    /// The vault makes the document at offset 0 and hands that one out from later offsets (`vault::fetch`).
    pub const VAULT: u64 = 2;
    /// The plaintext scan started in the vault process: answered 0 started, 1 one is running already.
    pub const SCAN_START: u64 = 3;
    /// The scan's document (`vault::Scan`: where it stands and what it found), asked as `VAULT` is.
    pub const SCAN: u64 = 4;
}

/// What the kernel sends the vault process for the three vault ops (its op `VOP_CENSUS`, the first byte of the request's rest; payloads/vault `census`): one definition for the kernel that forwards and the vault that answers.
pub mod ask {
    /// The census document: then the offset (u64 LE) and the length (u32 LE).
    pub const DOCUMENT: u8 = 0;
    /// Start the scan.
    pub const SCAN_START: u8 = 1;
    /// The scan's document: then the offset and the length.
    pub const SCAN: u8 = 2;
}

/// The bytes of one pixel of the RAM image as the kernel writes it: red, green and blue (each the mean of its channel over the bytes read, scaled to 0 to 255), then how much of the pixel was read (`READ_ALL` all of it, 0 none: a region the kernel does not read, drawn by its class).
pub const PIXEL: usize = 4;
/// A pixel every byte of which was read.
pub const READ_ALL: u8 = 255;
