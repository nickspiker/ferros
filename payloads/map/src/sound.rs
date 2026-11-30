//! The Sound page's level tree (docs/AUDIO.md "The level tree"; owner, 2026-11-29: "building out the audio as discussed"): each class's level under the volume, where it plays, whether it plays in silent and in do not disturb, the alert that follows the music, and a rotary dial and a mute for every kist that has ever played, the live ones moving.
//!
//! - **The classes** are the kernel's sound knobs (ferros_sys control `SOUND`), set live under a finger (`control_live`) and kept at the lift (`control`), read back from the kernel as the page draws (`knobs`).
//! - **The kists** are the kernel's nodes (ferros_sys `sound`): every kist that has ever opened a stream, by its thing, named from the person's list. A dial is set live under a finger (`sound::set_live`) and kept at the lift; the audio service hears it at once for the streams it is playing (`KIST`, from this module's worker), and reads it from the kernel at every OPEN after.
//! - **The live dials**: while the page shows and a kist is making sound (fact 90's sound bit), the worker holds the audio service's `LEVELS` call, answered every 85 ms of sound played, and the page is drawn again with each answer; when nothing plays it waits for the rights' doorbell (a kist's sound mark), never on a clock.
//!
//! Nothing here waits on the main loop's thread: the calls to the audio service go on the worker, as the tests' do (devtest.rs).

use super::*;
use core::sync::atomic::AtomicU64;
use ferros_sys::audio::{self, Knobs};
use ferros_sys::{control, Node};

/// The sound's knobs as the kernel holds them now (a kernel from before has none: every default).
pub fn knobs() -> Knobs {
    Knobs::of(&ferros_sys::controls(control::SOUND))
}

/// A class's or a kist's level slider: its place for `down` sixteenths of an octave under the level above it, the right end the level above itself (0), the left end `audio::DOWN_MOST` (as good as off); and the level at a place.
pub fn place(down: u8) -> f64 {
    (audio::DOWN_MOST - down) as f64 / audio::DOWN_MOST as f64
}
pub fn down_at(t: f64) -> u8 {
    audio::DOWN_MOST - libm::round(t * audio::DOWN_MOST as f64) as u8
}

/// `down` sixteenths of an octave as decibels, rounded (an octave of amplitude is 20 log10 2 dB).
pub fn db(down: u8) -> u64 {
    devtest::level_under(255 - down)
}

/// Every kist that has played, as the kernel keeps them (SYS_SOUND op 0), in the order they first played; None on a kernel from before.
/// The list is as long as the kists that have played: asked once into room for a few, and again into room for all when there are more.
pub fn nodes(settings: u64) -> Option<Vec<Node>> {
    let mut buf = alloc::vec![0u8; ferros_sys::NODE << 3];
    let mut n = ferros_sys::sound::list(settings, &mut buf)?;
    if n * ferros_sys::NODE > buf.len() {
        buf = alloc::vec![0u8; n * ferros_sys::NODE];
        n = ferros_sys::sound::list(settings, &mut buf)?;
    }
    Some(ferros_sys::sound::nodes(&buf, n).collect())
}

/// Whether a kist is making sound now: fact 90's sound bit, the kernel's mark (a kernel from before never sets it).
pub fn sounding() -> bool {
    let w = ferros_sys::facts().0[ferros_sys::uses::FACT];
    w != u64::MAX && ferros_sys::uses::live(w) >> ferros_sys::uses::SOUND & 1 == 1
}

/// A kist's name for its dial: the person's list's name for that thing, else its thing's first bytes (a kist since unstowed).
pub fn name(kists: &ferros_kist::Kists, thing: &[u8; 32]) -> Line {
    let mut l = Line::new();
    match kists.kists.iter().find(|k| k.thing().as_bytes() == thing) {
        Some(k) => {
            l.s(&k.name);
        }
        None => {
            let _ = write!(l, "kist G#{:02X}{:02X}{:02X}{:02X}", thing[0], thing[1], thing[2], thing[3]);
        }
    }
    l
}

// ---- the worker's words ----
/// Counted up at every request (the page shown or hidden, a node to push, the rights' doorbell moved); the worker waits on it.
static ASK: AtomicU64 = AtomicU64::new(0);
/// The page shows (1) or not (0).
static SHOWN: AtomicU64 = AtomicU64::new(0);
/// A node changed: the audio service told, for the streams it plays (`KIST`).
static PUSH: AtomicU64 = AtomicU64::new(0);
/// The live levels the worker last had, a seqlock: the sequence odd while it writes, the records (`audio::LEVELS_REC` each) and how many.
static LEV_SEQ: AtomicU64 = AtomicU64::new(0);
static mut LEV: [u8; LEV_BYTES] = [0; LEV_BYTES];
static LEV_N: AtomicU64 = AtomicU64::new(0);
/// A `LEVELS` answer's room: a record a live kist; the service answers at most a record a stream slot it has (8), so 2^5 records are more than any answer.
const LEV_RECORDS: usize = 1 << 5;
const LEV_BYTES: usize = 2 + audio::LEVELS_REC * LEV_RECORDS;

fn ask() {
    ASK.fetch_add(1, Ordering::AcqRel);
    ferros_sys::wake(&ASK, 1);
}

/// A node changed on the page: the audio service is told (the worker).
pub fn push() {
    PUSH.store(1, Ordering::Release);
    ask();
}

/// The rights' doorbell moved (a kist's sound mark began or ended): the worker looks again.
pub fn rang() {
    ask();
}

