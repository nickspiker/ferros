//! The mixer: every stream's ring, a period at a time, into the one the AoC plays (docs/AUDIO.md "Mixing").
//!
//! A frame is one word, the left sample in its low half and the right in its high half (S16_LE interleaved, as kists write and the AoC reads), so a frame moves as one load and one store.
//!
//! The level tree (2026-11-29, docs/AUDIO.md "The level tree"): a stream plays at the volume, less its class's level, less its kist's, times its own gain, each node only taking away, so the volume is the one ceiling and nothing is held to a range on the way. The three distances are summed in sixteenths of an octave and turned into one gain (`audio::gain_down`) once a stream a turn, then times the stream's own; a class the rule silences (silent, do not disturb) or a kist the person muted plays at 0, its frames still taken so its writer keeps time.
//! Nothing here reads the machine: the turn's rule comes in from the clock thread (`Rule`), so the tree is tested on the host.

use alloc::vec::Vec;
use ferros_sys::audio::{class_bit, gain_down, gain_q15, Knobs, ALERT, LEFT, MEDIA, PERIOD, RECORD_FRAMES, RIGHT, SINK_EARPIECE, VOICE, WRITE_MAX};
use ferros_sys::Node;

/// Streams at once: a power of two, more than a device plays together (a game, a call, a notification).
pub const STREAMS: usize = 1 << 3;
/// A stream whose ring has been empty this many frames with no write waiting (2^16, 1.4 s) is closed: its kist paused, or ended without closing (an ending process says nothing to its servers). Counted in frames played, the hardware's clock, never a timer, and in frames rather than periods since the period became the service's choice (2026-11-24). A write to it later answers "unknown handle", and the kist opens again.
pub const STALE: u32 = 1 << 16;

pub struct Stream {
    pub live: bool,
    pub handle: [u8; 8],
    pub class: u8,
    /// The stream's own gain, the tree's last node: 32768 unity, never more (main.rs `GAIN` refuses a boost).
    pub gain: u16,
    /// Who opened it: the process (its epoch, `ferros_sys::caller_process`), whose sound mark ends once its last stream has (`sound::ended`), and its node in the level tree (its kist's thing, level and mute, from the kernel at the OPEN, `ferros_sys::caller_node`; a KIST call changes it while it plays).
    pub epoch: u64,
    pub node: Node,
    /// The gain it played its last frame at (Q15, the whole tree): the next turn's gain is reached from it along a smoothstep across the turn (`ramp`), so a dial turned, a volume step or a mute never steps the waveform (a click).
    g_last: u32,
    /// The running mean square of what it played after its whole tree (a sample's square, the left's and the right's averaged), over about two periods: its kist's live level on the Sound page (`LEVELS`).
    pub ms: u64,
    /// The stream's ring, as many frames as its opener asked (a power of two, at least a `PERIOD`: main.rs `OPEN` checks both), from the heap; empty until opened.
    /// Kept after the stream ends until its slot opens again (then freed by the opener, outside the lock), or until the process ends with its last stream.
    ring: Vec<u32>,
    head: usize,
    pub fill: usize,
    /// A write that did not fit yet: its reply token and its frames, answered when a period played makes room (the doorbell).
    pub held: bool,
    pub token: [u8; 32],
    pending: [u32; WRITE_MAX],
    pending_n: usize,
    /// Frames in a row its ring has been empty.
    dry: u32,
    /// Closed by its kist: freed once its ring has played out.
    pub closing: bool,
}

impl Stream {
    pub const EMPTY: Stream = Stream { live: false, handle: [0; 8], class: 0, gain: 1 << 15, epoch: 0, node: Node::SYSTEM, g_last: 0, ms: 0, ring: Vec::new(), head: 0, fill: 0, held: false, token: [0; 32], pending: [0; WRITE_MAX], pending_n: 0, dry: 0, closing: false };

    /// Opened with `ring` (its frames a power of two, at least a `PERIOD`) for the process of `epoch`, its node `node`: the ring it held before handed back, so its caller frees it outside the state's lock. Its first frames rise from silence to its level along the turn's ramp.
    pub fn open(&mut self, handle: [u8; 8], class: u8, ring: Vec<u32>, epoch: u64, node: Node) -> Vec<u32> {
        let old = core::mem::replace(self, Stream::EMPTY).ring;
        self.live = true;
        self.handle = handle;
        self.class = class;
        self.ring = ring;
        self.epoch = epoch;
        self.node = node;
        old
    }

    /// The ring's frames, as its opener asked.
    pub fn frames(&self) -> usize {
        self.ring.len()
    }

    /// The frames the ring can take now.
    pub fn room(&self) -> usize {
        self.ring.len() - self.fill
    }

    /// `frames` (little-endian bytes, four a frame) into the ring if they all fit: true when taken.
    pub fn put(&mut self, frames: &[u8]) -> bool {
        let n = frames.len() >> 2;
        if n > self.room() {
            return false;
        }
        let mask = self.ring.len() - 1;
        let mut at = (self.head + self.fill) & mask;
        for f in frames.chunks_exact(4) {
            self.ring[at] = u32::from_le_bytes([f[0], f[1], f[2], f[3]]);
            at = (at + 1) & mask;
        }
        self.fill += n;
        self.dry = 0;
        true
    }

    /// A write held for room: its frames kept here until `release`.
    pub fn hold(&mut self, token: [u8; 32], frames: &[u8]) {
        let n = frames.len() >> 2;
        for (k, f) in frames.chunks_exact(4).enumerate() {
            self.pending[k] = u32::from_le_bytes([f[0], f[1], f[2], f[3]]);
        }
        self.pending_n = n;
        self.token = token;
        self.held = true;
        self.dry = 0;
    }

