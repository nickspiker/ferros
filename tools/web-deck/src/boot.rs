//! The boot's ring: what the glass shows from the press to the attest screen, the kernel's own (kernel checklist.rs, docs/BOOT.md "The boot ring"), restated over the demo's steps.
//! - **Where:** the attest screen's circle, the same centre and outer radius (r = w/3, its top at w·473/5376 + w/64).
//! - **Angle is a share of the boot:** the full circle is the whole boot, from the press to the last step's end, clockwise from 12 o'clock; each wedge spans its step from when it began to when it ended.
//!   The length is known only at the end, so the wedges are drawn to the last boot's length, which the device keeps (keep.rs `span`) and the worker hands over once it has the vault; from then the ring draws what it has, and each step after as it ends.
//!   A device that kept none (its first boot, or bound to no one) draws the whole ring once, exactly, at the end. No timer anywhere.
//! - **Lanes are cores:** the boot path in the inner lane, and the worker beside it in the outer lane, at the same angles while they overlap. The lanes span r/2 to r and split where their areas match, so a wedge's area is its duration in either lane.
//! - **Colour is order:** the warm ramp, dark brick to lime. **The centre disc is the boot's reason:** cold, dark brick; a page's device has no other, since its power was off.
//! The edges are hard, as the kernel's are: it draws whole pixels into its boot surface, before anything that could soften them has started.
//! What differs from the kernel's: the moments are the browser's clock in milliseconds, the directions come from libm where the kernel reads a quarter-wave table, and the pixels are G2t16 rows for the compose's ground and not a panel's words.

use ferros_puck::square::solid;

/// The boot's steps on the ring, in the order the boot path runs them, and the worker beside them.
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Step {
    /// The typeface read and its atlas made.
    Typeface,
    /// The system's layer solved and drawn for this glass: the trim, the console, the helm, the drawer.
    Chrome,
    /// The pucks' faces made and the deck laid out.
    Deck,
    /// The attest screen and its mark's first pass.
    Mark,
    /// The wait for the worker's word on what the device keeps, as the kernel's wairua waits for KOHI's words.
    Vault,
    /// The device assembled and its first frame asked.
    Init,
    /// On the worker, from its start to its answer: this crate loaded again there, the device's name taken, the vault opened and read.
    Worker,
}
pub const STEPS: usize = 7;
/// 0: the boot path (inner lane). 1: beside it on the worker (outer lane).
const LANE: [u8; STEPS] = [0, 0, 0, 0, 0, 0, 1];

/// Fine angles: a turn is 2^18, a quarter 2^16, 0 straight up, clockwise.
const FINE: i64 = 1 << 18;
const QUARTER: i64 = 1 << 16;

/// The colour ramp's stops, warm side only, and the disc's colour for a cold boot (checklist.rs `RAMP`, `REASON_RGB`).
const RAMP: [u32; 4] = [0x003C_0200, 0x00BB_3700, 0x00E4_B200, 0x00B4_FF00];
const COLD: u32 = 0x003C_0200;

/// Black, opaque: α and every lane's darkness whole.
pub const BLACK: u64 = u64::MAX;

/// The screen direction of fine angle `a`, Q14: x right, y down.
fn dir(a: i64) -> (i64, i64) {
    let t = a as f64 * (core::f64::consts::TAU / FINE as f64);
    ((libm::sin(t) * (1 << 14) as f64) as i64, (-libm::cos(t) * (1 << 14) as f64) as i64)
}

/// Step `i` of `n`'s colour along the ramp.
fn ramp(i: u32, n: u32) -> u32 {
    let pos = i * 3 * 256 / (n - 1);
    // WHY the two tests: the last step sits on the ramp's last stop, position 768, which is segment 2's far end and not a fourth segment's start. PROOF: i is under n (each step is counted once), so pos is at most 768, and RAMP has stops 0 to 3.
    let (seg, f) = if pos >= 768 { (2, 256) } else { ((pos / 256) as usize, pos % 256) };
    let (a, b) = (RAMP[seg], RAMP[seg + 1]);
    let ch = |sh: u32| -> u32 {
        let (x, y) = (((a >> sh) & 0xFF) as i32, ((b >> sh) & 0xFF) as i32);
        ((x + (y - x) * f as i32 / 256) as u32) << sh
    };
    ch(16) | ch(8) | ch(0)
}

