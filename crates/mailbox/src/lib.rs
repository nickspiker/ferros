//! Mailboxes (docs/KERNEL.md "Mailboxes"; owner, 2026-11-19: "the driver for GPS should have a capability based public read only mailbox so you could have an unlimited number of items accessing it. same with accelerometer, mic, etc.").
//!
//! A mailbox is one frame of the kernel's pool (2 MiB) mapped twice: read-write at the writer's window, read-only at the readers' window.
//! One process writes it, the driver that holds its `<name>-mailbox` region.
//! Any number of processes read it, each holding a capability for its `<name>-view` region, granted at spawn or opened with a proof (`ferros_sys::mailbox`).
//! The writer never learns how many read: it publishes under a seqlock and wakes the sequence word's waiters with one call, and the kernel wakes every thread of every process waiting on it.
//! A reader that catches a publish half done sees the sequence move and reads again.
//!
//! The header, eight words:
//! - word 0, `SEQ`: the sequence, even while the words are whole and odd while a publish is under way, bit 63 (`DEAD`) set by the kernel when the writer's process has ended.
//!   Readers wait on this word (SYS_WAIT), the writer's wake (SYS_WAKE) ends every wait on it.
//! - word 1, `KIND`: the payload's layout, the writer's tag (`gps::KIND`, `motion::KIND`, `thermo::KIND`, `light::KIND`, `mic::KIND`), so a reader never takes one layout for another.
//! - word 2, `LEN`: how many payload words the writer published.
//! - word 3, `AT`: the counter (CNTVCT) at the publish, so a reader measures how late it woke.
//! - words 4 to 7: not yet used, zero.
//! - the payload from word 8.
//!
//! Every word is touched only as an atomic, so a reader racing a publish reads stale or new words, never undefined behaviour, and the sequence says which (Boehm, "Can seqlocks get along with programming language memory models?", 2012: the writer's release fence after the odd store, the reader's acquire fence before its second load).
//! Readers only load: the readers' window is read-only, and a store or an atomic read-modify-write there faults.
//!
//! No VSF here: a mailbox is memory two processes share for the boot, never stored or sent, as the sensors' block is; a value that is kept goes thru the vault as a VSF document (ferros_kept).

#![no_std]

use core::sync::atomic::{fence, AtomicU64, Ordering};

/// A mailbox's bytes: one frame of the pool.
pub const BYTES: usize = 1 << 21;
/// A mailbox's words.
pub const WORDS: usize = BYTES >> 3;
/// The header's words.
pub const HEADER: usize = 1 << 3;
/// The most payload words a mailbox holds.
pub const PAYLOAD_MAX: usize = WORDS - HEADER;

/// The sequence word.
pub const SEQ: usize = 0;
/// The payload's layout.
pub const KIND: usize = 1;
/// The payload words published.
pub const LEN: usize = 2;
/// The counter at the publish.
pub const AT: usize = 3;
/// The sequence's bit set by the kernel when the writer's process has ended: no writer, and the payload zeroed.
pub const DEAD: u64 = 1 << 63;

/// The mailboxes, by number: the kernel's regions are `<name>-mailbox` (the writer's) and `<name>-view` (a reader's) for each, in this order.
pub const NAMES: [&str; 7] = ["gps", "motion", "mic", "test", "frame", "thermo", "light"];
/// The GPS driver's: its fix and its tracks, the predicted birds among them (`gps`).
pub const GPS: usize = 0;
/// The sensors process's: gravity, the magnetometers and the accelerometer (`motion`).
pub const MOTION: usize = 1;
/// The microphones', once the audio service captures (docs/KERNEL.md "Mailboxes": planned, no writer yet).
pub const MIC: usize = 2;
/// A test writer's (payloads/mbtest): the readers' measure without a radio.
pub const TEST: usize = 3;
/// The kernel's own, for anyone (2026-11-20, docs/GPU-KISTS.md "The display's frames"; Lumis: "a display frame event, so a kernel runs once per display frame"): published at every frame the display starts on the glass (`frame`).
pub const FRAME: usize = 4;
/// The sensors process's IR thermometer (2026-11-20, docs/SENSORS.md "The thermo mailbox"): the MLX90632's object and sensor temperatures, both ranges (`thermo`).
pub const THERMO: usize = 5;
/// The sensors process's light sensors (2026-12-03, docs/SENSORS.md "The light mailbox"): the TMD3719's light, raw light, fusion info and proximity, and the VD6282's spectral counts, every float as the AoC sends it, for calibration (`light`).
pub const LIGHT: usize = 6;
/// The writers' regions, by number.
pub const BOX_NAMES: [&str; 7] = ["gps-mailbox", "motion-mailbox", "mic-mailbox", "test-mailbox", "frame-mailbox", "thermo-mailbox", "light-mailbox"];
/// The readers' regions, by number.
pub const VIEW_NAMES: [&str; 7] = ["gps-view", "motion-view", "mic-view", "test-view", "frame-view", "thermo-view", "light-view"];

/// One publish under way: the sequence made odd at `begin`, the words written with `put`, the sequence even and two on at `finish`.
/// For a payload built in place (a ring's new samples); `publish` is the whole of it for a payload in hand.
pub struct Publish<'a> {
    words: &'a [AtomicU64],
    seq: u64,
}

