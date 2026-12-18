//! The machine under the kernel's logic, by name: what a call handler or the scheduler asks of the processor itself.
//! Each is the one instruction, or the few, that stood where it is now called, compiled in place (`inline(always)`): the device's kernel is the same code as before the names (its `.text` compared at each move).
//! The names are the seam a demo build stands on (owner, 2026-12-18: "Production, development and demo", "the thinnest fucking shim possible leading to the REAL GODDAMMNNNN OS"): a kernel built for a browser gives each a body of the page's and takes every file above this one as it is.
//! Two bodies, one set of names: `device.rs` is the processor's own instructions, `page.rs` is what a browser page gives in their place (a build for wasm32, cfg `ferros_demo`, kernel/build.rs).

#[cfg(not(ferros_demo))]
mod device;
#[cfg(not(ferros_demo))]
pub(crate) use device::slice_ctl_into;
#[cfg(not(ferros_demo))]
pub use device::*;

#[cfg(ferros_demo)]
mod page;
#[cfg(ferros_demo)]
pub(crate) use page::slice_ctl_into;
#[cfg(ferros_demo)]
pub use page::*;
