//! The ferros.org demo: real pucks on a deck in a browser.
//! The faces are the device's own code behind `puck::Face` (faces.rs), the deck packs them with the device's own pack (deck.rs), and the compose is this crate's, front to back on WebGPU (gpu.rs, wasm32 only).

pub mod clock;
pub mod deck;
pub mod faces;
pub mod puck;

#[cfg(target_arch = "wasm32")]
mod gpu;
#[cfg(target_arch = "wasm32")]
mod web;