impl<'a> Publish<'a> {
    /// Begin a publish into the writer's `words` (the whole mailbox, header first).
    /// The sequence the kernel left (`DEAD`, the last writer's end) is taken without its dead bit, and an odd one (a writer that never finished) rounded up, so a new writer counts on from it and never reuses a value a reader may be waiting on.
    pub fn begin(words: &'a [AtomicU64]) -> Publish<'a> {
        let s = words[SEQ].load(Ordering::Relaxed) & !DEAD;
        let seq = (s + 1) & !1;
        words[SEQ].store(seq + 1, Ordering::Relaxed);
        // The odd sequence is seen before any payload word changes (Boehm's writer).
        fence(Ordering::Release);
        Publish { words, seq }
    }
    /// Payload word `i`.
    pub fn put(&self, i: usize, v: u64) {
        self.words[HEADER + i].store(v, Ordering::Relaxed);
    }
    /// The header's layout, length and time, then the sequence even: the publish is whole. The new sequence, which the caller wakes the readers on.
    pub fn finish(self, kind: u64, len: usize, at: u64) -> u64 {
        self.words[KIND].store(kind, Ordering::Relaxed);
        self.words[LEN].store(len as u64, Ordering::Relaxed);
        self.words[AT].store(at, Ordering::Relaxed);
        self.words[SEQ].store(self.seq + 2, Ordering::Release);
        self.seq + 2
    }
}

/// Publish `payload` whole into the writer's `words`, tagged `kind`, stamped `at`: the new sequence.
pub fn publish(words: &[AtomicU64], kind: u64, at: u64, payload: &[u64]) -> u64 {
    let p = Publish::begin(words);
    for (i, &v) in payload.iter().enumerate() {
        p.put(i, v);
    }
    p.finish(kind, payload.len(), at)
}

/// What one look at a mailbox found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Got {
    /// A whole publish: its sequence, layout, the payload words it had (`len`, of which the reader's buffer took what fits) and its time.
    Fresh { seq: u64, kind: u64, len: usize, at: u64 },
    /// No writer: its process ended (`DEAD`) and the kernel zeroed the payload. A new writer's first publish moves the sequence on.
    Dead { seq: u64 },
    /// Nothing published yet since the mailbox was made.
    Never,
    /// A publish under way (the sequence odd: wait on it, the writer's wake ends the wait) or one that landed while the words were read (the sequence even and moved: read again at once).
    Busy { seq: u64 },
}

/// Read a mailbox's payload into `out` (as many words as fit) from the readers' `words` (the whole mailbox, header first), once.
/// `Fresh` only when the sequence was even and the same before and after the copy: the words are one publish's.
pub fn try_read(words: &[AtomicU64], out: &mut [u64]) -> Got {
    try_read_by(|i| words[i].load(Ordering::Relaxed), out)
}

/// `try_read` with each word loaded by `load` (word `i` of the mailbox, header first, a single-copy-atomic aligned load), for a reader that reaches the view only thru its handle (masked code: ferros_sys::mailbox `View`). The fences are this function's, so the seqlock is the one `try_read` runs.
pub fn try_read_by(load: impl Fn(usize) -> u64, out: &mut [u64]) -> Got {
    let s0 = load(SEQ);
    // The sequence is seen before any payload word is read (the acquire of Boehm's first load).
    fence(Ordering::Acquire);
    if s0 & 1 != 0 {
        return Got::Busy { seq: s0 };
    }
    if s0 & DEAD != 0 {
        return Got::Dead { seq: s0 };
    }
    if s0 == 0 {
        return Got::Never;
    }
    let kind = load(KIND);
    let len = load(LEN) as usize;
    let at = load(AT);
    // WHY the min: `len` is the writer's word, read under no lock; the copy stays inside the reader's buffer and the mailbox whatever it says (a torn `len` is caught by the sequence below).
    let n = len.min(out.len()).min(PAYLOAD_MAX);
    for (i, o) in out[..n].iter_mut().enumerate() {
        *o = load(HEADER + i);
    }
    // The copy's loads are done before the sequence is read again (Boehm's reader).
    fence(Ordering::Acquire);
    let s1 = load(SEQ);
    if s1 != s0 {
        return Got::Busy { seq: s1 };
    }
    Got::Fresh { seq: s0, kind, len, at }
}

/// The kernel's end of a writer: the sequence odd and dead, the first `len` payload words zeroed, then even and dead, so no reader ever reads a dead writer's words as a publish and none keeps reading a place or a voice after its driver has gone.
/// Called with every thread of the writer's process gone (its arc is freed next), so nothing of it writes after this.
/// The new sequence.
pub fn kill(words: &[AtomicU64]) -> u64 {
    let s = words[SEQ].load(Ordering::Relaxed) & !DEAD;
    let seq = (s + 1) & !1;
    words[SEQ].store((seq + 1) | DEAD, Ordering::Relaxed);
    fence(Ordering::Release);
    // WHY the min: `len` is the dead writer's word; the zeroing stays inside the mailbox whatever it says.
    let n = (words[LEN].load(Ordering::Relaxed) as usize).min(PAYLOAD_MAX);
    for w in &words[HEADER..HEADER + n] {
        w.store(0, Ordering::Relaxed);
    }
    words[LEN].store(0, Ordering::Relaxed);
    words[SEQ].store((seq + 2) | DEAD, Ordering::Release);
    (seq + 2) | DEAD
}

/// The microphones' mailbox (payloads/audio, docs/AUDIO.md "The mic right"; 2026-11-26): the capture as a ring of its last `RING_FRAMES` frames, each frame at its position (frames since the capture began), so a reader late by some periods catches up by position and loses samples only past a ring behind (the Photon session's ask: a single period a publish clicks).
/// A reader holds `mic-view` only thru the mic right (the kernel's proof), and holding it is what lights the microphones' privacy indicator.
/// One sample a word (an i32 in the low half, full scale whatever the capture's width), so the writer stores words and never reads its own back.
pub mod mic {
    use super::{fence, Ordering, Publish, DEAD, HEADER, KIND as KIND_WORD, LEN, PAYLOAD_MAX, SEQ};

