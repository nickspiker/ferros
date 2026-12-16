//! The two pixels the device's code hands the demo, and the one step between them.
//! - A working pixel: what a process draws into its surface (honeycomb, tapuwae's `pack16`, the wallpaper's `pack`). R, G and B in bits 0-15, 16-31 and 32-47, each the square root of its light with white at 2^14, light over black.
//! - G2t16: what the compose takes (ferros_puck's squares, shader.wgsl). α in bits 48-63, then R, G and B, each the premultiplied darkness of a gamma2tanh code.
//! On the device the display server makes the second from the first as it composes a window; here `Codes` does, once a pixel, on its way to the GPU.

/// The darkness of every working value: 2^16 − 1 less the gamma2tanh code tanh(v / 2^14) · 2^16, as ferros_puck::square's `dark` has it for an 8-bit code.
/// The table has all 2^16 values a 16-bit lane can hold, so no lane is looked up past it; tanh is under 1, so no code reaches 2^16.
pub struct Codes(Vec<u16>);

impl Codes {
    pub fn new() -> Codes {
        Codes((0..1u32 << 16).map(|v| (65535 - (libm::tanhf(v as f32 * (1. / (1 << 14) as f32)) * 65536.) as u32) as u16).collect())
    }

    /// A working pixel as an opaque G2t16 pixel: its light over black, whatever the surface's own top bits say of what shows thru it (the demo's surfaces lie over black).
    #[inline]
    pub fn opaque(&self, p: u64) -> u64 {
        let d = |sh: u32| self.0[(p >> sh & 0xFFFF) as usize] as u64;
        0xFFFF << 48 | d(0) << 32 | d(16) << 16 | d(32)
    }

    /// A grey working value as an opaque G2t16 pixel: a label's colour.
    #[inline]
    pub fn grey(&self, v: u16) -> u64 {
        let d = self.0[v as usize] as u64;
        0xFFFF << 48 | d << 32 | d << 16 | d
    }
}