pub struct Boot {
    /// The ring's zero: the press (the browser's clock, milliseconds).
    zero: f64,
    begin: [f64; STEPS],
    /// When each step ended; 0 while it has not.
    end: [f64; STEPS],
    /// Where the boot path's last step ended, after its wedge was shown: the next one begins there, so the showing is the black between wedges.
    path_at: f64,
    /// The full circle in milliseconds: the last boot's length, or 0 while unknown (the wedges wait).
    circle: f64,
    /// Which steps are on the ring, and how many.
    drawn: u32,
    n: u32,
    /// The glass's width, the band's first row, and the band: the rows the ring's box covers, whole rows of the glass, G2t16.
    w: usize,
    top: usize,
    px: Vec<u64>,
}

impl Boot {
    /// A boot begun at `zero` on a glass `w` wide: black, and the reason's disc, which answers the press before anything has started.
    pub fn new(zero: f64, w: usize) -> Boot {
        let mut b = Boot { zero, begin: [0.; STEPS], end: [0.; STEPS], path_at: zero, circle: 0., drawn: 0, n: 0, w: 0, top: 0, px: Vec::new() };
        b.size(w);
        b
    }

    /// The ring's centre in the band, its radius, the disc's radius, the lanes' (from, to) and the seam (checklist.rs `ring`).
    fn ring(&self) -> (i64, i64, i64, [(i64, i64); 2], i64) {
        let r = self.w as i64 / 3;
        // The lanes span r/2 to r, split where the areas match (r_mid² is the mean of r_in² and r_out²), with a gap of r/64 between them.
        let r_in = r / 2;
        let mid = libm::sqrt(((r_in * r_in + r * r) / 2) as f64) as i64;
        let gap = r >> 6;
        (self.w as i64 / 2, r, r_in - (r >> 4), [(r_in, mid - gap / 2), (mid + gap - gap / 2, r)], r >> 8)
    }

    /// The glass is `w` wide now: the band made again, black, with the disc, and every step that ended to be drawn again.
    pub fn size(&mut self, w: usize) {
        let r = w / 3;
        (self.w, self.top, self.drawn, self.n) = (w, w * 473 / 5376 + w / 64, 0, 0);
        self.px = vec![BLACK; w * (2 * r + 1)];
        let (cx, cy, disc, ..) = self.ring();
        let rgb = solid(COLD);
        for y in -disc..=disc {
            for x in -disc..=disc {
                if x * x + y * y <= disc * disc {
                    self.px[(cy + y) as usize * w + (cx + x) as usize] = rgb;
                }
            }
        }
    }

    /// The band's first row on the glass, and its rows.
    pub fn band(&self) -> (usize, &[u64]) {
        (self.top, &self.px)
    }

    /// A boot-path step has ended at `now`: it began where the last one ended.
    pub fn step(&mut self, s: Step, now: f64) {
        self.begin[s as usize] = self.path_at;
        self.end[s as usize] = now;
    }

    /// The boot path goes on from `now`: what it just drew has been shown.
    pub fn path(&mut self, now: f64) {
        self.path_at = now;
    }

    /// A step beside the boot path began, and ended.
    pub fn begin(&mut self, s: Step, now: f64) {
        self.begin[s as usize] = now;
    }
    pub fn end(&mut self, s: Step, now: f64) {
        self.end[s as usize] = now;
    }

    /// The last boot's length, milliseconds, as the device kept it: the ring is scaled from here on. None kept (0) leaves it waiting for `close`.
    pub fn scale(&mut self, ms: f64) {
        if self.circle == 0. && ms > 0. {
            self.circle = ms;
        }
    }

