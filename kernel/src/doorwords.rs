//! The install door on the glass (docs/FLASHER.md "The door on the glass"; the owner, 2026-12-06, watching the Pro's black panel thru a quarter of an hour of door stations: "would be nice to show the user something in all cases if the screen is under our control. Just makes me think the phone is off."): which line the kernel writes under its boot ring while the door is open, and the one it writes on the first boot after the install.
//! The line follows the door's events, each command as it arrives, never a timer: the door found open at boot, a partition read, the table read or carved, a store put, get or remove, a capsule sealed, the count the installer says.
//! No state of its own, no locks, no kernel types, so the host tests it as the kernel runs it (`rustc --edition 2024 --test kernel/src/doorwords.rs`); checklist.rs holds the screen and draws it.

/// Where the install stands, as the person reads it under the ring.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Station {
    /// The door open on a device with no vault yet (the first boot after the base flash).
    Installing,
    /// The calibration partitions read for the backup (Read [1], [2] by any name but the boot slots').
    Calibration,
    /// `boot_a` and `boot_b` read back.
    Slots,
    /// LU 0's GPT read (Read [3]), the carve checked and written (Write [4]).
    Room,
    /// The door open on a device whose vault opened with no `init` (the boot after the carve, the vault's genesis).
    Vault,
    /// The firmware pieces stored and read back (the store's `aoc.` keys).
    Firmware,
    /// The release's capsules stored, read back and sealed.
    Programs,
    /// `init` stored: the door shuts with it, and the installer restarts the device next.
    Installed,
    /// The first boot after the install (the mark `Installed` left in the report page), until the display server takes the panel.
    Starting,
}

/// The line for each station, in the person's words (the owner's, 2026-12-06).
pub const fn words(s: Station) -> &'static str {
    match s {
        Station::Installing => "ferros is installing; leave it plugged in",
        Station::Calibration => "copying your device's calibration",
        Station::Slots => "checking ferros on both boot slots",
        Station::Room => "making room for ferros",
        Station::Vault => "ferros's vault, started",
        Station::Firmware => "the firmware ferros takes from Google's image",
        Station::Programs => "storing ferros's programs",
        Station::Installed => "installed; restarting soon",
        Station::Starting => "starting ferros",
    }
}

/// Every station, in the order an install meets them: the table the host checks.
pub const ALL: [Station; 9] = [Station::Installing, Station::Calibration, Station::Slots, Station::Room, Station::Vault, Station::Firmware, Station::Programs, Station::Installed, Station::Starting];

/// What the door saw, by the command that just arrived.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event<'a> {
    /// The door found open at boot; `vault` when the kernel's vault opened (the boot after the carve).
    Open { vault: bool },
    /// A partition looked up or read thru the door (Read [1], [2]), by its GPT name.
    Partition(&'a [u8]),
    /// LU 0's GPT read (Read [3]) or a carve or an uncarve checked or written (Write [4]).
    Table,
    /// A store put under `key`: its whole value, or a part of it, `first` when it is the value's first part (or the whole).
    Put { key: &'a [u8], first: bool },
    /// A store get or remove under `key` (the read-backs, the stale pieces removed).
    Touch(&'a [u8]),
    /// A masked capsule sealed (Exec [5]).
    Seal,
    /// How many capsules the installer is about to store (Write [13]).
    Programs(u32),
}

/// The firmware's keys: the AoC's pieces and its registry scripts (`aoc.fw.0`.., `aoc.reg.0`..).
const FIRMWARE: &[u8] = b"aoc.";

/// The release's board values (docs/FLASHER.md "Board values"; ferros_kist::system `VALUE_SCOPES`, kept the same by hand since this file has no crate to read it from): stored between the firmware and the programs, they are neither, so their puts and read-backs leave the line where it stands and are never counted as programs.
const VALUES: [&[u8]; 1] = [b"cam."];

/// The kernel's own values a release carries by their whole names (ferros_kist::system `VALUE_NAMES`, kept the same by hand as `VALUES`): the time zones.
const NAMED: [&[u8]; 1] = [b"zones"];

fn value(key: &[u8]) -> bool {
    VALUES.iter().any(|p| key.starts_with(p)) || NAMED.contains(&key)
}

/// The key whose put shuts the door.
const INIT: &[u8] = b"init";

/// FNV-1a over a key: whether a put is the same capsule's again (a part after its first, a retry) or the next one, with no copy of the key kept.
/// WHY a hash and not the key: the key is the host's, any length; a 64-bit hash keeps no buffer of a guessed size, and two different capsule names hashing alike only miscounts a line of words.
fn fnv(key: &[u8]) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for &b in key {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01B3);
    }
    h
}