    /// The layout's tag: "MIC" and its version, 0.
    pub const KIND: u64 = 0x4D49_4300_0000_0000;
    /// The ring's frames: 2^12, 85 ms at 48 kHz.
    pub const RING_LOG: u32 = 12;
    pub const RING_FRAMES: usize = 1 << RING_LOG;
    /// The most channels a frame holds: the Pro's normal record path has three microphones, the MMAP and raw paths one.
    pub const CHANNELS_MAX: usize = 1 << 2;
    /// Payload word 0: the position after the newest frame (frames written since the capture began).
    pub const POS: usize = 0;
    /// Word 1: the rate in Hz (bits 0-31) | the channels a frame (bits 32-39).
    pub const FORMAT: usize = 1;
    /// Words 2 and 3: the anchor, a frame's position and the counter (CNTVCT) when the writer took it in, so a reader turns a position into a time.
    pub const ANCHOR_POS: usize = 2;
    pub const ANCHOR_AT: usize = 3;
    /// Word 4: frames the AoC wrote over before the writer read them, so far.
    pub const OVERRUN: usize = 4;
    /// The ring's first word: frame f's channel c at word `RING + (f mod RING_FRAMES) * CHANNELS_MAX + c`.
    pub const RING: usize = 8;
    /// The payload's words.
    pub const WORDS: usize = RING + RING_FRAMES * CHANNELS_MAX;
    const _: () = assert!(WORDS <= PAYLOAD_MAX);

    /// The ring's word for frame `f`'s channel `c`.
    pub fn slot(f: u64, c: usize) -> usize {
        RING + (f as usize & (RING_FRAMES - 1)) * CHANNELS_MAX + c
    }

    /// The writer: frame `f`'s channel `c` (under `CHANNELS_MAX`) into the ring, inside a publish begun with `Publish::begin`.
    pub fn put(p: &Publish, f: u64, c: usize, x: i32) {
        p.put(slot(f, c), x as u32 as u64);
    }

    /// The format and the anchor as one publish ends them.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct Head {
        pub pos: u64,
        pub rate: u32,
        pub channels: u8,
        pub anchor_pos: u64,
        pub anchor_at: u64,
        pub overrun: u64,
    }

    /// The writer: the publish ended with the header's words, the frames before `h.pos` whole; the new sequence, which the caller wakes the readers on.
    pub fn finish(p: Publish, h: &Head, at: u64) -> u64 {
        p.put(POS, h.pos);
        p.put(FORMAT, h.rate as u64 | (h.channels as u64) << 32);
        p.put(ANCHOR_POS, h.anchor_pos);
        p.put(ANCHOR_AT, h.anchor_at);
        p.put(OVERRUN, h.overrun);
        p.finish(KIND, WORDS, at)
    }

    /// What one look at the ring found.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum Read {
        /// Frames copied: from `start` (the position asked, or the oldest still in the ring when that had fallen out of it, `start` less the asked being the frames lost), `frames` of them, `head.channels` samples each; the newest is `head.pos`.
        Frames { head: Head, start: u64, frames: usize },
        /// No writer: the process ended and the kernel zeroed the payload.
        Dead,
        /// Nothing published yet.
        Never,
        /// A publish under way, or one that landed during the copy: wait on the sequence word (`seq`) and look again.
        Busy { seq: u64 },
        /// A payload of another layout.
        Other,
    }

    /// Copy the frames from position `from` up to the newest into `out` (interleaved, `channels` samples a frame, as many whole frames as fit), once, each word loaded by `load` (word `i` of the mailbox, header first, as `try_read_by`), under the mailbox's seqlock: `Frames` only when the sequence was even and the same before and after.
    pub fn read_by(load: impl Fn(usize) -> u64, from: u64, out: &mut [i32]) -> Read {
        let s0 = load(SEQ);
        // The sequence is seen before any payload word is read (the acquire of Boehm's first load).
        fence(Ordering::Acquire);
        if s0 & 1 != 0 {
            return Read::Busy { seq: s0 };
        }
        if s0 & DEAD != 0 {
            return Read::Dead;
        }
        if s0 == 0 {
            return Read::Never;
        }
        if load(KIND_WORD) != KIND || load(LEN) as usize != WORDS {
            return Read::Other;
        }
        let p = |i: usize| load(HEADER + i);
        let format = p(FORMAT);
        // WHY the min: the channels are the writer's word, read under no lock; the copy's stride stays inside a frame's slots whatever it says (a torn word is caught by the sequence below).
        let channels = ((format >> 32) as u8).min(CHANNELS_MAX as u8);
        let head = Head { pos: p(POS), rate: format as u32, channels, anchor_pos: p(ANCHOR_POS), anchor_at: p(ANCHOR_AT), overrun: p(OVERRUN) };
        // WHY the saturating subtract: positions count from zero at the capture's start, and until a ring's frames are in the oldest frame held is frame 0.
        // PROOF: `head.pos - RING_FRAMES` with fewer frames written than a ring underflows a u64 and would name a frame beyond every frame ever written.
        let oldest = head.pos.saturating_sub(RING_FRAMES as u64);
        // A position past the newest is a reader ahead of a writer that started again (its count from zero): taken from the oldest the ring holds.
        let start = if from < oldest || from > head.pos { oldest } else { from };
        // WHY the guard: a capture of no channels has no frames to copy; channels comes off the writer's word.
        let fit = if channels == 0 { 0 } else { out.len() / channels as usize };
        // WHY the min: `out` is the caller's buffer; whole frames only, as many as fit, and the next read starts where this one stopped.
        let frames = ((head.pos - start) as usize).min(fit);
        for f in 0..frames {
            for c in 0..channels as usize {
                out[f * channels as usize + c] = p(slot(start + f as u64, c)) as u32 as i32;
            }
        }
        // The copy's loads are done before the sequence is read again (Boehm's reader).
        fence(Ordering::Acquire);
        let s1 = load(SEQ);
        if s1 != s0 {
            return Read::Busy { seq: s1 };
        }
        Read::Frames { head, start, frames }
    }
}

