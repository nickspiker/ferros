//! The camera as an app holds it on ferros (docs/CAMERA.md "The endpoint", "The view", "The client crate"): what Lumis spoke to the driver from inside itself until 2026-11-30, shared so every app that holds the camera (Lumis, Photon's calls, a scanner) speaks the same bytes once.
//!
//! Three layers:
//! - [`wire`]: the endpoint's operations and the bytes they carry: a frame's header, the view an open gives, a MAP's answer, a SLITS answer, the slit's mode block, RAW10 unpacking. Nothing here calls the kernel, so it is tested on the host.
//! - [`list`]: the driver's camera list, a VSF document with a `camera` section per readout, as a [`Camera`] each.
//! - [`stream`] (ferros alone): a camera held: the open, each frame read in place with every plane it carries (the image, its phase-detect rows, the GPU's address of it), the manual controls (exposure, gain, focus, the frame), the close; and the slit ring, drained.
//!
//! The owner, 2026-11-30: no autofocus and no automation of any kind here; every plane supplied as the driver gives it, and the app decides what to do with them. The camera right is one, yes or no, and one holder at a time.

pub mod list;
pub mod wire;
pub mod ranger;
#[cfg(target_os = "ferros")]
pub mod stream;

pub use list::{parse_list, Camera};
pub use wire::*;
pub use ranger::{RangeFrame, Zone};
#[cfg(target_os = "ferros")]
pub use ranger::{Ranging, Read as RangeRead};
#[cfg(target_os = "ferros")]
pub use stream::{Ask, Endpoint, Frame, Plane, Refused, Slit, Stream};
