//! The whole run's bar (the owner, 2026-12-06: "a reliable full progress bar for the entire process and another for the individual element").
//! Each station of the road has a weight, its seconds as measured on this computer's runs (`SECONDS`), and the bar stands at the weights of the stations done plus the current station's weight times its own progress, over the sum of the road's weights.
//! A station's own progress counts the units its elements move (bytes, or pieces), so a station that sends several partitions fills once across all of them, not once a partition.
//! Google's image weighs its size over the line's rate, measured as the download runs (a rate is a measurement, not a timer), plus its size over the check's rate; a file already on this computer weighs only its check.
//! The bar never moves backward: a weight that grows (a slower line than measured) holds it where it stands until the run catches up.
//! Nothing here reads the clock but the download's rate, and only when a progress word arrives.

use std::time::Instant;

use ferros_flash::install::Resume;

use crate::run::{DOWNLOADING, Station};

/// The install road's stations in their order (run.rs `erase_and_install`, then `thru_door`); a resume runs the same ones from where the door stands, Google's image fetched after the door is asked.
const INSTALL: [Station; 12] = [
    Station::Fetch,
    Station::Base,
    Station::Ferros,
    Station::WaitFerros,
    Station::Ask,
    Station::Backup,
    Station::Slots,
    Station::Carve,
    Station::WaitVault,
    Station::Firmware,
    Station::Capsules,
    Station::Status,
];

/// The update road's stations (run.rs `update`).
const UPDATE: [Station; 2] = [Station::Image, Station::Hand];

/// Each station's seconds and the units its elements move, measured on this box: the owner's runs of 2026-12-05 and 2026-12-06 (~/.local/share/ferros-flash/runs/<id>.log.vsf, read with `ferros-flash log show`; a `step` record's Eagle time is its station's start, the next `step` its end), the Pro on the motherboard's USB-C root port at full speed (docs/USB.md "Port classes and the full-speed fallback").
/// Fetch's seconds are not used (its weight is the base's size over the measured rates, `DOWNLOAD_RATE` and `CHECK_RATE`); they are here for the median.
/// None: no run has measured it yet, and it weighs the median of the measured ones (`median`).
const SECONDS: [(Station, Option<f32>, u64); 16] = [
    // 23b16eedc3895593 (2026-12-05): A#425.2 s, the download from Google and its check.
    (Station::Fetch, Some(425.2), 0),
    // 23b1aa8c18525119 A#12.3 s, 23b1b7f924773b76 A#11.6 s; both with the bootloader and radio already current (the two bundles and their restarts not measured).
    // The units: 23b1b7f9's flashes, A#160454720 bytes of partitions and A#838877184 of vendor in super.
    (Station::Base, Some(12.), 999_331_904),
    // 23b1aa8c A#76.0 s, 23b1b7f9 A#8.3 s: the release's boot image fetched from get.ferros.org each time (the line's own speed that moment), then the key and both slots, A#134218760 bytes.
    (Station::Ferros, Some(42.1), 134_218_760),
    // 23b1b7f9 A#32.9 s (23b1aa8c's device never came back: the full-speed fallback was not in yet).
    (Station::WaitFerros, Some(32.9), 0),
    // 23b1b7f9: under a millisecond.
    (Station::Ask, Some(0.), 0),
    // 23b1b7f9 A#560.1 s: the Pro's twelve partitions, A#409706496 bytes, at full speed.
    (Station::Backup, Some(560.1), 409_706_496),
    // 23b1b7f9 A#181.9 s: boot_a and boot_b read back, A#134217728 bytes.
    (Station::Slots, Some(181.9), 134_217_728),
    // 23b1b7f9 A#4.8 s, the fresh regions zeroed in A#3132 ms of it.
    (Station::Carve, Some(4.8), 0),
    // 23b1b7f9 A#64.8 s: the restart, the vault made, ferros on USB again.
    (Station::WaitVault, Some(64.8), 0),
    // 23b1b7f9 A#92.2 s: vendor read out of Google's image (A#3.4 s), then aoc.bin, A#7 board scripts and A#8 calibration files stored and read back.
    (Station::Firmware, Some(92.2), 0),
    // 23b1b7f9 A#58.3 s: A#20 capsules stored in A#57.1 s, then init refused by the device (the run stopped there), so the full station is a little longer.
    (Station::Capsules, Some(58.3), 0),
    // Not measured yet (no run has reached them): the median.
    (Station::Status, None, 0),
    (Station::Image, None, 0),
    (Station::Hand, None, 0),
    // The lock's stations run on the lock screen, under no bar.
    (Station::ToBootloader, None, 0),
    (Station::Confirm, None, 0),
];