/// The GPS driver's mailbox (payloads/gps; docs/GPS.md "The mailbox"): the latest fix, what the chip has sent, and the tracks (every signal of the latest fix message, then each predicted bird no heard signal stands for), published whenever any of them moves.
/// The position is the person's: a reader holds `gps-view` only thru the GPS right (the kernel's proof), and the kernel zeroes it when the driver ends.
pub mod gps {
    /// The layout's tag: "GPSMBOX" and its version, 0.
    pub const KIND: u64 = 0x4750_534D_424F_5800;
    /// The most tracks: the kernel's TRACKS for a link (ferros_sys `TRACKS_MAX`).
    pub const TRACKS: usize = 1 << 6;
    /// Word 0: bit 0 a fix, bit 1 the fix carried a track (heading), bits 8 to 15 the kinds of frame the chip has sent, bits 32 to 63 the fixes so far.
    pub const STATE: usize = 0;
    /// Word 1: the counter at the latest fix.
    pub const FIX_AT: usize = 1;
    /// Word 2: latitude | longitude << 32, each i32 in 2^-23 degrees.
    pub const LAT_LON: usize = 2;
    /// Word 3: altitude (i32, m) | the error estimate << 32 (u32, m).
    pub const ALT_ERR: usize = 3;
    /// Word 4: ground speed | track << 32, each i32 in 1/64 m/s and 1/64 degree.
    pub const SPEED_TRACK: usize = 4;
    /// Word 5: every frame from the chip so far | the fix messages decoded so far << 32.
    pub const FRAMES_MSGS: usize = 5;
    /// Word 6: the counter at the latest fix message (the tracks' age).
    pub const SKY_AT: usize = 6;
    /// Word 7: the tracks in use (bits 0 to 7) | the predicted sky's generation << 32.
    pub const TRACKS_N: usize = 7;
    /// Words 8 on: the tracks, a word each (ferros_sys `sat_word`).
    pub const TRACK0: usize = 8;
    /// The payload's words.
    pub const WORDS: usize = TRACK0 + TRACKS;

    /// One publish's contents.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct Gps {
        pub valid: bool,
        pub has_track: bool,
        pub kinds: u8,
        pub fixes: u32,
        pub fix_at: u64,
        pub lat: i32,
        pub lon: i32,
        pub alt: i32,
        pub err: u32,
        pub speed: i32,
        pub track: i32,
        pub frames: u32,
        pub msgs: u32,
        pub sky_at: u64,
        pub generation: u32,
        pub n: usize,
        pub tracks: [u64; TRACKS],
    }

    impl Default for Gps {
        fn default() -> Gps {
            Gps { valid: false, has_track: false, kinds: 0, fixes: 0, fix_at: 0, lat: 0, lon: 0, alt: 0, err: 0, speed: 0, track: 0, frames: 0, msgs: 0, sky_at: 0, generation: 0, n: 0, tracks: [0; TRACKS] }
        }
    }

    impl Gps {
        /// The payload's words.
        pub fn encode(&self, w: &mut [u64; WORDS]) {
            let pair = |a: i32, b: i32| a as u32 as u64 | (b as u32 as u64) << 32;
            w[STATE] = self.valid as u64 | (self.has_track as u64) << 1 | (self.kinds as u64) << 8 | (self.fixes as u64) << 32;
            w[FIX_AT] = self.fix_at;
            w[LAT_LON] = pair(self.lat, self.lon);
            w[ALT_ERR] = pair(self.alt, self.err as i32);
            w[SPEED_TRACK] = pair(self.speed, self.track);
            w[FRAMES_MSGS] = self.frames as u64 | (self.msgs as u64) << 32;
            w[SKY_AT] = self.sky_at;
            // WHY the min: `n` is the writer's count; the words hold `TRACKS`.
            let n = self.n.min(TRACKS);
            w[TRACKS_N] = n as u64 | (self.generation as u64) << 32;
            w[TRACK0..TRACK0 + TRACKS].copy_from_slice(&self.tracks);
            w[TRACK0 + n..].fill(0);
        }
        /// A payload's contents; None for one shorter than the layout (a reader's buffer cut short, or another layout).
        pub fn decode(w: &[u64]) -> Option<Gps> {
            if w.len() < WORDS {
                return None;
            }
            let lo = |v: u64| v as u32 as i32;
            let hi = |v: u64| (v >> 32) as u32 as i32;
            let mut tracks = [0u64; TRACKS];
            // WHY the min: the count is the writer's word.
            let n = (w[TRACKS_N] as u8 as usize).min(TRACKS);
            tracks[..n].copy_from_slice(&w[TRACK0..TRACK0 + n]);
            Some(Gps {
                valid: w[STATE] & 1 != 0,
                has_track: w[STATE] >> 1 & 1 != 0,
                kinds: (w[STATE] >> 8) as u8,
                fixes: (w[STATE] >> 32) as u32,
                fix_at: w[FIX_AT],
                lat: lo(w[LAT_LON]),
                lon: hi(w[LAT_LON]),
                alt: lo(w[ALT_ERR]),
                err: hi(w[ALT_ERR]) as u32,
                speed: lo(w[SPEED_TRACK]),
                track: hi(w[SPEED_TRACK]),
                frames: w[FRAMES_MSGS] as u32,
                msgs: (w[FRAMES_MSGS] >> 32) as u32,
                sky_at: w[SKY_AT],
                generation: (w[TRACKS_N] >> 32) as u32,
                n,
                tracks,
            })
        }
    }
}