/// The live level of the kist `thing`: the RMS of what it plays after its whole tree, 32767 full scale; None while it plays nothing (or nothing has answered yet).
pub fn level(thing: &[u8; 32]) -> Option<u16> {
    loop {
        let s0 = LEV_SEQ.load(Ordering::Acquire);
        if s0 & 1 == 1 {
            core::hint::spin_loop();
            continue;
        }
        let n = LEV_N.load(Ordering::Acquire) as usize;
        // SAFETY: the worker writes LEV only between two sequence moves (odd while it does); a read that saw it move is taken again.
        let b = unsafe { &*(&raw const LEV) };
        let found = b[2..2 + n * audio::LEVELS_REC].chunks_exact(audio::LEVELS_REC).find(|r| &r[..32] == thing).map(|r| u16::from_le_bytes([r[32], r[33]]));
        if LEV_SEQ.load(Ordering::Acquire) == s0 {
            return found;
        }
    }
}

/// The main loop's turn, once a pass: the page's showing followed; true when the levels moved while it shows (the page is drawn again).
pub fn pass(shown: bool, seen: &mut u64) -> bool {
    let want = shown as u64;
    if SHOWN.swap(want, Ordering::AcqRel) != want {
        ask();
    }
    let s = LEV_SEQ.load(Ordering::Acquire);
    let moved = s != *seen;
    *seen = s;
    moved && shown
}

/// The worker: asleep on ASK until the page wants something; then each node the kernel keeps sent to the audio service while a kist is making sound (a dial moved), and while the page shows with sound playing the held `LEVELS` asked again as soon as it answers, its records published for the page.
pub extern "C" fn worker(grants: u64) -> ! {
    let audio_cap = cap(grants, devtest::S_AUDIO);
    let settings = cap(grants, S_SETTINGS);
    let mut seen = ASK.load(Ordering::Acquire);
    loop {
        if PUSH.swap(0, Ordering::AcqRel) != 0 && sounding() && devtest::granted(grants) {
            for n in nodes(settings).unwrap_or_default() {
                let mut m = [0u8; 35];
                m[0] = audio::KIST;
                m[1..33].copy_from_slice(&n.thing);
                m[33] = n.down;
                m[34] = n.muted as u8;
                let mut r = [0u8; 1];
                // The service not running is nothing to tell: it reads the node from the kernel at its next OPEN.
                ferros_sys::call_live(audio_cap, &m, &mut r);
            }
        }
        let mut got = 0usize;
        if SHOWN.load(Ordering::Acquire) == 1 && sounding() && devtest::granted(grants) {
            let mut r = [0u8; LEV_BYTES];
            let k = ferros_sys::call_live(audio_cap, &[audio::LEVELS], &mut r);
            if k != ferros_sys::ERR && k >= 2 && r[0] == 0 {
                // WHY the min: the count is the service's; its records past what the reply carried are not there.
                got = (r[1] as usize).min((k as usize - 2) / audio::LEVELS_REC);
                publish(&r, got);
            }
        }
        if got == 0 {
            publish(&[0, 0], 0);
            let n = ASK.load(Ordering::Acquire);
            if n == seen {
                ferros_sys::wait_world(&ASK, n, 0);
            }
            seen = ASK.load(Ordering::Acquire);
        }
    }
}

/// The records of a `LEVELS` answer published for the page (the seqlock).
fn publish(r: &[u8], n: usize) {
    let was = LEV_N.load(Ordering::Relaxed);
    if n == 0 && was == 0 {
        return;
    }
    LEV_SEQ.fetch_add(1, Ordering::AcqRel);
    // SAFETY: this worker alone writes LEV, with the sequence odd.
    let b = unsafe { &mut *(&raw mut LEV) };
    b[2..2 + n * audio::LEVELS_REC].copy_from_slice(&r[2..2 + n * audio::LEVELS_REC]);
    LEV_N.store(n as u64, Ordering::Release);
    LEV_SEQ.fetch_add(1, Ordering::AcqRel);
}

/// A kist's dial as a ferros_puck list (ferros_faces::rotary, the pucks' gauge; owner: "each a rotary dial"): the fill its level from off (its left end) to its class's level (its right end), the second arc inside it the level it is playing at now (a live kist's moving), and in the middle its decibels under its class or "muted". The list is the display's op 92 to draw.
pub fn dial(n: &Node, live: Option<u16>, words: &str, buf: &mut [u8]) -> usize {
    let mut w = ferros_puck::Writer::new(buf);
    // Its level as sixteenths over off (0 off to 255 at its class's level), and what it plays now on the same scale: the RMS as sixteenths under full scale, from the top.
    let value = (audio::DOWN_MOST - n.down) as f32;
    let second = live.filter(|&l| l > 0).map(|l| 255. - 16. * libm::log2f((1 << 15) as f32 / l as f32));
    let colour = if n.muted { ferros_faces::TEXT2 } else { ferros_faces::TEXT };
    let r = ferros_faces::rotary::Rotary { value: Some(value), lo: 0., hi: audio::DOWN_MOST as f32, second, clockwise: true, track: ferros_faces::rotary::TRACK, unit: ferros_puck::fmt::unit::NONE, places: 0, colour, notes: &[], label: Some(words) };
    // A list past the writer's room is drawn as far as it went: the face's ops are few and short, far under `ferros_puck::LIST_MAX`.
    let _ = ferros_faces::rotary::face(&mut w, &r, false);
    w.bytes().len()
}