/// The line's rate before the download has said its own: 23b16eedc3895593's A#3790300209 bytes in A#411.0 s (its A#425.2 s less the check's median).
const DOWNLOAD_RATE: f32 = 9_222_141.;
/// The SHA-256 check of Google's image on this computer: the same A#3790300209 bytes in A#14.2 s, the median of the four checks of the kept file (A#14.1, A#14.3, A#11.6, A#15.6 s; 23b1a538, 23b1a7ff, 23b1aa8c, 23b1b7f9).
const CHECK_RATE: f32 = 266_922_550.;
/// The image's size before the window knows the board: the Pro's, the one measured.
const SIZE: u64 = 3_790_300_209;
/// How many seconds of the measured rate the live one is weighed against: the download's first seconds lean on the measurement, and after a few the line's own rate leads (a blend, so the weight moves smoothly).
const PRIOR: f32 = (1 << 2) as f32;

/// The median of the measured stations' seconds (A#58.3 s on the table above), for the ones no run has measured.
fn median() -> f32 {
    let mut v: Vec<f32> = SECONDS.iter().filter_map(|(_, s, _)| *s).collect();
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) * 0.5 }
}

fn bit(s: Station) -> u32 {
    1 << s as u32
}

pub struct Whole {
    road: &'static [Station],
    /// The stations done, a bit each (`bit`).
    done: u32,
    cur: Option<Station>,
    /// Inside the current station: the units of the elements it has finished, and the element moving (its words, how far, of how much).
    finished: u64,
    what: String,
    at: u64,
    of: u64,
    /// Google's image: its size, and whether it is on this computer already (then there is no download, only the check).
    size: u64,
    kept: bool,
    /// The download's start as measured (when the first progress came, and the bytes already kept then), and the line's rate.
    began: Option<(Instant, u64)>,
    rate: f32,
    /// The median, worked out once.
    median: f32,
    /// The bar's target, 0 to 1.
    pub target: f32,
}

impl Whole {
    fn of(road: &'static [Station]) -> Whole {
        Whole { road, done: 0, cur: None, finished: 0, what: String::new(), at: 0, of: 0, size: SIZE, kept: false, began: None, rate: DOWNLOAD_RATE, median: median(), target: 0. }
    }

    pub fn install() -> Whole {
        Whole::of(&INSTALL)
    }

    pub fn update() -> Whole {
        Whole::of(&UPDATE)
    }

    pub fn is_install(&self) -> bool {
        self.road.len() == INSTALL.len()
    }

    /// Google's image for the board as known: its size from the release, and whether a whole copy is on this computer already.
    pub fn base(&mut self, size: u64, kept: bool) {
        self.size = size;
        self.kept = kept;
        self.aim();
    }

    /// The station's weight in seconds.
    fn weight(&self, s: Station) -> f32 {
        if s == Station::Fetch {
            return self.download() + self.size as f32 / CHECK_RATE;
        }
        let (_, secs, _) = SECONDS.iter().find(|(x, _, _)| *x == s).expect("every station has a row");
        secs.unwrap_or(self.median)
    }

    fn download(&self) -> f32 {
        if self.kept { 0. } else { self.size as f32 / self.rate }
    }

