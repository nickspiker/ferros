//! The contact events the `touch` endpoint serves, kept once for every reader: a ring of the latest records, each with its running number, and each reader's cursor (the next number it has not read) kept by the server beside it (main.rs `Readers`).
//! A reader reads from its own cursor, so what one reader takes never leaves another's view (2026-11-28, the Pro: the scribble pad held a CHANGES call behind Mahere and took every batch out of the one shared queue, and Mahere's polls found "0 contacts").
//! Nothing here calls the kernel, so it is host-tested as it stands: `rustc --edition 2024 --test payloads/touch/src/ring.rs -o <scratch>/ring && <scratch>/ring`.

/// How many records the ring keeps. A reader slower than the controller loses moves that a later record of the same contact supersedes, oldest first (`Ring::push`), and the oldest only when nothing else can go.
pub const KEPT: usize = 64;
/// The most records one reply carries (the panel's 16 contact slots: one reply holds every contact's latest place).
pub const SLOTS: usize = 16;
/// A contact record's bytes on the endpoint (ferros_sys `touch::REC`; this file names no kernel crate, so it is host-tested as it stands, and main.rs holds the two equal at build).
pub const REC: usize = 20;
/// An injector's record (op 3, ferros_inject `op::REC`): the same without the time, which the driver gives it as it lands.
pub const REC_IN: usize = 12;
/// The phases a record carries.
pub const MOVE: u8 = 1;

/// One contact, as the endpoint serves it.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Contact {
    pub id: u8,
    pub phase: u8,
    pub kind: u8,
    pub pressure: u8,
    pub x: u16,
    pub y: u16,
    pub major: u16,
    pub minor: u16,
    /// When the driver read the report this came in, in the timer's counts (ferros_sys `now`): main.rs `Table::record` sets it.
    pub at: u64,
}

impl Contact {
    pub fn write(&self, out: &mut [u8]) {
        out[0] = self.id;
        out[1] = self.phase;
        out[2] = self.kind;
        out[3] = self.pressure;
        out[4..6].copy_from_slice(&self.x.to_le_bytes());
        out[6..8].copy_from_slice(&self.y.to_le_bytes());
        out[8..10].copy_from_slice(&self.major.to_le_bytes());
        out[10..12].copy_from_slice(&self.minor.to_le_bytes());
        out[12..20].copy_from_slice(&self.at.to_le_bytes());
    }
}

/// The kept records, oldest first, `count` of them, each with its number (`nums`, rising, not always by one: `push` takes superseded moves out of the middle), and the number the next record gets (`next`).
pub struct Ring {
    recs: [Contact; KEPT],
    nums: [u64; KEPT],
    count: usize,
    next: u64,
}

impl Ring {
    pub const fn new() -> Ring {
        Ring { recs: [Contact { id: 0, phase: 0, kind: 0, pressure: 0, x: 0, y: 0, major: 0, minor: 0, at: 0 }; KEPT], nums: [0; KEPT], count: 0, next: 0 }
    }

    /// The number the next record gets: a reader whose cursor is here has read everything, and a reader first seen starts here (it does not replay what came before it).
    pub fn newest(&self) -> u64 {
        self.next
    }

    /// The oldest kept record's number (`newest` with none kept): a cursor below it has lost what lay between.
    pub fn base(&self) -> u64 {
        if self.count == 0 { self.next } else { self.nums[0] }
    }

    /// Whether a reader at `cursor` has anything to read.
    pub fn has_new(&self, cursor: u64) -> bool {
        cursor < self.next
    }

    /// One contact event. With the ring full, room is made: the oldest record if no reader still needs it (`keep`, the lowest cursor of the readers known), else a move that a later record of its contact supersedes (a later move, or its leave, which says where it left), oldest first, and only when every kept record is an enter, a leave or a contact's last move, the oldest.
    /// A later record of the same id is this contact's, or comes after this contact's leave (a slot is taken again only once it has left): either way the move is not the contact's last word.
    pub fn push(&mut self, c: Contact, keep: u64) {
        if self.count == KEPT {
            let gone = if self.nums[0] < keep { 0 } else { (0..KEPT).find(|&i| self.recs[i].phase == MOVE && self.recs[i + 1..].iter().any(|d| d.id == self.recs[i].id)).unwrap_or(0) };
            self.recs.copy_within(gone + 1.., gone);
            self.nums.copy_within(gone + 1.., gone);
            self.count -= 1;
        }
        self.recs[self.count] = c;
        self.nums[self.count] = self.next;
        self.count += 1;
        self.next += 1;
    }