    /// The held write's frames into the ring once they fit: its token to answer, and the room left after them.
    pub fn release(&mut self) -> Option<([u8; 32], usize)> {
        if !self.held || self.pending_n > self.room() {
            return None;
        }
        let mask = self.ring.len() - 1;
        let mut at = (self.head + self.fill) & mask;
        for k in 0..self.pending_n {
            self.ring[at] = self.pending[k];
            at = (at + 1) & mask;
        }
        self.fill += self.pending_n;
        self.held = false;
        Some((self.token, self.room()))
    }
}

/// A 1 kHz sine at 48 kHz, one cycle: round(32767 · sin(2πk/48)). The test tone's (`TONE`): a sine puts its energy at one frequency, where a square's harmonics would reach the tweeter-less speaker's top end.
pub const SINE: [i16; 48] = [
    0, 4277, 8481, 12539, 16383, 19947, 23170, 25996, 28377, 30273, 31650, 32487, 32767, 32487, 31650, 30273, 28377, 25996, 23170, 19947, 16383, 12539, 8481, 4277, 0, -4277, -8481, -12539, -16383, -19947, -23170, -25996, -28377, -30273, -31650, -32487, -32767, -32487, -31650, -30273, -28377, -25996, -23170, -19947, -16383, -12539, -8481, -4277,
];

/// The service's own tone: frames left to play, its gain, where in the cycle it is, its channels, and frames played since it started (its fade in runs over the first period). Counted in frames since 2026-11-24, when the period became a choice and a turn's mix a part of one.
pub struct Tone {
    pub left: u32,
    pub gain: u32,
    phase: usize,
    /// `audio::LEFT` | `audio::RIGHT`.
    pub mask: u8,
    played: u32,
}

/// The longest fade, in frames: the default period, 256. A shorter period fades over itself.
const FADE: u32 = 1 << 8;

impl Tone {
    pub const NONE: Tone = Tone { left: 0, gain: 0, phase: 0, mask: 0, played: FADE };
    /// Started for `frames`, or changed while it plays (its level or channels; a playing tone is not faded in again).
    pub fn start(&mut self, level: u8, frames: u32, mask: u8) {
        if self.left == 0 {
            self.played = 0;
        }
        self.left = frames;
        self.gain = gain_q15(level);
        self.mask = mask;
    }
    /// Stopped: faded out over its next `FADE` frames.
    pub fn stop(&mut self) {
        if self.left > FADE {
            self.left = FADE;
        }
    }
}
/// The microphone test's recording (mic.rs): one microphone's samples, kept in this process's memory only (never written anywhere: AGENT.md rule -1), played back once and gone with the process. `audio::RECORD_FRAMES` of them, 2.7 s.
pub static mut REC: [i16; RECORD_FRAMES] = [0; RECORD_FRAMES];

/// The recording played back: frames left, where it is, and its gain; it fades in over its first frames and out over its last (`period`).
pub struct Clip {
    pub left: usize,
    at: usize,
    /// The gain in Q15 that takes the recording's own peak to the level asked for: `start`.
    k: i64,
}

impl Clip {
    pub const NONE: Clip = Clip { left: 0, at: 0, k: 0 };
    /// `n` frames of `REC` played from the start, scaled so their peak (`peak`, at least 1) comes out at the level's amplitude (`gain_q15(level)`, in sample units): the loudest sample played is the level asked for and no louder, whatever the microphone picked up. With the level at most `TONE_MAX` that is 2048, 24 dB under full scale, the speaker test's own ceiling (ferros_sys audio `TONE_MAX`).
    pub fn start(&mut self, n: usize, peak: u16, level: u8) {
        self.left = n;
        self.at = 0;
        self.k = ((gain_q15(level) as i64) << 15) / peak as i64;
    }
    /// Stopped: faded out over at most `per` more frames, one period (the smaller of two counts: what is left, or a period).
    pub fn stop(&mut self, per: usize) {
        if self.left > per {
            self.left = per;
        }
    }
}

/// The bench's click train (main.rs `Bench`): every `spacing` frames a burst of the 1 kHz sine, eight cycles (384 frames, 8 ms), rising over its first cycle and falling over its last, on both channels; `count` of them after one `spacing` of silence. Quiet (its level at most `TONE_MAX`, the unprotected speaker's ceiling), and long enough for the loopback's 1 kHz detector to find under the room's noise (2026-11-24: a 2 ms burst at -24 dBFS reached the microphones at 6 to 29 counts against a noise of 10 to 17).
pub struct Clicks {
    pub left: u32,
    pub gain: u32,
    pub spacing: u32,
    /// Frames until the next click starts.
    until: u32,
    /// Frames into the click under way (`BURST` when none).
    at: u32,
}

/// A click's length in frames: eight cycles of `SINE`; its attack and release one cycle each.
const BURST: u32 = 384;
const EDGE: u32 = 48;

impl Clicks {
    pub const NONE: Clicks = Clicks { left: 0, gain: 0, spacing: 0, until: 0, at: BURST };
    pub fn start(&mut self, level: u8, count: u32, spacing: u32) {
        *self = Clicks { left: count, gain: gain_q15(level), spacing, until: spacing, at: BURST };
    }
}

/// The bench's feed (main.rs `Bench`, flag bit 3): a mono signal of the caller's, the hand spawn's input (a sweep the host made), played once on both channels at a level, its first frame marked like a click's.
pub struct Feed {
    /// Where the samples lie (the spawn input's address) and how many.
    pub base: u64,
    pub len: usize,
    pub at: usize,
    pub gain: u32,
    pub on: bool,
    /// `audio::LEFT` | `audio::RIGHT`: the speakers it plays on (one at a time tells which microphone is nearest which).
    pub mask: u8,
}