/// The sensors process's motion mailbox (payloads/sensors; docs/SENSORS.md "The motion mailbox"): gravity and its latest two samples, the magnetometers' field and the accelerometer, published with every sample the AoC sends of any of them.
/// The first ten words are the sensors' block's (ferros_sys `sensor_block`), so a reader decodes them the same way.
pub mod motion {
    /// The layout's tag: "MOTION" and its version, 0.
    pub const KIND: u64 = 0x4D4F_5449_4F4E_0000;
    /// Word 0: gravity x | y << 32 (f32 bits, m/s², the panel's frame); word 1: z | the samples so far << 32.
    pub const GRAVITY_XY: usize = 0;
    pub const GRAVITY_Z: usize = 1;
    /// Words 2 to 7: the last two gravity samples, [x | y << 32, z, time in counter ticks], newest first.
    pub const PAIR: usize = 2;
    /// Word 8: the magnetic field x | y << 32 (f32 bits, µT); word 9: z | the samples so far << 32.
    pub const MAG_XY: usize = 8;
    pub const MAG_Z: usize = 9;
    /// Word 10: the accelerometer x | y << 32 (f32 bits, m/s², the panel's frame, gravity included); word 11: z | the samples so far << 32; word 12: the newest sample's time in counter ticks.
    pub const ACCEL_XY: usize = 10;
    pub const ACCEL_Z: usize = 11;
    pub const ACCEL_AT: usize = 12;
    /// The payload's words.
    pub const WORDS: usize = 13;
}

/// The display's frames (2026-11-20, docs/GPU-KISTS.md "The display's frames"): the kernel publishes at every frame start it takes for the display (DECON0's frame-start interrupt), the header's `AT` that start's counter.
/// A kist waits on it to run a kernel once a frame (its layer published for the frame after).
/// On the Pro a frame starts only when the display arms a picture (the panel holds its image between), so at rest nothing is published; on the 8a the controller sends a frame on every TE, 120 a second at rest.
pub mod frame {
    /// The layout's tag: "FRAME" and its version, 0.
    pub const KIND: u64 = 0x4652_414D_4500_0000;
    /// Word 0: frames started since boot; word 1: pictures the display armed since boot (a start with no new picture leaves it).
    pub const STARTS: usize = 0;
    pub const ARMED: usize = 1;
    /// The payload's words.
    pub const WORDS: usize = 2;
}

/// The sensors process's IR thermometer mailbox (payloads/sensors; docs/SENSORS.md "The thermo mailbox"; owner, 2026-11-20): the Pro's MLX90632 as Google's AoC firmware reports it over USF, its normal range (USF type 56, "MLX90632 FIR Temperature") and its extended range (type 67, "MLX90632 FIR Extended Temperature"), published with every sample of either.
/// Each range is a block of `RANGE_WORDS`: the object's and the sensor's own temperature, how many samples have come and how many floats each carried, the newest sample's time as the AoC stamped it and on ferros's counter, then every float of that sample as it came, so the ones not yet named are there to read.
/// The values are the AoC's, uncalibrated by ferros (the owner's blackbodies come later).
pub mod thermo {
    /// The layout's tag: "THERMO" and its version, 0.
    pub const KIND: u64 = 0x5448_4552_4D4F_0000;
    /// The ranges: normal (USF type 56), then extended (type 67).
    pub const RANGES: usize = 2;
    pub const NORMAL: usize = 0;
    pub const EXTENDED: usize = 1;
    /// The most floats of a sample kept: the Pro's normal range carries 6, its extended 2 (measured 2026-11-20); a sample with more keeps its first `FLOATS`, and says how many it had.
    pub const FLOATS: usize = 1 << 3;
    /// A sample's floats as the AoC sends them (docs/SENSORS.md "The thermo mailbox" says what each is, and what shows it):
    /// 0 the sensor's own temperature (the MLX90632's die, Ta), °C; 1 the object's (To), °C; then, the normal range only, the chip's raw words as whole numbers:
    /// 2 and 3 the object signal of this measurement and of the one before (the Linux driver's object_new_raw and object_old_raw), 4 and 5 the ambient words (RAM_6 and RAM_9: ambient_new_raw and ambient_old_raw).
    pub const SENSOR_C: usize = 0;
    pub const OBJECT_C: usize = 1;
    pub const OBJECT_NEW: usize = 2;
    pub const OBJECT_OLD: usize = 3;
    pub const AMBIENT_NEW: usize = 4;
    pub const AMBIENT_OLD: usize = 5;
    /// In a range's block, word 0: the object's temperature | the sensor's own << 32 (f32 bits, °C: the sample's floats 1 and 0).
    pub const TEMPS: usize = 0;
    /// Word 1: the samples so far (zero: none yet) | the floats the newest sample carried << 32.
    pub const COUNT: usize = 1;
    /// Word 2: the newest sample's time as the AoC stamped it (its nanoseconds, the word as sent).
    pub const AOC_NS: usize = 2;
    /// Word 3: the same time on ferros's counter (CNTVCT ticks), as the motion mailbox's.
    pub const AT: usize = 3;
    /// Words 4 on: the newest sample's floats, two a word, float 2k in the low half.
    pub const RAW: usize = 4;
    /// A range's words.
    pub const RANGE_WORDS: usize = RAW + FLOATS / 2;
    /// The payload's words: the ranges' blocks, normal first.
    pub const WORDS: usize = RANGES * RANGE_WORDS;