    /// The current station's seconds done.
    fn inside(&self) -> f32 {
        let Some(s) = self.cur else { return 0. };
        if s == Station::Fetch {
            // WHY: `of` is zero before the first progress word and for an empty file. PROOF: `at` and `of` start at zero (`step`), and the library reports the image's size as the total.
            if self.of == 0 {
                return 0.;
            }
            let p = self.at as f32 / self.of as f32;
            return if self.what == DOWNLOADING { p * self.download() } else { self.download() + p * self.size as f32 / CHECK_RATE };
        }
        let (_, _, units) = SECONDS.iter().find(|(x, _, _)| *x == s).expect("every station has a row");
        // WHY: a station can move more than its measured units (a board with larger partitions than the Pro's); its whole is then at least what it has shown, so its progress never passes one and the bar never runs into the next station's share. PROOF: `finished + of` is every unit the station has named so far.
        let whole = (*units).max(self.finished + self.of);
        // WHY: a station with no measured units and no element yet has no whole to divide by. PROOF: `units` is zero in the table for the stations that report no progress, and `finished`, `of` start at zero.
        if whole == 0 {
            return 0.;
        }
        self.weight(s) * (self.finished + self.at) as f32 / whole as f32
    }

    /// The bar's target from the stations done and the current one's progress, never below where it stood.
    fn aim(&mut self) {
        let total: f32 = self.road.iter().map(|&s| self.weight(s)).sum();
        let done: f32 = self.road.iter().filter(|&&s| self.done & bit(s) != 0).map(|&s| self.weight(s)).sum();
        // The total is never zero: every road has a station of positive weight (the install's Base, A#12 s; the update's, the median).
        let at = (done + self.inside()) / total;
        // WHY: the owner's rule, the run's bar never moves backward; a weight that grows (the line slower than measured, a download the window thought kept) would lower the fraction. PROOF: `at` falls whenever `total` grows faster than `done + inside`.
        self.target = self.target.max(at);
    }

    /// A station begins: the one before it is done.
    pub fn step(&mut self, s: Station) {
        if !self.road.contains(&s) {
            return;
        }
        if let Some(c) = self.cur.filter(|&c| c != s) {
            self.done |= bit(c);
        }
        self.cur = Some(s);
        self.finished = 0;
        self.what.clear();
        self.at = 0;
        self.of = 0;
        self.aim();
    }

    /// A progress word from the library: an element named before is the station's next once its words change.
    pub fn progress(&mut self, what: &str, done: u64, total: u64) {
        if self.what != what {
            if !self.what.is_empty() {
                self.finished += self.of;
            }
            self.what = what.to_string();
        }
        self.at = done;
        self.of = total;
        if self.cur == Some(Station::Fetch) && what == DOWNLOADING {
            // A download means the copy on this computer was not whole after all.
            self.kept = false;
            match self.began {
                // WHY: the download can begin again from its first byte (factory.rs `fetch`: a server that ignores the range sends the whole file), and the bytes since the start would wrap. PROOF: `done` then falls below the bytes the start was measured at; the rate is measured again from there.
                Some((t0, d0)) if done >= d0 => {
                    // The line's rate: the bytes since the start over the seconds since, blended with the measured rate as `PRIOR` seconds of it.
                    let secs = t0.elapsed().as_secs_f32();
                    self.rate = (DOWNLOAD_RATE * PRIOR + (done - d0) as f32) / (PRIOR + secs);
                }
                _ => self.began = Some((Instant::now(), done)),
            }
        }
        self.aim();
    }

    /// The door's state on a resume (install.rs `resume`): the stations before it are done.
    pub fn resume(&mut self, at: &Resume) {
        let mut before = bit(Station::Base) | bit(Station::Ferros) | bit(Station::WaitFerros) | bit(Station::Ask);
        match at {
            Resume::Backup | Resume::NoVault => {}
            Resume::Firmware => before |= bit(Station::Backup) | bit(Station::Slots) | bit(Station::Carve) | bit(Station::WaitVault),
            Resume::Installed => before = u32::MAX,
        }
        self.done |= before;
        self.aim();
    }

    /// Everything on the road is done.
    pub fn all_done(&mut self) {
        self.done = u32::MAX;
        self.cur = None;
        self.target = 1.;
    }
}
