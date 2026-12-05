//! The laser ranger's session (docs/CAMERA.md "The laser ranger": the Pro's VL53L8CX on the main module, thru the camera right): opened ready or at a rate, each frame's zones read, closed by its generation so no client closes a session another opened in its place. The frame's parsing is plain bytes, host-tested; the session calls the kernel.

use crate::wire::*;

/// One zone of a frame: ST's distance and status, its error estimate, reflectance and the return's strength.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Zone {
    pub mm: i16,
    pub status: u8,
    pub sigma: u16,
    pub reflectance: u8,
    pub signal: u16,
}

impl Zone {
    /// A range worth a distance: ST's statuses 5 (whole confidence), 6 and 9 (half).
    pub fn good(&self) -> bool {
        matches!(self.status, 5 | 6 | 9)
    }
}

/// A frame of the ranger: its count on the session, the die's temperature, the zones on a side (8, or 4) and each zone, row by row as the chip gives them (the puck turns them onto the glass).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RangeFrame {
    pub count: u32,
    pub temperature: i8,
    pub side: usize,
    pub zones: [Zone; RANGE_ZONES],
}

impl RangeFrame {
    /// A RANGE_FRAME reply's bytes as a frame; None for a refusal (the status byte) or a short reply.
    pub fn parse(b: &[u8]) -> Option<RangeFrame> {
        if b.len() < RANGE_REPLY || b[0] != 0 {
            return None;
        }
        let zones = b[6] as usize;
        let side = if zones == RANGE_ZONES { 8 } else { 4 };
        let mut f = RangeFrame { count: u32::from_le_bytes([b[1], b[2], b[3], b[4]]), temperature: b[5] as i8, side, zones: [Zone::default(); RANGE_ZONES] };
        for z in 0..side * side {
            let at = 7 + 8 * z;
            f.zones[z] = Zone { mm: i16::from_le_bytes([b[at], b[at + 1]]), status: b[at + 2], sigma: u16::from_le_bytes([b[at + 3], b[at + 4]]), reflectance: b[at + 5], signal: u16::from_le_bytes([b[at + 6], b[at + 7]]) };
        }
        Some(f)
    }

    /// The zone at `row`, `col` of the chip's grid.
    pub fn zone(&self, row: usize, col: usize) -> &Zone {
        &self.zones[row * self.side + col]
    }
}

/// What a RANGE_FRAME answered: a frame; `Busy`, another client's read is held (the driver holds one at a time: ask again later, never open again for it); `Gone`, no session or one from before the driver restarted (open again, once); `Failed`, the driver said it failed or answered short; `NoDriver`, no driver served the endpoint.
#[cfg(target_os = "ferros")]
pub enum Read {
    Frame(RangeFrame),
    Busy,
    Gone,
    Failed,
    NoDriver,
}

/// A session open on the ranger: its generation names it in each frame asked and in the close.
#[cfg(target_os = "ferros")]
pub struct Ranging {
    endpoint: crate::stream::Endpoint,
    generation: u8,
    /// The count of the last frame read: the next read waits for a newer one.
    after: u32,
}

#[cfg(target_os = "ferros")]
impl crate::stream::Endpoint {
    /// The ranger's session opened at `hz` reads a second (0: ready, asleep until a frame is asked, about 130 ms to one) with `integration` in 4 ms units (0: the driver's own); None when the driver refused or did not answer (no ranger on this device, or no driver).
    pub fn range_open(&self, hz: u8, integration: u8) -> Option<Ranging> {
        let mut r = [0u8; 4];
        let n = self.call_raw(&[OP_RANGE_OPEN, hz, integration], &mut r)?;
        (n >= 2 && r[0] == 0).then_some(Ranging { endpoint: *self, generation: r[1], after: 0 })
    }
}

#[cfg(target_os = "ferros")]
impl Ranging {
    pub fn generation(&self) -> u8 {
        self.generation
    }

    /// The newest frame past the last read, held until one lands (ready mode: the read it causes), or why none came (`Read`); each status its own answer, so a client never takes a held read or a lost session for a reason to open again at once (Lumis 0.2.106 on the Pro, 2026-12-04: 4434 opens in a millisecond against the Depth puck's held read).
    pub fn frame(&mut self) -> Read {
        let mut m = [OP_RANGE_FRAME, 0, 0, 0, 0, self.generation];
        m[1..5].copy_from_slice(&self.after.to_le_bytes());
        let mut b = [0u8; RANGE_REPLY];
        let Some(n) = self.endpoint.call_raw(&m, &mut b) else { return Read::NoDriver };
        match b[0] {
            0 => match RangeFrame::parse(&b[..n]) {
                Some(f) => {
                    self.after = f.count;
                    Read::Frame(f)
                }
                None => Read::Failed,
            },
            2 => Read::Busy,
            3 | 6 => Read::Gone,
            _ => Read::Failed,
        }
    }

    /// The session closed; whether the driver answered.
    pub fn close(self) -> bool {
        let mut r = [0u8; 4];
        self.endpoint.call_raw(&[OP_RANGE_CLOSE, self.generation], &mut r).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reply with two zones set is parsed back, and a refusal or a short reply is None.
    #[test]
    fn a_frame_parses() {
        let mut b = vec![0u8; RANGE_REPLY];
        b[1..5].copy_from_slice(&7u32.to_le_bytes());
        b[5] = 41;
        b[6] = 64;
        let at = 7 + 8 * 9;
        b[at..at + 8].copy_from_slice(&[0x90, 0x01, 5, 0x03, 0x00, 60, 0x10, 0x27]);
        let f = RangeFrame::parse(&b).unwrap();
        assert_eq!((f.count, f.temperature, f.side), (7, 41, 8));
        assert_eq!(*f.zone(1, 1), Zone { mm: 400, status: 5, sigma: 3, reflectance: 60, signal: 10000 });
        assert!(f.zone(1, 1).good() && !f.zone(0, 0).good());
        b[0] = 3;
        assert!(RangeFrame::parse(&b).is_none());
        assert!(RangeFrame::parse(&b[..100]).is_none());
    }
}