    /// Op 0's reply for the reader at `cursor` into `out` (a count byte, then that many records, oldest first), the cursor moved past what it carries; its length.
    /// Everything from the cursor, or from the base for a reader behind it, up to `SLOTS` records. More waiting than a reply carries: the superseded moves among them go first, so the reply holds every enter and leave and each contact's latest place, not the oldest moves (the reader skips the moves it dropped).
    pub fn read(&self, cursor: &mut u64, out: &mut [u8]) -> usize {
        let from = self.nums[..self.count].iter().position(|&n| n >= *cursor).unwrap_or(self.count);
        let mut pick = [0u8; KEPT];
        let mut n = 0;
        for i in from..self.count {
            pick[n] = i as u8;
            n += 1;
        }
        let mut i = 0;
        while n > SLOTS && i < n {
            let c = self.recs[pick[i] as usize];
            if c.phase == MOVE && pick[i + 1..n].iter().any(|&j| self.recs[j as usize].id == c.id) {
                pick.copy_within(i + 1..n, i);
                n -= 1;
            } else {
                i += 1;
            }
        }
        let k = n.min(SLOTS);
        out[0] = k as u8;
        for (j, &at) in pick[..k].iter().enumerate() {
            self.recs[at as usize].write(&mut out[1 + j * REC..1 + (j + 1) * REC]);
        }
        *cursor = if k == n { self.next } else { self.nums[pick[k - 1] as usize] + 1 };
        1 + k * REC
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: u8, phase: u8, x: u16) -> Contact {
        Contact { id, phase, kind: 1, pressure: 64, x, y: x, major: 0, minor: 0, at: (x as u64) << 32 }
    }

    /// The records a reply carries, decoded back.
    fn decode(out: &[u8], len: usize) -> Vec<Contact> {
        assert_eq!(len, 1 + out[0] as usize * REC);
        (0..out[0] as usize)
            .map(|j| {
                let r = &out[1 + j * REC..1 + (j + 1) * REC];
                let w = |at: usize| u16::from_le_bytes([r[at], r[at + 1]]);
                Contact { id: r[0], phase: r[1], kind: r[2], pressure: r[3], x: w(4), y: w(6), major: w(8), minor: w(10), at: u64::from_le_bytes(r[12..20].try_into().unwrap()) }
            })
            .collect()
    }

    /// Two readers, one holding (answered as each event lands) and one polling (every fifth event, a few records at a time): both see every event, in order, and neither's reading takes anything from the other (the Pro, 2026-11-28).
    #[test]
    fn two_readers_both_see_every_event() {
        let mut ring = Ring::new();
        let mut held = ring.newest();
        let mut polled = ring.newest();
        let (mut seen_held, mut seen_polled, mut sent) = (Vec::new(), Vec::new(), Vec::new());
        let mut out = [0u8; 1 + REC * SLOTS];
        for e in 0..200u16 {
            let c = rec((e % 3) as u8, if e % 7 == 0 { 0 } else if e % 7 == 6 { 2 } else { 1 }, e);
            sent.push(c);
            ring.push(c, held.min(polled));
            if ring.has_new(held) {
                let len = ring.read(&mut held, &mut out);
                seen_held.extend(decode(&out, len));
            }
            if e % 5 == 4 {
                let len = ring.read(&mut polled, &mut out);
                seen_polled.extend(decode(&out, len));
            }
        }
        let len = ring.read(&mut polled, &mut out);
        seen_polled.extend(decode(&out, len));
        assert_eq!(seen_held, sent);
        assert_eq!(seen_polled, sent);
        assert!(!ring.has_new(held) && !ring.has_new(polled));
    }

    /// A reader first seen starts at the newest record and replays nothing from before it.
    #[test]
    fn a_new_reader_starts_at_the_newest() {
        let mut ring = Ring::new();
        for e in 0..10 {
            ring.push(rec(0, 1, e), 0);
        }
        let mut cursor = ring.newest();
        assert!(!ring.has_new(cursor));
        ring.push(rec(0, 2, 10), cursor);
        let mut out = [0u8; 1 + REC * SLOTS];
        let len = ring.read(&mut cursor, &mut out);
        assert_eq!(decode(&out, len), vec![rec(0, 2, 10)]);
    }

    /// A reader that falls far behind (the ring full twice over) keeps every enter and leave and each contact's latest move, and loses only superseded moves, as the one shared queue did (2026-11-12, "it ONLY sees one finger").
    #[test]
    fn a_slow_reader_keeps_every_enter_and_leave() {
        let mut ring = Ring::new();
        let mut slow = ring.newest();
        ring.push(rec(0, 0, 0), slow);
        ring.push(rec(1, 0, 0), slow);
        for e in 1..200 {
            ring.push(rec((e % 2) as u8, 1, e), slow);
        }
        ring.push(rec(1, 2, 200), slow);
        let mut out = [0u8; 1 + REC * SLOTS];
        let len = ring.read(&mut slow, &mut out);
        let got = decode(&out, len);
        assert_eq!(got.len(), SLOTS);
        assert_eq!(&got[..2], &[rec(0, 0, 0), rec(1, 0, 0)]);
        assert!(got.contains(&rec(0, 1, 198)));
        assert_eq!(got[SLOTS - 1], rec(1, 2, 200));
        assert!(got.windows(2).all(|w| w[0].x <= w[1].x));
        assert!(!ring.has_new(slow));
    }

    /// More waiting than one reply carries, none of it superseded: the oldest `SLOTS` first, the rest at the next read.
    #[test]
    fn a_long_backlog_comes_in_order_across_replies() {
        let mut ring = Ring::new();
        let mut cursor = ring.newest();
        let mut sent = Vec::new();
        for id in 0..10u8 {
            for phase in [0, 2] {
                let c = rec(id, phase, id as u16);
                sent.push(c);
                ring.push(c, cursor);
            }
        }
        let mut out = [0u8; 1 + REC * SLOTS];
        let mut got = Vec::new();
        while ring.has_new(cursor) {
            let len = ring.read(&mut cursor, &mut out);
            got.extend(decode(&out, len));
        }
        assert_eq!(got, sent);
    }
}