impl Feed {
    pub const NONE: Feed = Feed { base: 0, len: 0, at: 0, gain: 0, on: false, mask: 0 };
}

/// What a period's mixing found.
pub struct Mixed {
    /// A stream that had been playing ran short (its kist late).
    pub underruns: u32,
    /// Anything sounded: a live stream with frames, or the tone.
    pub sound: bool,
    /// The frame in this period where a click began, if one did.
    pub click: Option<usize>,
    /// The streams that ended in this period (closed and played out, or gone quiet), a bit a slot: their processes' sound marks end once none of theirs is left (main.rs).
    pub ended: u8,
}

/// The level tree's root and its rules this turn, read by the clock thread once a turn (main.rs `rule_now`): the volume (preference 46), the sound's knobs (the kernel's control block: each class's level, the rules, the sinks, the follow) and the classes the sound mode and do not disturb let play (`Knobs::playing`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rule {
    /// The volume, 1 to 255 (255 full scale, a sixteenth of an octave a step).
    pub level: u8,
    pub knobs: Knobs,
    /// The classes that play now, a bit each.
    pub on: u8,
}

impl Rule {
    /// The whole tree's distance under full scale for a stream of `class` in a kist at `node`, sixteenths of an octave: the volume's, its class's, its kist's. Summed in a u32: three bytes, at most 764.
    pub fn down(&self, class: u8, node: &Node) -> u32 {
        (255 - self.level as u32) + self.knobs.down[class as usize] as u32 + node.down as u32
    }

    /// A stream's gain this turn before the follow, Q15: the tree's, times its own (both at most 2^15, so the product fits a u32 and the result is at most 2^15), or 0 for a class the rule silences or a kist muted.
    pub fn gain(&self, s: &Stream) -> u32 {
        if self.on & class_bit(s.class) == 0 || s.node.muted {
            return 0;
        }
        (gain_down(self.down(s.class, &s.node)) * s.gain as u32) >> 15
    }
}

/// The alert that follows the music (owner, 2026-11-28, his "oddly intrigued" maybe, built 2026-11-29: "I'll leave your ducking idea in and I'll let you know if it irritates me"; docs/AUDIO.md "The alert follows the music"): nothing is ever turned down for it, an alert's own level rises with how loud the media is, from a quarter of its level over a quiet room to near its level over music at the volume's full, never past it.
/// The media's loudness is its mix's running mean square as heard (after the tree), averaged over about two periods: an exponential average whose constant is `FOLLOW_FRAMES`, counted in frames played, the hardware's clock, never a timer.
pub struct Follow {
    pub ms: u64,
}

/// The follow's time constant, 2^9 frames (10.7 ms, two default periods): a turn of n frames moves the average n / 2^9 of the way to its own mean square.
pub const FOLLOW_FRAMES_LOG2: u32 = 9;
/// The alert's share of its level over silence, Q15: a quarter (two octaves, 12 dB under its level).
pub const FOLLOW_FLOOR: u32 = 1 << 13;
/// Where the alert is halfway between that floor and its level: media at an eighth of the volume's full scale (18 dB under it), `FOLLOW_KNEE_LOG2` the shift.
pub const FOLLOW_KNEE_LOG2: u32 = 3;

/// The alert's share of its level, Q15, for media at RMS `r` (sample units) under a volume whose full scale is `full` (Q15 gain, `gain_q15` of the level): FLOOR + (1 - FLOOR) r / (r + k), k the knee, `full` >> `FOLLOW_KNEE_LOG2`.
/// C∞ in r for r ≥ 0 (a rational function whose denominator never reaches 0: its derivative (1 - FLOOR) k / (r + k)² is continuous), rising from FLOOR at r = 0 and never reaching 1 (r / (r + k) < 1 for any finite r), so the alert stays under its own level with nothing held to it.
/// WHY the + 1 in k (rule 0): at a volume 15 octaves down the knee is 0 (`gain_q15` rounds to 0 there) and with no media r is 0 too: 0 / 0. One sample unit, 2^-15 of full scale, under any sample's own step, keeps the quotient defined and moves nothing heard.
pub fn follow_share(r: u64, full: u32) -> u32 {
    let k = (full >> FOLLOW_KNEE_LOG2) as u64 + 1;
    FOLLOW_FLOOR + (((1 << 15) - FOLLOW_FLOOR) as u64 * r / (r + k)) as u32
}

impl Follow {
    pub const QUIET: Follow = Follow { ms: 0 };
    /// A turn's media mean square `turn_ms` over `n` frames folded in: the average moves n / 2^`FOLLOW_FRAMES_LOG2` of the way to it (n at most a period, 2^8, so at most half the way). In i64: the two are mean squares of i32 samples summed across streams (a frame's square at most 2^34 for the loudest mix, k streams summed before the rails), far under 2^62.
    pub fn turn(&mut self, turn_ms: u64, n: usize) {
        let d = (turn_ms as i64 - self.ms as i64) * n as i64 >> FOLLOW_FRAMES_LOG2;
        self.ms = (self.ms as i64 + d) as u64;
    }
}

/// The smoothstep's value at frame `k` of `n` from `a` to `b` (Q15 gains): a + (b - a)(3t² - 2t³), t = k / n, in Q16. Its slope is 0 at both ends, so turns joined end to end ramp a gain with no step and no kink.
fn ramp(a: u32, b: u32, k: usize, n: usize) -> u32 {
    let t = ((k as i64) << 16) / n as i64;
    let s = t * t >> 16;
    let s = s * ((3 << 16) - 2 * t) >> 16;
    (a as i64 + ((b as i64 - a as i64) * s >> 16)) as u32
}