    /// One range as published.
    #[derive(Clone, Copy, PartialEq, Debug)]
    pub struct Range {
        /// The samples so far: zero until the first.
        pub samples: u32,
        /// The floats the newest sample carried (more than `FLOATS` when it had more than were kept).
        pub floats: u32,
        pub aoc_ns: u64,
        pub at: u64,
        /// The newest sample's floats, the first `floats` (at most `FLOATS`) of them its own, the rest zero.
        pub raw: [f32; FLOATS],
    }

    impl Default for Range {
        fn default() -> Range {
            Range { samples: 0, floats: 0, aoc_ns: 0, at: 0, raw: [0.; FLOATS] }
        }
    }

    impl Range {
        /// The object's temperature, °C, as the AoC reports it.
        pub fn object(&self) -> f32 {
            self.raw[OBJECT_C]
        }
        /// The sensor's own temperature (the MLX90632's die, its ambient), °C.
        pub fn sensor(&self) -> f32 {
            self.raw[SENSOR_C]
        }
        /// The range's words into `w` (`RANGE_WORDS` of them).
        pub fn encode(&self, w: &mut [u64]) {
            let pair = |a: f32, b: f32| a.to_bits() as u64 | (b.to_bits() as u64) << 32;
            w[TEMPS] = pair(self.raw[OBJECT_C], self.raw[SENSOR_C]);
            w[COUNT] = self.samples as u64 | (self.floats as u64) << 32;
            w[AOC_NS] = self.aoc_ns;
            w[AT] = self.at;
            for k in 0..FLOATS / 2 {
                w[RAW + k] = pair(self.raw[2 * k], self.raw[2 * k + 1]);
            }
        }
        /// A range from its words (`RANGE_WORDS` of them).
        pub fn decode(w: &[u64]) -> Range {
            let mut raw = [0f32; FLOATS];
            for k in 0..FLOATS / 2 {
                raw[2 * k] = f32::from_bits(w[RAW + k] as u32);
                raw[2 * k + 1] = f32::from_bits((w[RAW + k] >> 32) as u32);
            }
            Range { samples: w[COUNT] as u32, floats: (w[COUNT] >> 32) as u32, aoc_ns: w[AOC_NS], at: w[AT], raw }
        }
    }

    /// Both ranges' words into the payload `w`.
    pub fn encode(r: &[Range; RANGES], w: &mut [u64; WORDS]) {
        for (k, range) in r.iter().enumerate() {
            range.encode(&mut w[k * RANGE_WORDS..(k + 1) * RANGE_WORDS]);
        }
    }

    /// Both ranges from a payload; None for one shorter than the layout (a reader's buffer cut short, or another layout).
    pub fn decode(w: &[u64]) -> Option<[Range; RANGES]> {
        if w.len() < WORDS {
            return None;
        }
        Some([Range::decode(&w[..RANGE_WORDS]), Range::decode(&w[RANGE_WORDS..WORDS])])
    }
}

/// The sensors process's light mailbox (payloads/sensors; docs/SENSORS.md "The light mailbox"; owner, 2026-12-03, for the calibration with his lights and spectrometer): the Pro's front light and proximity sensor (TMD3719, under the panel) and its rear spectral sensor (VD6282) as Google's AoC firmware reports them over USF, published with every sample of any.
/// Five blocks of `BLOCK_WORDS`, one per USF type (`TYPES`): how many samples have come and how many floats the newest carried, its time as the AoC stamped it and on ferros's counter, then every float of it in the order the AoC sent them.
/// Nothing is named or converted: which float is lux, which a channel count, which a gain is what the calibration is to establish, so the floats are kept as they came.
pub mod light {
    /// The layout's tag: "LIGHT" and its version, 0.
    pub const KIND: u64 = 0x4C49_4748_5400_0000;
    /// The blocks: raw light (USF type 54, "TMD3719 Ambient Light Raw"), light (type 9, "TMD3719 Ambient Light"), the fusion's info (type 74, "ALSP Fusion Info"), proximity (type 3, "TMD3719 Proximity"), the rear spectral sensor (type 12, "VD6282 Spectral").
    pub const BLOCKS: usize = 5;
    pub const RAW: usize = 0;
    pub const LIGHT: usize = 1;
    pub const FUSION: usize = 2;
    pub const PROX: usize = 3;
    pub const SPECTRAL: usize = 4;
    /// Each block's USF sensor type, by block.
    pub const TYPES: [u16; BLOCKS] = [54, 9, 74, 3, 12];
    /// Each block's name, by block, for a reader's lines (the cal kist's console).
    pub const BLOCK_NAMES: [&str; BLOCKS] = ["raw", "light", "fusion", "prox", "spectral"];
    /// The most floats of a sample kept: 2^4, the most any of the five carried in the 2026-10-24 survey (spectral 16, light and proximity 15, fusion 8); a sample with more keeps its first `FLOATS`, and says how many it had.
    pub const FLOATS: usize = 1 << 4;
    /// In a block, word 0: the samples so far (zero: none yet) | the floats the newest sample carried << 32.
    pub const COUNT: usize = 0;
    /// Word 1: the newest sample's time as the AoC stamped it (its nanoseconds, the word as sent).
    pub const AOC_NS: usize = 1;
    /// Word 2: the same time on ferros's counter (CNTVCT ticks), as the thermo mailbox's.
    pub const AT: usize = 2;
    /// Words 3 on: the newest sample's floats, two a word, float 2k in the low half.
    pub const RAW_AT: usize = 3;
    /// A block's words.
    pub const BLOCK_WORDS: usize = RAW_AT + FLOATS / 2;
    /// The payload's words: the blocks in their order.
    pub const WORDS: usize = BLOCKS * BLOCK_WORDS;

