//! The clock puck's face on the demo's deck: the device's own drawing (payloads/clock/src/face.rs, the same file), given the time of day from the browser's clock where the puck reads the kernel's.

use crate::puck::{Env, Face};
pub use ferros_theme::Theme;

#[path = "../../../payloads/clock/src/face.rs"]
mod face;

/// The ticks a second the time is counted in: the device's counter (24.576 MHz), which a dozenal place's unit, 50 s / 12, divides whole.
const HZ: i64 = 24_576_000;

/// Seconds in a civil day.
const DAY: f64 = 86400.;

/// The circle has room for the fuller face: on the device, a circle at least half the panel across; here 2^9 pixels, as the other faces take it (faces.rs `large`).
fn large(d: usize) -> bool {
    d >= 1 << 9
}

/// Ticks into the civil day in the zone at `env.now`.
/// The browser's clock gave `now` as POSIX seconds moved to Eagle's epoch (web.rs `env`), so the same move back and the zone give the civil second.
fn ticks(env: &Env) -> i64 {
    let civil = env.now - ferros_tide::eagle_from_unix(0) + env.zone as f64;
    let of_day = civil - libm::floor(civil / DAY) * DAY;
    (of_day * HZ as f64) as i64
}

pub struct Clock;

impl Face for Clock {
    fn name(&self) -> &'static str {
        "clock"
    }
    fn paint(&mut self, px: &mut [u64], d: usize, env: &mut Env) {
        let tm = face::time(ticks(env), HZ, env.base, large(d));
        face::face(px, d, (1., 0.), &tm, &ferros_theme::THEMES[env.theme], env.glyphs);
    }
    /// The puck's own cadence (payloads/clock main.rs `next_draw`): the next whole tenth of a second of the time of day while large, the next whole second otherwise.
    fn deadline(&self, d: usize, env: &Env) -> f64 {
        let period = HZ / if large(d) { 10 } else { 1 };
        env.now + (period - ticks(env) % period) as f64 / HZ as f64
    }
}
