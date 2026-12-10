//! The Device page's census (docs/DEVICE-PAGE.md; owner, 2026-12-09: "proper system monitor, vault, all the things", "literally tracing out the entire disk and same for ram into the GUI under a view button").
//!
//! Three pure parts, shared by the kernel (which writes) and the deck's program (which reads and draws), each tested on the host:
//! - `doc`: the census as one complete VSF document, who holds each 2 MiB frame of RAM as runs, the processes, the device.
//! - `hilbert`: the curve the frames are laid on, so a process's frames show as a blob and the owner map and the content image overlay.
//! - `rgb`: a byte as RRRGGGBB (the owner: "RRRGGGBB is generally what I assign for bits"), and the bytes under a pixel averaged per channel.
#![no_std]

extern crate alloc;

pub mod doc;
pub mod hilbert;
pub mod rgb;

/// The syscall's ops (kernel process.rs `SYS_CENSUS`, ferros_sys `census`).
pub mod op {
    /// The census document into the caller's buffer.
    pub const DOCUMENT: u64 = 0;
    /// The RAM content image into the caller's buffer.
    pub const IMAGE: u64 = 1;
}

/// The bytes of one pixel of the RAM image as the kernel writes it: red, green and blue (each the mean of its channel over the bytes read, scaled to 0 to 255), then how much of the pixel was read (`READ_ALL` all of it, 0 none: a region the kernel does not read, drawn by its class).
pub const PIXEL: usize = 4;
/// A pixel every byte of which was read.
pub const READ_ALL: u8 = 255;
