//! The ferros.org demo: real pucks on a deck in a browser.
//! The glass opens on the attest screen (attest.rs: the device's mark, keyboard and words); a handle presented there becomes the demo device's seed, and the deck comes up over that seed's wallpaper (wall.rs).
//! The faces are the device's own code behind `puck::Face` (faces.rs), the deck packs them with the device's own pack (deck.rs), and the compose is this crate's, front to back on WebGPU (gpu.rs, wasm32 only).

pub mod attest;
pub mod boot;
pub mod clock;
pub mod deck;
pub mod faces;
pub mod keep;
pub mod pixel;
pub mod puck;
pub mod wall;

#[cfg(target_arch = "wasm32")]
mod gpu;
#[cfg(target_arch = "wasm32")]
mod opfs;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
mod work;
pub mod chrome;