    /// One block as published.
    #[derive(Clone, Copy, PartialEq, Debug)]
    pub struct Block {
        /// The samples so far: zero until the first.
        pub samples: u32,
        /// The floats the newest sample carried (more than `FLOATS` when it had more than were kept).
        pub floats: u32,
        pub aoc_ns: u64,
        pub at: u64,
        /// The newest sample's floats, the first `floats` (at most `FLOATS`) of them its own, the rest zero.
        pub raw: [f32; FLOATS],
    }

    /// A block with no sample yet.
    pub const EMPTY: Block = Block { samples: 0, floats: 0, aoc_ns: 0, at: 0, raw: [0.; FLOATS] };

    impl Default for Block {
        fn default() -> Block {
            EMPTY
        }
    }

    impl Block {
        /// The floats of the newest sample that are its own: the first `floats`, at most `FLOATS`.
        pub fn kept(&self) -> &[f32] {
            // WHY the min: `floats` is the AoC's count (a reader's copy of the writer's word); the slice stays inside the block's floats whatever it says.
            &self.raw[..(self.floats as usize).min(FLOATS)]
        }
        /// The block's words into `w` (`BLOCK_WORDS` of them).
        pub fn encode(&self, w: &mut [u64]) {
            w[COUNT] = self.samples as u64 | (self.floats as u64) << 32;
            w[AOC_NS] = self.aoc_ns;
            w[AT] = self.at;
            for k in 0..FLOATS / 2 {
                w[RAW_AT + k] = self.raw[2 * k].to_bits() as u64 | (self.raw[2 * k + 1].to_bits() as u64) << 32;
            }
        }
        /// A block from its words (`BLOCK_WORDS` of them).
        pub fn decode(w: &[u64]) -> Block {
            let mut raw = [0f32; FLOATS];
            for k in 0..FLOATS / 2 {
                raw[2 * k] = f32::from_bits(w[RAW_AT + k] as u32);
                raw[2 * k + 1] = f32::from_bits((w[RAW_AT + k] >> 32) as u32);
            }
            Block { samples: w[COUNT] as u32, floats: (w[COUNT] >> 32) as u32, aoc_ns: w[AOC_NS], at: w[AT], raw }
        }
    }

    /// Every block's words into the payload `w`.
    pub fn encode(b: &[Block; BLOCKS], w: &mut [u64; WORDS]) {
        for (k, block) in b.iter().enumerate() {
            block.encode(&mut w[k * BLOCK_WORDS..(k + 1) * BLOCK_WORDS]);
        }
    }

    /// Every block from a payload; None for one shorter than the layout (a reader's buffer cut short, or another layout).
    pub fn decode(w: &[u64]) -> Option<[Block; BLOCKS]> {
        if w.len() < WORDS {
            return None;
        }
        Some(core::array::from_fn(|k| Block::decode(&w[k * BLOCK_WORDS..(k + 1) * BLOCK_WORDS])))
    }

    /// ferros's own frame of the TMD3719 (2026-12-05, docs/SENSORS.md "ferros drives the TMD3719"), after the five blocks: the sensors process drives the chip thru the AoC's I2C server and publishes its counts here.
    /// A reader of `WORDS` words reads the five blocks as before and never this one; a reader of `ALL_WORDS` reads both.
    pub const CHIP_AT: usize = WORDS;
    /// The chip's block's words.
    pub const CHIP_WORDS: usize = 1 << 3;
    /// The payload's words with the chip's block.
    pub const ALL_WORDS: usize = CHIP_AT + CHIP_WORDS;
    /// The chip's channels in its data order (DS000748 Figure 82): ADATA0 to ADATA7.
    pub const CHIP_CHANNELS: usize = 1 << 3;
    pub const CHIP_NAMES: [&str; CHIP_CHANNELS] = ["clear", "red", "green", "blue", "leakage", "wideband", "ir1", "ir2"];

    /// The chip's block as published: the counts of `frames` integrations summed, with the settings they were taken at.
    /// The gain codes are the sensors process's own control (a channel steps down two codes above three quarters of full scale, up two under a sixty-fourth), so a reader scales each sum by its code: a count is 2^(code + 1) times the light at unity.
    /// The window sits in the panel's dark slot after TE2's rise (2026-12-05: 366 to 515 µs), where the panel's own white at its top code adds about 2 % of its lit level to a count.
    /// IR1 and IR2 read 0 on husky (their diodes' routing is not in the datasheet; the proximity diodes are off): wideband less clear, each at its own gain, is the infrared estimate.
    /// Words: 0 `total` | `frames` << 32; 1 `at`; 2 `astep` | `atime` << 16 | `sync_delay` << 32 | `lost` << 48; 3 the eight gain codes, channel k in bits 4k to 4k+3; 4 to 7 the sums, channel 2k in the low half.
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    pub struct Chip {
        /// Integrations counted since the driver started; zero: none yet.
        pub total: u32,
        /// Integrations summed in `sums` (the ones the FIFO held at this read).
        pub frames: u32,
        /// The counter (CNTVCT) at the read.
        pub at: u64,
        /// ASTEP: an integration step is (astep + 1) oscillator cycles of 2.7127 µs.
        pub astep: u16,
        /// ATIME: an integration is (atime + 1) steps.
        pub atime: u8,
        /// SYNC_DELAY: the integration's start after the panel's VSYNC, in oscillator cycles.
        pub sync_delay: u16,
        /// FIFO overflows seen so far (integrations lost between reads).
        pub lost: u16,
        /// Each channel's MOD_GAIN code: 0 is 2x, doubling to 11, 4096x.
        pub gains: [u8; CHIP_CHANNELS],
        /// Each channel's count, summed over `frames` integrations.
        pub sums: [u32; CHIP_CHANNELS],
    }