/// The line under the ring: the station, and while the programs are stored how many have arrived and of how many (0 while the installer has not said).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Screen {
    pub station: Station,
    /// Capsules whose put has arrived, each counted at its first part.
    pub stored: u32,
    /// The capsules the installer said it would store (Write [13]); 0 while it has not.
    pub total: u32,
    /// The last capsule's key, hashed (`fnv`), 0 before the first.
    last: u64,
}

impl Screen {
    pub const fn new(station: Station) -> Screen {
        Screen { station, stored: 0, total: 0, last: 0 }
    }

    /// The screen after `e`; true when its line changed (the drawing follows only then).
    /// `Installed` is the end: the door is shut once `init` is in, so nothing after it moves the line.
    pub fn event(&mut self, e: Event) -> bool {
        if self.station == Station::Installed {
            return false;
        }
        let was = *self;
        match e {
            Event::Open { vault } => self.station = if vault { Station::Vault } else { Station::Installing },
            Event::Partition(name) => self.station = if name == b"boot_a" || name == b"boot_b" { Station::Slots } else { Station::Calibration },
            Event::Table => self.station = Station::Room,
            Event::Put { key, first } => {
                if key == INIT {
                    self.station = Station::Installed;
                } else if key.starts_with(FIRMWARE) {
                    self.station = Station::Firmware;
                } else if !value(key) {
                    self.station = Station::Programs;
                    let h = fnv(key);
                    if first && h != self.last {
                        self.stored += 1;
                        self.last = h;
                    }
                }
            }
            Event::Touch(key) => {
                if key.starts_with(FIRMWARE) {
                    self.station = Station::Firmware;
                } else if key != INIT && !value(key) {
                    self.station = Station::Programs;
                }
            }
            Event::Seal => self.station = Station::Programs,
            Event::Programs(n) => {
                self.station = Station::Programs;
                self.total = n;
            }
        }
        *self != was
    }

    /// The line said: its words to `s`, and while the programs are stored ": " and the count to `n` (" of " and the total once the installer has said it), so the numbers are written in the device's base where it is drawn.
    pub fn say(&self, s: &mut impl FnMut(&str), n: &mut impl FnMut(u32)) {
        s(words(self.station));
        if self.station == Station::Programs && self.stored > 0 {
            s(": ");
            n(self.stored);
            if self.total > 0 {
                s(" of ");
                n(self.total);
            }
        }
    }
}

/// The store command (ferros.dev.store, service.rs `vault_job_start`) as an event, while the door is open: a put [key length u16 BE, bit 15 a part, bit 14 a scope's address][key][a part's offset u64 LE, more u8][bytes]; a get [key] (a first byte from G#F8 up is one of the bridge's own reads, none the installer's); a remove [key].
/// None for anything else (a listing, a scope's address, a request not as above).
/// The parameters are the host's (external input): every length is checked before it is used.
pub fn store_event(op: StoreOp, params: &[u8]) -> Option<Event<'_>> {
    match op {
        StoreOp::Write => {
            // WHY: the key's length is the command's first two bytes; a shorter command is no put.
            if params.len() < 2 {
                return None;
            }
            let k = u16::from_be_bytes([params[0], params[1]]);
            let (part, raw, klen) = (k & 1 << 15 != 0, k & 1 << 14 != 0, (k & 0x3FFF) as usize);
            // WHY: a key past the command's end is a request not as the store takes it; a scope's address (bit 14) is a kist's, never the installer's.
            if raw || params.len() < 2 + klen {
                return None;
            }
            let key = &params[2..2 + klen];
            let first = if part {
                // WHY: a part's offset follows its key; a part without one is not a put.
                if params.len() < 2 + klen + 8 {
                    return None;
                }
                let mut o = [0u8; 8];
                o.copy_from_slice(&params[2 + klen..2 + klen + 8]);
                u64::from_le_bytes(o) == 0
            } else {
                true
            };
            Some(Event::Put { key, first })
        }
        StoreOp::Read if !params.is_empty() && params[0] < 0xF8 => Some(Event::Touch(params)),
        StoreOp::Exec if !params.is_empty() => Some(Event::Touch(params)),
        _ => None,
    }
}

