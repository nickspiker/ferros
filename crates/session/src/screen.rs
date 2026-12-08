//! THE SCREEN: the display's finished frame as one VSF visual, the document tools/screencap writes and no other.
//! The frame is the display's working values (payloads/display draw.rs `Px`): a u64 a pixel, R, G, B, A at 16 bits each from the low end, a gamma-2 value with white at Q14, so light = (v / 2^14)^2; rows top first.
//! The visual is one Display plane, VSF RGB, gamma2tanh at 16 bits, planar [3, height, width]: each working value turned into a g2t code by vsf's own encoder, the exact inverse of how a reader turns the plane back into light, so the headroom above white is kept.
//!
//! It is the frame before the display's present stage (docs/FLEET-SESSION.md "The screen"): no adaptation to the room's light, no panel transform, no dither.
//! So it shows what the windows drew, the same in any room, and not the panel's look at that moment.

use alloc::string::String;
use alloc::vec::Vec;
use vsf::colour::convert::delinearize_gamma2tanh_bits_f32;
use vsf::types::BitPackedTensor;
use vsf::visual::{Encoding, Plane, Primaries, Visual};

/// A frame being taken in, in whatever runs of bytes its carrier hands over.
pub struct Screen {
    width: usize,
    height: usize,
    /// Planar samples: R, then G, then B.
    samples: Vec<u16>,
    /// Whole pixels taken so far.
    pixels: usize,
    /// The bytes of a pixel a run ended inside.
    part: Vec<u8>,
    /// The g2t code of every working value: the encoder run once a value, not once a sample.
    codes: Vec<u16>,
}

impl Screen {
    /// A frame of `width` × `height` pixels to come. None for a frame with no pixels, or one whose size does not fit an address.
    pub fn new(width: usize, height: usize) -> Option<Self> {
        // WHY checked: the two sizes are another process's words (the display's reply), and their product sizes an allocation.
        let n = width.checked_mul(height)?.checked_mul(3)?;
        if n == 0 {
            return None;
        }
        let codes = (0..1u32 << 16)
            .map(|v| {
                let x = v as f32 / (1 << 14) as f32;
                delinearize_gamma2tanh_bits_f32(x * x, 16) as u16
            })
            .collect();
        Some(Self { width, height, samples: alloc::vec![0; n], pixels: 0, part: Vec::new(), codes })
    }

    /// How many bytes the whole frame is.
    pub fn bytes(&self) -> usize {
        self.width * self.height * 8
    }

    /// The next run of the frame's bytes. False when it runs past the frame's end: nothing of it is taken.
    pub fn feed(&mut self, run: &[u8]) -> bool {
        let n = self.width * self.height;
        // WHY the check: the run is another process's, and the samples hold exactly one frame.
        if self.pixels * 8 + self.part.len() + run.len() > n * 8 {
            return false;
        }
        for &b in run {
            self.part.push(b);
            if self.part.len() == 8 {
                let p = u64::from_le_bytes(self.part[..].try_into().unwrap());
                self.part.clear();
                for c in 0..3 {
                    self.samples[c * n + self.pixels] = self.codes[(p >> (16 * c)) as u16 as usize];
                }
                self.pixels += 1;
            }
        }
        true
    }

    /// The visual, once every pixel is in. An error for a frame that came short, or a document that did not build.
    pub fn document(self) -> Result<Vec<u8>, String> {
        if self.pixels != self.width * self.height {
            return Err(String::from("the frame came short"));
        }
        let mut plane = Plane::encoded("display", "screen", self.width, self.height, Primaries::Vsf, Encoding::Gamma2Tanh, BitPackedTensor::pack(16, alloc::vec![3, self.height, self.width], &self.samples));
        plane.name = String::from("canvas");
        let v = Visual { title: String::from("ferros screen"), text: String::from("The display server's 16-bit canvas, before the panel's table and dither."), planes: alloc::vec![plane], ..Default::default() };
        v.write()
    }
}