/// One stream's frames of this turn into `acc` at gain `g` (Q15, reached from its last along `ramp`), on its sink: both speakers, or the earpiece (the left amplifier alone, the two channels summed to one at half each so a stereo far end keeps its level). Its ring advanced, its running level and its dry count kept. The frames taken, and the sum of the squares of what it put in (its two channels averaged).
fn play(s: &mut Stream, acc: &mut [[i32; 2]], g: u32, sink: u8) -> (usize, u64) {
    let per = acc.len();
    // A stream short of a period plays what it has: the count of frames to take, the smaller of two counts, not a value held to a range.
    let take = if s.fill < per { s.fill } else { per };
    let mask = s.ring.len() - 1;
    let ear = sink == SINK_EARPIECE;
    let mut sq = 0u64;
    for (k, a) in acc[..take].iter_mut().enumerate() {
        let gk = if g == s.g_last { g } else { ramp(s.g_last, g, k + 1, take) } as i32;
        let f = s.ring[(s.head + k) & mask];
        // Each sample times a gain of at most 2^15 fits an i32 (2^15 · 2^15 = 2^30).
        let l = (f as u16 as i16 as i32 * gk) >> 15;
        let r = ((f >> 16) as u16 as i16 as i32 * gk) >> 15;
        if ear {
            a[0] += (l + r) >> 1;
        } else {
            a[0] += l;
            a[1] += r;
        }
        sq += ((l as i64 * l as i64 + r as i64 * r as i64) >> 1) as u64;
    }
    s.head = (s.head + take) & mask;
    s.fill -= take;
    if take != 0 {
        s.g_last = g;
    }
    (take, sq)
}

/// WHY the clip (AGENT.md rule 0: stated, proved, what it prevents): the sum of the streams is the only place a sample can leave i16's range, and it does whenever two loud streams (or one with its gain over unity) line up: k streams at full scale sum to k times it. Cast to i16 as it stands, 40000 becomes -25536: the waveform jumps a full scale the wrong way, a crack at the loudest the speaker gives, which without the amplifiers' protection firmware (amp.rs) is the one thing this service must never send. Held to the rails instead, it flattens: audible as distortion, never as a jump. A smooth knee (a sigmoid near the rails) would distort less, the owner's call (docs/AUDIO.md "Open").
fn rail(v: i32) -> u32 {
    let s = if v > i16::MAX as i32 {
        i16::MAX
    } else if v < i16::MIN as i32 {
        i16::MIN
    } else {
        v as i16
    };
    s as u16 as u32
}