    /// Every step that has ended and is not on the ring yet, drawn; whether any was (checklist.rs `draw_new`).
    pub fn draw_new(&mut self) -> bool {
        // No scale yet: everything waits for the vault's word, or for `close`.
        if self.circle == 0. {
            return false;
        }
        let (.., lanes, _) = self.ring();
        let mut drew = false;
        for s in 0..STEPS {
            if self.end[s] == 0. || self.drawn & 1 << s != 0 {
                continue;
            }
            self.drawn |= 1 << s;
            let fine = |t: f64| ((t - self.zero) * FINE as f64 / self.circle) as i64;
            let (a0, a1) = (fine(self.begin[s]), fine(self.end[s]));
            // A boot longer than the last runs past the circle: that time is off the ring.
            let a1 = if a1 < FINE { a1 } else { FINE };
            if a0 < a1 {
                let (r1, r2) = lanes[LANE[s] as usize];
                self.wedge(r1, r2, a0, a1, solid(ramp(self.n, STEPS as u32)));
            }
            self.n += 1;
            drew = true;
        }
        drew
    }

    /// The boot is over at its last step's end: its length, milliseconds, for the next boot's scale; and when this one had none, the whole ring now, exactly to this boot's length (checklist.rs `close`).
    pub fn close(&mut self) -> f64 {
        let span = self.end[Step::Init as usize] - self.zero;
        self.scale(span);
        self.draw_new();
        span
    }

    /// One wedge: the annulus [r1, r2) between fine angles a0 and a1, in pieces of at most a quarter turn so each is a convex sector the cross-product test can take. The first seam's pixels along the start ray stay dark, so neighbouring steps read apart (checklist.rs `wedge`).
    fn wedge(&mut self, r1: i64, r2: i64, a0: i64, a1: i64, rgb: u64) {
        let (cx, cy, _, _, seam) = self.ring();
        let mut a = a0;
        while a < a1 {
            let b = if a + QUARTER < a1 { a + QUARTER } else { a1 };
            let (d0, d1) = (dir(a), dir(b));
            // The seam on the wedge's first piece only: c0 is the distance from the start ray in Q14.
            let seam = if a == a0 { seam << 14 } else { 0 };
            // Every pixel of the ring's box is in the band (its rows are the box's, and the glass is wider than the ring), so the walk is the box and the tests are the wedge's own.
            for y in -r2..=r2 {
                for x in -r2..=r2 {
                    let rr = x * x + y * y;
                    // Inside the piece: in the annulus, on the clockwise side of its start ray and the anticlockwise side of its end ray.
                    let c0 = d0.0 * y - d0.1 * x;
                    let c1 = x * d1.1 - y * d1.0;
                    if rr >= r1 * r1 && rr < r2 * r2 && c0 >= seam && c1 >= 0 {
                        self.px[(cy + y) as usize * self.w + (cx + x) as usize] = rgb;
                    }
                }
            }
            a = b;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(b: &Boot) -> usize {
        b.band().1.iter().filter(|&&p| p != BLACK).count()
    }

    #[test]
    fn a_first_boot_draws_its_ring_whole_at_the_end() {
        let mut b = Boot::new(100., 1344);
        let disc = lit(&b);
        assert!(disc > 0);
        b.begin(Step::Worker, 110.);
        b.step(Step::Typeface, 150.);
        assert!(!b.draw_new());
        b.path(160.);
        b.end(Step::Worker, 300.);
        b.step(Step::Init, 400.);
        assert_eq!(lit(&b), disc);
        assert_eq!(b.close(), 300.);
        assert!(lit(&b) > disc);
        // The last step ends where the circle does: 12 o'clock's left side is its colour, the ramp's place for the third step drawn.
        let (cx, r, ..) = b.ring();
        assert_eq!(b.px[(r - (r * 5 / 8)) as usize * b.w + (cx - 4) as usize], solid(ramp(1, STEPS as u32)));
    }

    #[test]
    fn a_scaled_boot_draws_each_step_as_it_ends() {
        let mut b = Boot::new(0., 1344);
        let disc = lit(&b);
        b.step(Step::Typeface, 100.);
        // The scale comes with the vault's word, and the ring then draws what it has.
        b.scale(400.);
        assert!(b.draw_new());
        let one = lit(&b);
        assert!(one > disc);
        b.path(100.);
        b.step(Step::Chrome, 200.);
        assert!(b.draw_new() && lit(&b) > one);
        assert!(!b.draw_new());
        // A new size draws all of it again.
        b.size(672);
        assert!(b.draw_new());
    }
}