/// The store command's op, as ferros_cable's (Read, Write, Exec).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StoreOp {
    Read,
    Write,
    Exec,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The line as the host writes it, the numbers in decimal (the kernel writes them in the device's base).
    fn said(s: &Screen) -> String {
        let out = core::cell::RefCell::new(String::new());
        s.say(&mut |w: &str| out.borrow_mut().push_str(w), &mut |n: u32| out.borrow_mut().push_str(&n.to_string()));
        out.into_inner()
    }

    #[test]
    fn the_words_are_the_owners() {
        assert_eq!(words(Station::Installing), "ferros is installing; leave it plugged in");
        assert_eq!(words(Station::Calibration), "copying your device's calibration");
        assert_eq!(words(Station::Slots), "checking ferros on both boot slots");
        assert_eq!(words(Station::Room), "making room for ferros");
        assert_eq!(words(Station::Vault), "ferros's vault, started");
        assert_eq!(words(Station::Firmware), "the firmware ferros takes from Google's image");
        assert_eq!(words(Station::Programs), "storing ferros's programs");
        assert_eq!(words(Station::Installed), "installed; restarting soon");
        assert_eq!(words(Station::Starting), "starting ferros");
    }

    #[test]
    fn every_line_is_one_the_kernel_can_draw() {
        // The kernel's atlas holds printable ASCII (build.rs `text_atlas`): no character of the table may fall outside it, or it draws as `?`.
        for s in ALL {
            let w = words(s);
            assert!(!w.is_empty() && w.bytes().all(|b| (0x20..0x7F).contains(&b)), "{w:?}");
            // No em dash, no line return: one line of plain words (CLAUDE.md).
            assert!(!w.contains('\n'));
        }
        // Each station's words are its own.
        for (i, a) in ALL.iter().enumerate() {
            for b in &ALL[i + 1..] {
                assert_ne!(words(*a), words(*b));
            }
        }
    }

    #[test]
    fn a_whole_install_in_order() {
        // The first boot after the base flash: no partition, no vault.
        let mut s = Screen::new(Station::Installing);
        assert!(!s.event(Event::Open { vault: false }));
        assert_eq!(said(&s), "ferros is installing; leave it plugged in");
        // The backup: each calibration partition looked up, then read 256 blocks at a time; the line changes once.
        assert!(s.event(Event::Partition(b"persist")));
        assert!(!s.event(Event::Partition(b"persist")));
        assert!(!s.event(Event::Partition(b"efs")));
        assert_eq!(s.station, Station::Calibration);
        // Both slots read back.
        assert!(s.event(Event::Partition(b"boot_a")));
        assert!(!s.event(Event::Partition(b"boot_b")));
        assert_eq!(said(&s), "checking ferros on both boot slots");
        // The table read, the carve checked, then written.
        assert!(s.event(Event::Table));
        assert!(!s.event(Event::Table));
        assert_eq!(said(&s), "making room for ferros");
        // The restart: a new boot, a new screen, the vault made.
        let mut s = Screen::new(Station::Installing);
        assert!(s.event(Event::Open { vault: true }));
        assert_eq!(said(&s), "ferros's vault, started");
        // The firmware: pieces put, read back, stale ones removed.
        assert!(s.event(Event::Put { key: b"aoc.fw.0", first: true }));
        assert!(!s.event(Event::Touch(b"aoc.fw.0")));
        assert!(!s.event(Event::Put { key: b"aoc.reg.3", first: true }));
        assert!(!s.event(Event::Touch(b"aoc.fw.9")));
        assert_eq!(said(&s), "the firmware ferros takes from Google's image");
        // The release's board values: the line stays, and none is counted as a program.
        assert!(!s.event(Event::Touch(b"cam.tof.fw")));
        assert!(!s.event(Event::Put { key: b"cam.tof.fw", first: true }));
        assert!(!s.event(Event::Touch(b"cam.tof.fw")));
        assert_eq!(said(&s), "the firmware ferros takes from Google's image");
        // The capsules, the installer saying how many first.
        assert!(s.event(Event::Programs(3)));
        assert_eq!(said(&s), "storing ferros's programs");
        assert!(s.event(Event::Put { key: b"usb", first: true }));
        assert_eq!(said(&s), "storing ferros's programs: 1 of 3");
        // Its read-back and its seal leave the count alone.
        assert!(!s.event(Event::Touch(b"usb")));
        assert!(!s.event(Event::Seal));
        assert!(s.event(Event::Put { key: b"display", first: true }));
        assert_eq!(said(&s), "storing ferros's programs: 2 of 3");
        // init last: installed, and nothing after it moves the line (the door is shut).
        assert!(s.event(Event::Put { key: b"init", first: true }));
        assert_eq!(said(&s), "installed; restarting soon");
        assert!(!s.event(Event::Put { key: b"later", first: true }));
        assert!(!s.event(Event::Open { vault: false }));
        assert_eq!(s.station, Station::Installed);
    }

    #[test]
    fn the_count_so_far_when_the_installer_says_none() {
        let mut s = Screen::new(Station::Vault);
        assert!(s.event(Event::Put { key: b"usb", first: true }));
        assert_eq!(said(&s), "storing ferros's programs: 1");
        // A large value's later parts and a retry of the same capsule are the same program.
        assert!(!s.event(Event::Put { key: b"usb", first: false }));
        assert!(!s.event(Event::Put { key: b"usb", first: true }));
        // A later part arriving with no first (a put begun before this boot's screen) changes nothing.
        assert!(!s.event(Event::Put { key: b"gpu", first: false }));
        assert_eq!(s.stored, 1);
        assert!(s.event(Event::Put { key: b"gpu", first: true }));
        assert_eq!(said(&s), "storing ferros's programs: 2");
    }

    #[test]
    fn the_store_commands_as_events() {
        // A whole put: [len u16 BE][key][value].
        assert_eq!(store_event(StoreOp::Write, b"\x00\x03usbVALUE"), Some(Event::Put { key: b"usb", first: true }));
        // A part: bit 15, then the offset after the key.
        let mut p = vec![0x80, 4];
        p.extend_from_slice(b"init");
        p.extend_from_slice(&0u64.to_le_bytes());
        p.push(1);
        assert_eq!(store_event(StoreOp::Write, &p), Some(Event::Put { key: b"init", first: true }));
        let mut q = vec![0x80, 4];
        q.extend_from_slice(b"init");
        q.extend_from_slice(&(1u64 << 20).to_le_bytes());
        q.push(0);
        assert_eq!(store_event(StoreOp::Write, &q), Some(Event::Put { key: b"init", first: false }));
        // A part cut before its offset, a key past the end, a scope's address, nothing at all: none.
        assert_eq!(store_event(StoreOp::Write, b"\x80\x04init\x00"), None);
        assert_eq!(store_event(StoreOp::Write, b"\x00\x09usb"), None);
        assert_eq!(store_event(StoreOp::Write, b"\x40\x03usb"), None);
        assert_eq!(store_event(StoreOp::Write, b"\x00"), None);
        // A get and a remove by key; a listing and the bridge's own reads (G#F8 up) are not the installer's.
        assert_eq!(store_event(StoreOp::Read, b"aoc.fw.0"), Some(Event::Touch(b"aoc.fw.0")));
        assert_eq!(store_event(StoreOp::Exec, b"aoc.fw.7"), Some(Event::Touch(b"aoc.fw.7")));
        assert_eq!(store_event(StoreOp::Read, b""), None);
        assert_eq!(store_event(StoreOp::Read, b"\xFF\x00"), None);
        assert_eq!(store_event(StoreOp::Exec, b""), None);
    }
}