/// One period mixed into `out`, whose length is the period (a power of two, at most `PERIOD`: main.rs checks it where it is chosen): every live stream down its level tree (`Rule::gain`; media first, measured for the alert's follow, then the rest), the tone, the clip and the clicks; the streams' rings advanced, the stale and the played-out freed.
#[allow(clippy::too_many_arguments)]
pub fn period(streams: &mut [Stream; STREAMS], rule: &Rule, follow: &mut Follow, tone: &mut Tone, clip: &mut Clip, clicks: &mut Clicks, feed: &mut Feed, out: &mut [u32], period: usize) -> Mixed {
    // `out` is this turn's frames, at most a period: the service tops the AoC's ring up to its lead in frames (main.rs `play_turn`).
    let per = out.len();
    let mut acc = [[0i32; 2]; PERIOD];
    let acc = &mut acc[..per];
    let mut m = Mixed { underruns: 0, sound: false, click: None, ended: 0 };
    // Media first: its mix as heard is what an alert follows, measured before any other class is in the sum.
    let mut media_sq = 0u64;
    for pass in 0..2 {
        for (slot, s) in streams.iter_mut().enumerate().filter(|(_, s)| s.live && (s.class == MEDIA) == (pass == 0)) {
            let mut g = rule.gain(s);
            if s.class == ALERT && rule.knobs.follow {
                g = (g * follow_share(follow.ms.isqrt(), gain_q15(rule.level))) >> 15;
            }
            let sink = match s.class {
                MEDIA => rule.knobs.media_sink,
                VOICE => rule.knobs.voice_sink,
                // Alerts and alarms always on this device's own speakers (owner: "if my device rings, it should ring ... the device should make the noise and my Tesla should keep playing music").
                _ => ferros_sys::audio::SINK_SPEAKERS,
            };
            let (take, sq) = play(s, acc, g, sink);
            if pass == 0 {
                media_sq += sq;
            }
            // Its own level, as the follow's average (a turn of frames moves it that share of the way); a dry turn pulls it toward silence.
            let turn_ms = if take != 0 { sq / take as u64 } else { 0 };
            let d = (turn_ms as i64 - s.ms as i64) * per as i64 >> FOLLOW_FRAMES_LOG2;
            s.ms = (s.ms as i64 + d) as u64;
            m.sound |= take != 0;
            if take < per {
                // Short after playing: an underrun. Empty and quiet: a dry period, its frames counted to `STALE`.
                if take != 0 && !s.closing {
                    m.underruns += 1;
                }
                if take == 0 && !s.held {
                    s.dry += per as u32;
                }
            }
            // Never with a write held: its writer waits for that reply (`release` answers it first, and the frames then play out).
            if !s.held && ((s.closing && s.fill == 0) || s.dry >= STALE) {
                s.live = false;
                m.ended |= 1 << slot;
            }
        }
        if pass == 0 {
            follow.turn(media_sq / per as u64, per);
        }
    }
    if tone.left != 0 {
        let g = tone.gain as i32;
        let (l, r) = ((tone.mask & LEFT != 0) as i32, (tone.mask & RIGHT != 0) as i32);
        // The fade's length: the period, at most `FADE`.
        let fade = if (period as u32) < FADE { period as u32 } else { FADE };
        let fsh = fade.trailing_zeros();
        for a in acc.iter_mut() {
            if tone.left == 0 {
                break;
            }
            // The envelope in 256ths: rising over the first fade, falling over the last, so the tone starts and stops without the step a cut sine makes (a click).
            let env = (if tone.played < fade { tone.played << 8 >> fsh } else if tone.left <= fade { (tone.left - 1) << 8 >> fsh } else { 1 << 8 }) as i32;
            let v = ((SINE[tone.phase] as i32 * g) >> 15) * env >> 8;
            a[0] += v * l;
            a[1] += v * r;
            tone.phase += 1;
            if tone.phase == SINE.len() {
                tone.phase = 0;
            }
            tone.played += 1;
            tone.left -= 1;
        }
        m.sound = true;
    }
    if clip.left != 0 {
        // SAFETY: REC is written only by the clock thread while recording (mic.rs) and read only here, on the same thread, after the recording has ended.
        let rec = unsafe { &*(&raw const REC) };
        // A clip shorter than a period plays what it has: the count of frames to take, the smaller of two counts.
        let take = if clip.left < per { clip.left } else { per };
        let fade = if period < FADE as usize { period } else { FADE as usize };
        let fsh = fade.trailing_zeros();
        for (j, a) in acc[..take].iter_mut().enumerate() {
            // The same envelope as the tone's: rising over the first fade, falling over the last, counted in the clip's own frames so a short turn does not cut it.
            let done = clip.at + j;
            let left = clip.left - j;
            let env = if done < fade { ((done << 8) >> fsh) as i64 } else if left <= fade { (((left - 1) << 8) >> fsh) as i64 } else { 1 << 8 };
            let v = ((rec[done] as i64 * clip.k) >> 15) * env >> 8;
            a[0] += v as i32;
            a[1] += v as i32;
        }
        clip.at += take;
        clip.left -= take;
        m.sound = true;
    }
    if clicks.left != 0 || clicks.at < BURST {
        let g = clicks.gain as i32;
        for (k, a) in acc.iter_mut().enumerate() {
            if clicks.at == BURST && clicks.left != 0 {
                if clicks.until == 0 {
                    clicks.at = 0;
                    clicks.left -= 1;
                    clicks.until = clicks.spacing;
                    m.click = Some(k);
                } else {
                    clicks.until -= 1;
                }
            }
            if clicks.at < BURST {
                // Rising over the first cycle and falling over the last, so the burst starts and ends at zero.
                let env = if clicks.at < EDGE { clicks.at } else if clicks.at >= BURST - EDGE { BURST - clicks.at } else { EDGE } as i32;
                let v = ((SINE[(clicks.at % SINE.len() as u32) as usize] as i32 * g) >> 15) * env / EDGE as i32;
                a[0] += v;
                a[1] += v;
                clicks.at += 1;
            }
        }
        m.sound = true;
    }
    if feed.on {
        if feed.at == 0 {
            m.click = Some(0);
        }
        let g = feed.gain as i32;
        let (l, r) = ((feed.mask & LEFT != 0) as i32, (feed.mask & RIGHT != 0) as i32);
        for a in acc.iter_mut() {
            if feed.at == feed.len {
                feed.on = false;
                break;
            }
            // SAFETY: `base` is this process's spawn input, `len` samples of it checked against its length where the feed was set (main.rs `bench`), and nothing writes it.
            let x = (unsafe { core::ptr::read_unaligned((feed.base as *const i16).add(feed.at)) }) as i32;
            let v = (x * g) >> 15;
            a[0] += v * l;
            a[1] += v * r;
            feed.at += 1;
        }
        m.sound = true;
    }
    for (o, a) in out.iter_mut().zip(acc.iter()) {
        *o = rail(a[0]) | rail(a[1]) << 16;
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    use ferros_sys::audio::{may_open, Knobs, ALARM, CLASSES, DOWN_DEFAULT, SILENT_DEFAULT, SINK_SPEAKERS, SLEEP_DEFAULT};
    use ferros_sys::{CALLER_ALARM, CALLER_ALERT, CALLER_KIST, SILENT, SOUND, VIBRATE};

    /// A full-scale square of `n` frames, both channels at `amp`, as a kist writes them.
    fn frames(n: usize, amp: i16) -> Vec<u8> {
        let mut v = Vec::with_capacity(n * 4);
        for k in 0..n {
            let a = if k & 1 == 0 { amp } else { -amp };
            v.extend_from_slice(&a.to_le_bytes());
            v.extend_from_slice(&a.to_le_bytes());
        }
        v
    }

    /// A rule at volume `level`, every class on, the knobs at their defaults.
    fn rule(level: u8) -> Rule {
        Rule { level, knobs: Knobs::DEFAULT, on: (1 << CLASSES) - 1 }
    }

    /// The mixer's state for a test: the streams, the follow, and nothing of the service's own sounds.
    struct Bench {
        streams: [Stream; STREAMS],
        follow: Follow,
    }

    impl Bench {
        fn new() -> Bench {
            Bench { streams: [const { Stream::EMPTY }; STREAMS], follow: Follow::QUIET }
        }
        /// A stream of `class` in slot `slot`, its kist's node `node`, its ring 2^12 frames.
        fn open(&mut self, slot: usize, class: u8, node: Node) {
            let _ = self.streams[slot].open([slot as u8; 8], class, alloc::vec![0; 1 << 12], slot as u64 + 1, node);
        }
        /// `turns` periods mixed: the last one's frames.
        fn mix(&mut self, r: &Rule, turns: usize) -> ([u32; PERIOD], Mixed) {
            let mut out = [0u32; PERIOD];
            let mut m = Mixed { underruns: 0, sound: false, click: None, ended: 0 };
            let (mut tone, mut clip, mut clicks, mut feed) = (Tone::NONE, Clip::NONE, Clicks::NONE, Feed::NONE);
            for _ in 0..turns {
                m = period(&mut self.streams, r, &mut self.follow, &mut tone, &mut clip, &mut clicks, &mut feed, &mut out, PERIOD);
            }
            (out, m)
        }
    }

    /// The largest magnitude on each channel of a period's frames.
    fn peaks(out: &[u32]) -> (i32, i32) {
        out.iter().fold((0, 0), |(l, r), &f| (l.max((f as u16 as i16 as i32).abs()), r.max(((f >> 16) as u16 as i16 as i32).abs())))
    }

    /// The volume is the one ceiling: whatever a class's, a kist's and a stream's levels, nothing plays louder than the volume itself, and every node only takes away (docs/AUDIO.md "The level tree").
    #[test]
    fn the_volume_is_the_one_ceiling() {
        for level in [1u8, 96, 191, 223, 255] {
            let full = gain_q15(level);
            for down in [0u8, 1, 8, 16, 128, 255] {
                for kist in [0u8, 3, 16, 255] {
                    for gain in [0u16, 1, 1 << 14, 1 << 15] {
                        let mut r = rule(level);
                        r.knobs.down = [down; CLASSES];
                        let mut s = Stream::EMPTY;
                        let _ = s.open([0; 8], MEDIA, alloc::vec![0; PERIOD], 1, Node { thing: [1; 32], down: kist, muted: false });
                        s.gain = gain;
                        let g = r.gain(&s);
                        assert!(g <= full, "level {level} class {down} kist {kist} gain {gain}: {g} over {full}");
                        // A node further down never plays louder.
                        s.node.down = kist.saturating_add(1);
                        assert!(r.gain(&s) <= g);
                    }
                }
            }
        }
        // Three bytes summed never wrap a shift: the far end of every node is silence.
        assert_eq!(gain_down(255 + 255 + 255), 0);
        assert_eq!(gain_down(0), 1 << 15);
        assert_eq!(gain_down(16), 1 << 14);
    }

    /// An alarm at the same volume is louder than media by the class offset set once (the default, half an octave), and the stream plays at the tree's level.
    #[test]
    fn an_alarm_is_louder_than_media_by_the_offset() {
        let mut b = Bench::new();
        b.open(0, MEDIA, Node::SYSTEM);
        assert!(b.streams[0].put(&frames(1 << 11, 1 << 14)));
        let (out, _) = b.mix(&rule(255), 2);
        let media = peaks(&out).0;
        let mut b = Bench::new();
        b.open(0, ALARM, Node::SYSTEM);
        assert!(b.streams[0].put(&frames(1 << 11, 1 << 14)));
        let (out, _) = b.mix(&rule(255), 2);
        let alarm = peaks(&out).0;
        // Half an octave is 2^(-1/2): 0.707.
        assert_eq!(DOWN_DEFAULT[MEDIA as usize], 8);
        assert!((media as f64 / alarm as f64 - core::f64::consts::FRAC_1_SQRT_2).abs() < 1e-3, "media {media} alarm {alarm}");
        assert_eq!(alarm, 1 << 14);
    }

    /// A muted kist, and a class the rule silences, still have their frames taken (their writers keep time) and play nothing.
    #[test]
    fn muted_and_silenced_take_frames_and_play_nothing() {
        let mut b = Bench::new();
        b.open(0, MEDIA, Node { thing: [7; 32], down: 0, muted: true });
        b.open(1, ALERT, Node::SYSTEM);
        assert!(b.streams[0].put(&frames(PERIOD * 2, 1 << 14)));
        assert!(b.streams[1].put(&frames(PERIOD * 2, 1 << 14)));
        let mut r = rule(255);
        r.on = Knobs::DEFAULT.playing(SILENT, false);
        let (out, m) = b.mix(&r, 1);
        assert_eq!(peaks(&out), (0, 0));
        assert!(m.sound);
        assert_eq!((b.streams[0].fill, b.streams[1].fill), (PERIOD, PERIOD));
    }

    /// Do not disturb is a rule per class, not a mute: silent is alert and media off with voice and alarm on, the sleep rule everything but the alarm, vibrate everything but the alert; the knobs change a rule, never add a state.
    #[test]
    fn the_rules_per_class() {
        let k = Knobs::DEFAULT;
        let bit = |c: u8| class_bit(c);
        assert_eq!(k.playing(SOUND, false), 0b1111);
        assert_eq!(k.playing(VIBRATE, false), bit(MEDIA) | bit(VOICE) | bit(ALARM));
        assert_eq!(k.playing(SILENT, false), bit(VOICE) | bit(ALARM));
        assert_eq!(k.playing(SOUND, true), bit(ALARM));
        assert_eq!(k.playing(SILENT, true), bit(ALARM));
        assert_eq!((SILENT_DEFAULT, SLEEP_DEFAULT), (bit(VOICE) | bit(ALARM), bit(ALARM)));
        // A person who wants a call's voice in do not disturb sets the sleep rule's bit.
        let k = Knobs { sleep: bit(ALARM) | bit(VOICE), ..k };
        assert_eq!(k.playing(SOUND, true), bit(ALARM) | bit(VOICE));
    }

    /// The knobs as the kernel's block holds them: unset (all ones) is each default, and a word no setting can be (a level past 255, a rule past four classes, a sink no build knows) reads as unset, never cut down.
    #[test]
    fn knobs_read_unset_and_out_of_range_as_defaults() {
        let mut w = [u64::MAX; ferros_sys::control::WORDS];
        assert_eq!(Knobs::of(&w), Knobs::DEFAULT);
        let at = |slot: u64| slot as usize;
        w[at(ferros_sys::control::SOUND_DOWN) + ALERT as usize] = 24;
        w[at(ferros_sys::control::SOUND_DOWN)] = 300;
        w[at(ferros_sys::control::SOUND_SILENT)] = 1 << 5;
        w[at(ferros_sys::control::SOUND_VOICE_SINK)] = 1;
        w[at(ferros_sys::control::SOUND_FOLLOW)] = 0;
        let k = Knobs::of(&w);
        assert_eq!(k.down, [DOWN_DEFAULT[0], 24, 0, 0]);
        assert_eq!(k.silent, SILENT_DEFAULT);
        assert_eq!(k.voice_sink, SINK_SPEAKERS);
        assert!(!k.follow);
        // A kernel from before answers no block at all (every word 0): every default, never every class off in silent.
        assert_eq!(Knobs::of(&[0; ferros_sys::control::WORDS]), Knobs::DEFAULT);
        // A new kernel's block with every sound slot set to 0 is a setting: every class at the volume, nothing in silent or sleep.
        let mut z = [u64::MAX; ferros_sys::control::WORDS];
        z[1..10].fill(0);
        assert_eq!(Knobs::of(&z).down, [0; CLASSES]);
        assert_eq!(Knobs::of(&z).silent, 0);
    }

    /// Classes are rights: a kist opens media alone unless granted the class; a process that is no kist is the system's and opens any; a class past the four is none.
    #[test]
    fn classes_are_rights() {
        assert!(may_open(CALLER_KIST, MEDIA));
        assert!(!may_open(CALLER_KIST, ALERT) && !may_open(CALLER_KIST, ALARM) && !may_open(CALLER_KIST, VOICE));
        assert!(may_open(CALLER_KIST | CALLER_ALERT, ALERT) && !may_open(CALLER_KIST | CALLER_ALERT, ALARM));
        assert!(may_open(CALLER_KIST | CALLER_ALARM, ALARM));
        assert!(may_open(0, ALARM) && may_open(0, VOICE));
        assert!(!may_open(0, 4) && !may_open(CALLER_KIST, 4));
    }

    /// The alert follows the music: over silence a quarter of its level, rising with the media's loudness, never reaching its level; C∞ in the media's RMS, so its steps are as small as the media's change.
    #[test]
    fn the_alert_follows_the_media_up_to_its_own_level() {
        let full = gain_q15(255);
        assert_eq!(follow_share(0, full), FOLLOW_FLOOR);
        let mut last = 0;
        for r in (0..=1u64 << 17).step_by(1 << 6) {
            let f = follow_share(r, full);
            assert!(f >= last && f < 1 << 15, "r {r}: {f}");
            // A step of 64 sample units of RMS moves the share by under 2% of the level: no jump anywhere.
            assert!(f - last.min(f) < 1 << 9 || last == 0, "r {r}: {last} to {f}");
            last = f;
        }
        // At the knee, halfway between the floor and the level.
        let k = (full >> FOLLOW_KNEE_LOG2) as u64 + 1;
        let mid = follow_share(k, full);
        assert!((mid as i64 - ((FOLLOW_FLOOR + (1 << 15)) / 2) as i64).abs() < 4);
        // The volume 15 octaves down: the knee 0, still defined.
        assert_eq!(follow_share(0, 0), FOLLOW_FLOOR);
        // Thru the mix: an alert over loud media comes up, over none it stays at a quarter, and neither passes the alert's own level.
        let alert_peak = |media: i16| {
            let mut b = Bench::new();
            b.open(0, MEDIA, Node::SYSTEM);
            b.open(1, ALERT, Node::SYSTEM);
            assert!(b.streams[0].put(&frames(1 << 12, media)));
            let r = rule(255);
            b.mix(&r, 8);
            // The alert's frames alone: media muted for the measuring period, its running loudness kept.
            b.streams[0].node.muted = true;
            assert!(b.streams[1].put(&frames(PERIOD * 2, 1 << 14)));
            b.mix(&r, 1);
            peaks(&b.mix(&r, 1).0).0
        };
        let (quiet, loud) = (alert_peak(0), alert_peak(1 << 14));
        std::println!("the alert over silence {quiet}, over media at half scale {loud}, its level {}", 1 << 14);
        assert!(quiet <= (1 << 14) / 4 + 1 && quiet >= (1 << 14) / 4 - 2, "quiet {quiet}");
        assert!(loud > quiet * 2 && loud < 1 << 14, "loud {loud}");
        // Media is never turned down for it: media's frames with and without an alert beside are the same.
        let media_alone = {
            let mut b = Bench::new();
            b.open(0, MEDIA, Node::SYSTEM);
            assert!(b.streams[0].put(&frames(1 << 11, 1 << 12)));
            b.mix(&rule(255), 2).0
        };
        let mut b = Bench::new();
        b.open(0, MEDIA, Node::SYSTEM);
        b.open(1, ALERT, Node { thing: [1; 32], down: 0, muted: true });
        assert!(b.streams[0].put(&frames(1 << 11, 1 << 12)));
        assert!(b.streams[1].put(&frames(1 << 11, 1 << 14)));
        assert_eq!(b.mix(&rule(255), 2).0, media_alone);
    }

    /// A call's voice on the earpiece is the top speaker alone (the left amplifier), both its channels summed at half; on the speakers, both; alerts and alarms always both.
    #[test]
    fn voice_on_the_earpiece_is_the_left_alone() {
        let mut b = Bench::new();
        b.open(0, VOICE, Node::SYSTEM);
        assert!(b.streams[0].put(&frames(1 << 11, 1 << 14)));
        let (out, _) = b.mix(&rule(255), 2);
        assert_eq!(peaks(&out), (1 << 14, 0));
        let mut r = rule(255);
        r.knobs.voice_sink = SINK_SPEAKERS;
        let (out, _) = b.mix(&r, 2);
        assert_eq!(peaks(&out), (1 << 14, 1 << 14));
        let mut b = Bench::new();
        b.open(0, ALARM, Node::SYSTEM);
        assert!(b.streams[0].put(&frames(1 << 11, 1 << 14)));
        assert_eq!(peaks(&b.mix(&rule(255), 2).0), (1 << 14, 1 << 14));
    }

    /// A gain that changes (a dial, a volume step, a mute, a stream's start) reaches its new value along a smoothstep across the turn: the first frame near the old gain, the last at the new, never past either, so nothing clicks.
    #[test]
    fn a_change_ramps_without_a_step() {
        for (a, b) in [(0u32, 1 << 15), (1 << 15, 0), (1 << 13, 1 << 14)] {
            let n = PERIOD;
            let v: Vec<u32> = (1..=n).map(|k| ramp(a, b, k, n)).collect();
            assert_eq!(*v.last().unwrap(), b);
            let (lo, hi) = (a.min(b), a.max(b));
            assert!(v.iter().all(|&g| g >= lo && g <= hi));
            // Its first and last steps are its smallest: the slope is 0 at both ends (smoothstep's), so two turns joined have no kink.
            let d: Vec<u32> = v.windows(2).map(|w| w[0].abs_diff(w[1])).collect();
            let mid = d[n / 2];
            assert!(d[0] < mid / 16 && d[n - 2] < mid / 16, "{a} to {b}: {} {} {}", d[0], mid, d[n - 2]);
            assert!(v[0].abs_diff(a) < (hi - lo) / 1024 + 1);
        }
        // A stream's first frames rise from silence: its open's fade in.
        let mut b = Bench::new();
        b.open(0, ALARM, Node::SYSTEM);
        assert!(b.streams[0].put(&frames(1 << 11, 1 << 14)));
        let (out, _) = b.mix(&rule(255), 1);
        assert!((out[0] as u16 as i16).abs() < 4);
        assert_eq!((out[PERIOD - 1] as u16 as i16).abs(), 1 << 14);
    }

    /// A stream that closes and plays out is reported ended in that turn, its slot's bit, so its kist's sound mark can end.
    #[test]
    fn an_ended_stream_is_reported() {
        let mut b = Bench::new();
        b.open(3, MEDIA, Node::SYSTEM);
        assert!(b.streams[3].put(&frames(PERIOD, 1)));
        b.streams[3].closing = true;
        let (_, m) = b.mix(&rule(255), 1);
        assert_eq!(m.ended, 1 << 3);
        assert!(!b.streams[3].live);
    }

    /// A frame of Aemulus's sound: 801 frames of four bytes (48000 / 59.92).
    const FRAME: [u8; 801 << 2] = [0; 801 << 2];

    /// Aemulus's ring (2026-11-28): 2^11 frames take two frames' writes in a row, the second without being held.
    #[test]
    fn a_2_11_ring_takes_two_frames() {
        let mut s = Stream::EMPTY;
        let _ = s.open([0; 8], 0, alloc::vec![0; 1 << 11], 1, Node::SYSTEM);
        assert!(s.put(&FRAME));
        assert!(s.put(&FRAME));
        assert!(!s.held);
        assert_eq!(s.room(), (1 << 11) - 2 * 801);
    }

    /// The default ring, the chatter's cause: 2^10 frames cannot take the second frame until a period has played.
    #[test]
    fn the_default_ring_holds_the_second_frame() {
        let mut s = Stream::EMPTY;
        let _ = s.open([0; 8], 0, alloc::vec![0; ferros_sys::audio::RING_DEFAULT], 1, Node::SYSTEM);
        assert!(s.put(&FRAME));
        assert!(!s.put(&FRAME));
    }

    /// A ring opened over a stream's old one hands the old back, and the frames written wrap at the new one's length.
    #[test]
    fn open_hands_back_the_old_ring_and_wraps_at_the_new() {
        let mut s = Stream::EMPTY;
        let _ = s.open([0; 8], 0, alloc::vec![0; 1 << 10], 1, Node::SYSTEM);
        let old = s.open([1; 8], 0, alloc::vec![0; PERIOD], 1, Node::SYSTEM);
        assert_eq!(old.len(), 1 << 10);
        assert_eq!(s.frames(), PERIOD);
        let mut f = [0u8; PERIOD << 2];
        for (k, w) in f.chunks_exact_mut(4).enumerate() {
            w.copy_from_slice(&(k as u32).to_le_bytes());
        }
        s.head = PERIOD - 1;
        assert!(s.put(&f));
        assert_eq!(s.room(), 0);
        assert_eq!(s.ring[PERIOD - 1], 0);
        assert_eq!(s.ring[0], 1);
        assert_eq!(s.ring[PERIOD - 2], (PERIOD - 1) as u32);
    }
}