    impl Chip {
        /// The block's words into `w` (`CHIP_WORDS` of them).
        pub fn encode(&self, w: &mut [u64]) {
            w[0] = self.total as u64 | (self.frames as u64) << 32;
            w[1] = self.at;
            w[2] = self.astep as u64 | (self.atime as u64) << 16 | (self.sync_delay as u64) << 32 | (self.lost as u64) << 48;
            w[3] = self.gains.iter().enumerate().fold(0u64, |a, (k, &g)| a | ((g & 15) as u64) << (4 * k));
            for k in 0..CHIP_CHANNELS / 2 {
                w[4 + k] = self.sums[2 * k] as u64 | (self.sums[2 * k + 1] as u64) << 32;
            }
        }
        /// A block from its words (`CHIP_WORDS` of them).
        pub fn decode(w: &[u64]) -> Chip {
            Chip {
                total: w[0] as u32,
                frames: (w[0] >> 32) as u32,
                at: w[1],
                astep: w[2] as u16,
                atime: (w[2] >> 16) as u8,
                sync_delay: (w[2] >> 32) as u16,
                lost: (w[2] >> 48) as u16,
                gains: core::array::from_fn(|k| ((w[3] >> (4 * k)) & 15) as u8),
                sums: core::array::from_fn(|k| (w[4 + k / 2] >> (32 * (k % 2))) as u32),
            }
        }
    }

    /// The chip's block from a payload; None for one without it (a writer from before 2026-12-05, or a reader's buffer of `WORDS`).
    pub fn chip(w: &[u64]) -> Option<Chip> {
        if w.len() < ALL_WORDS {
            return None;
        }
        Some(Chip::decode(&w[CHIP_AT..ALL_WORDS]))
    }

    /// The lit window's block (2026-12-05, docs/SENSORS.md "ferros drives the TMD3719" step 6), after the chip's: the same layout as `Chip`, its integrations taken on the panel's plateau (its `sync_delay` says where) at its own gain codes, so the panel is measured, not modelled.
    /// The chip block before it keeps the dark window's, where it always was.
    pub const LIT_AT: usize = ALL_WORDS;
    /// The pair's solution, after the lit block: word 0 the solves so far | the dark window's share of the panel as f32 bits << 32; words 1 to 4 the room by channel, words 5 to 8 the panel by channel, f32 two a word (channel 2k in the low half), counts per integration at gain code 8, NaN where a window was saturated or not read yet.
    pub const SOLVE_AT: usize = LIT_AT + CHIP_WORDS;
    pub const SOLVE_WORDS: usize = 1 + CHIP_CHANNELS;
    /// The payload's words with the lit block and the solution.
    pub const PAIR_WORDS: usize = SOLVE_AT + SOLVE_WORDS;

    /// The pair solved: lit = room + panel, dark = room + share × panel.
    #[derive(Clone, Copy, PartialEq, Debug, Default)]
    pub struct Solve {
        pub solves: u32,
        pub share: f32,
        pub room: [f32; CHIP_CHANNELS],
        pub panel: [f32; CHIP_CHANNELS],
    }

    impl Solve {
        /// The solution's words into `w` (`SOLVE_WORDS` of them).
        pub fn encode(&self, w: &mut [u64]) {
            w[0] = self.solves as u64 | (self.share.to_bits() as u64) << 32;
            for k in 0..CHIP_CHANNELS / 2 {
                w[1 + k] = self.room[2 * k].to_bits() as u64 | (self.room[2 * k + 1].to_bits() as u64) << 32;
                w[1 + CHIP_CHANNELS / 2 + k] = self.panel[2 * k].to_bits() as u64 | (self.panel[2 * k + 1].to_bits() as u64) << 32;
            }
        }
        /// A solution from its words (`SOLVE_WORDS` of them).
        pub fn decode(w: &[u64]) -> Solve {
            let f = |i: usize, c: usize| f32::from_bits((w[i + c / 2] >> (32 * (c % 2))) as u32);
            Solve { solves: w[0] as u32, share: f32::from_bits((w[0] >> 32) as u32), room: core::array::from_fn(|c| f(1, c)), panel: core::array::from_fn(|c| f(1 + CHIP_CHANNELS / 2, c)) }
        }
    }

    /// The lit window's block; None for a payload without it (a writer from before the pair).
    pub fn lit(w: &[u64]) -> Option<Chip> {
        if w.len() < PAIR_WORDS {
            return None;
        }
        Some(Chip::decode(&w[LIT_AT..SOLVE_AT]))
    }

    /// The pair's solution; None for a payload without it.
    pub fn solved(w: &[u64]) -> Option<Solve> {
        if w.len() < PAIR_WORDS {
            return None;
        }
        Some(Solve::decode(&w[SOLVE_AT..PAIR_WORDS]))
    }
}

#[cfg(test)]
mod tests;
