//! What the deck asks of a puck's face in the browser: its square painted as the device's puck paints it, and the taps and drags the device's display would hand it.
//! The square is `d` x `d` pixels of G2t16 in a u64 (alpha in bits 48-63, then each channel's premultiplied darkness of a VSF g2t code), exactly what a puck hands the display on the device.

use ferros_glyphs::Glyphs;

/// What a face draws from: the moment, the place and the person's settings, which on the device come from the kernel's time, the kept place and the preferences page.
pub struct Env<'a> {
    /// Eagle seconds now.
    pub now: f64,
    /// Seconds east of UTC.
    pub zone: i64,
    /// The number base the faces count in: 10, 12 or 16.
    pub base: u8,
    pub place: ferros_sky::Place,
    /// The theme's slot in ferros_theme::THEMES.
    pub theme: usize,
    pub glyphs: &'a mut Glyphs,
}

pub trait Face {
    fn name(&self) -> &'static str;
    /// The face into `px` (`d` * `d`, cleared to 0 by the caller), front to back as the device's puck draws it.
    fn paint(&mut self, px: &mut [u64], d: usize, env: &mut Env);
    /// Eagle seconds at which the face next looks different with no input (the moment the device's puck would wake to draw again); infinity for never.
    fn deadline(&self, d: usize, env: &Env) -> f64;
    /// A tap at (x, y) pixels from the square's centre, y down. True when the face changed and wants painting.
    fn tap(&mut self, _x: f32, _y: f32, _d: usize, _env: &mut Env) -> bool {
        false
    }
    /// A drag inside the face from `from` to `to`, pixels from the centre, y down. True when the face took it and changed; false leaves the drag to the deck (the circle moves).
    fn drag(&mut self, _from: (f32, f32), _to: (f32, f32), _d: usize, _env: &mut Env) -> bool {
        false
    }
    /// What the face keeps, as its puck keeps it on the device: the value's name in the puck's own scope and its document, a complete VSF file stamped `now` (Eagle oscillations). None for a face that keeps nothing.
    /// Asked at each lift on the face; what the device's vault would hold then.
    fn kept(&self, _now: i64) -> Option<(&'static [u8], Vec<u8>)> {
        None
    }
    /// The face as its kept document says it was. A document that is not this face's, or not whole, leaves the face as it is.
    fn restore(&mut self, _doc: &[u8]) {}
}
