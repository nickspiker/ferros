//! Sound out's protocol, its one copy (docs/AUDIO.md; the module's doc is at its `mod` line in lib.rs): the ops, the format, the classes, the level tree's arithmetic, and `Stream` for no_std kists.
//! A file of its own since 2026-11-29 so the audio service's mixer is tested on the host against these very lines (the level tree), with a stub of the syscalls beside it.

use super::{call, control, pref, CALLER_ALARM, CALLER_ALERT, CALLER_KIST, CALLER_VOICE, ERR, PREF_VOLUME};

pub const OPEN: u8 = 0;
pub const WRITE: u8 = 1;
pub const CLOSE: u8 = 2;
pub const GAIN: u8 = 3;
pub const STATE: u8 = 4;
pub const TONE: u8 = 5;
pub const SIGGEN: u8 = 6;
pub const PROBE: u8 = 7;
pub const MIC_LEVELS: u8 = 8;
pub const RECORD: u8 = 9;
/// The bench (2026-11-24, docs/AUDIO.md "The bench"): the sound in a shape of the caller's, a quiet click train or tone, every interrupt measured and, with the capture on, each click found in the microphones. [BENCH, lead, buffer, period's log2, level, count (u16), spacing's log2, flags (bit 0 clicks, bit 1 capture), capture ms, capture width]; held until it ends, the measures on the console.
pub const BENCH: u8 = 10;
/// [KIST][the kist's thing, 32 bytes][down u8][muted u8], from a Settings holder alone (2026-11-29, docs/AUDIO.md "Per-kist dials"): the live streams of that kist take its node's new level at their next period → [0], or [1] for any other caller. The map sends it after the kernel has kept the node (`sound::set`), so a service started later reads the same from the kernel at each OPEN (`caller_node`).
pub const KIST: u8 = 12;
/// [LEVELS], from a Settings holder alone (2026-11-29): held until the next `LEVELS_FRAMES` have played, then → [0][n u8][n × ([the kist's thing 32][its level u16: the running RMS of what it plays, after its whole tree, 32767 full scale])], a record a kist with a stream live; answered at once with n 0 when nothing plays (the caller then waits for the rights' doorbell, which rings when a kist's sound mark begins, never asks again on a clock). A second caller replaces the first, which is answered [1].
pub const LEVELS: u8 = 13;
/// What `LEVELS` waits for between two answers: 2^12 frames, 85 ms, counted in frames played (the hardware's clock).
pub const LEVELS_FRAMES: u32 = 1 << 12;
/// A `LEVELS` record's bytes.
pub const LEVELS_REC: usize = 34;
/// [MIC_STREAM] on `mic` (2026-11-26): the capture published into the microphone mailbox (ferros_mailbox `mic`, its 1 ms periods at 32 bits) for the holders of its view → [0] streaming, [1] refused (no view held, the microphones would not start, or they run in another shape for the meter). Ask it after opening the view; it stops by itself once no process holds a view (the kernel's mark, fact 90), so giving the view back is the stop, and a reader that ends takes its share with it.
pub const MIC_STREAM: u8 = 11;

/// The built-in microphones the service captures (husky's three, ids 0-2), and the recording's length: 2^17 frames, 2.7 s, one microphone, kept in the service's memory only and gone once played.
pub const MICS: usize = 3;
pub const RECORD_FRAMES: usize = 1 << 17;

/// `TONE`'s channels: the left amplifier (cs35l41@0, the frame's first sample), the right (cs35l41@1, the second).
pub const LEFT: u8 = 1 << 0;
pub const RIGHT: u8 = 1 << 1;
/// WHY a ceiling on the test tone (AGENT.md rule 0): the amplifiers run in bypass, without their speaker protection firmware (docs/AUDIO.md "Speaker protection"), so nothing between a sample and the cone limits its excursion or its coil's heat but the level. The first session's limit is four octaves (24 dB) under full scale, 191 (AUDIO.md "Verification" step 2: "Never above 191 in the first session"); a full scale sine held on an unprotected micro speaker is the one way this test could damage the device. The service refuses a level past it (never cuts it down), so a caller's mistake is said, not played.
pub const TONE_MAX: u8 = 191;
/// The tone's own bound in periods when a caller holds it (the Developer page: while the finger is down): 1024 periods, 5.5 s, counted by the hardware. WHY a bound: a caller that dies between its start and its stop never sends the stop, and an unprotected speaker must not play on for it.
pub const TONE_HOLD: u16 = 1 << 10;
/// `REPORT`'s length, and its bits (cs35l41.h:667-698): IRQ1_STATUS1's power-up done and its errors (the amplifier or the boost shorted, over temperature, the boost's over and under voltage), IRQ1_STATUS3's PLL lock.
pub const REPORT: usize = 17;
pub const PUP_DONE: u32 = 1 << 24;
pub const ERRORS: u32 = 1 << 31 | 1 << 8 | 1 << 17 | 1 << 6 | 1 << 7;
pub const PLL_LOCK: u32 = 1 << 1;

/// The classes on `OPEN` (2026-11-29, docs/AUDIO.md "The level tree"; owner: "Four on audio sounds good"), a typed byte as the class always was. A class is a role, not an app: each its own level under the volume (`control::SOUND_DOWN`), its own rule in silent and do not disturb (`control::SOUND_SILENT`, `SOUND_SLEEP`), its own sink.
/// Music, games, clips: the implicit right's class, the default.
pub const MEDIA: u8 = 0;
/// A notification, a ring, a system sound: the `alert` right's; silenced by vibrate, silent and do not disturb; always on the device's own speakers; its level follows the media's loudness up to its own (`follow`).
pub const ALERT: u8 = 1;
/// A call's far end: the `voice` right's; on the earpiece unless the speaker is picked (`control::SOUND_VOICE_SINK`); plays in silent.
pub const VOICE: u8 = 2;
/// An alarm, the timer's end: the `alarm` right's; plays thru silent and do not disturb; always on the device's own speakers.
pub const ALARM: u8 = 3;
/// How many classes there are.
pub const CLASSES: usize = 4;

/// A class's bit in a mask (the rules, `STATE`'s classes playing, `sound::playing`).
pub const fn class_bit(class: u8) -> u8 {
    1 << class
}

/// Whether a caller whose `caller` holds are `holds` may open a stream of `class` (2026-11-29): a process that is no kist is the system's own and opens any; a kist opens media with the implicit right, and each other class only with its right granted (ferros_kist `ALERT`, `ALARM`, `VOICE`; the kernel's `CALLER_ALERT`, `CALLER_ALARM`, `CALLER_VOICE`). A class past the four is no class.
pub fn may_open(holds: u64, class: u8) -> bool {
    let need = match class {
        MEDIA => 0,
        ALERT => CALLER_ALERT,
        VOICE => CALLER_VOICE,
        ALARM => CALLER_ALARM,
        _ => return false,
    };
    holds & CALLER_KIST == 0 || holds & need == need
}

/// Where a class plays (`control::SOUND_MEDIA_SINK`, `SOUND_VOICE_SINK`): this device's speakers, both amplifiers; or the earpiece, the top speaker alone (the left amplifier, cs35l41@0, found by the sweep: docs/AUDIO.md "The microphones' places, measured").
pub const SINK_SPEAKERS: u8 = 0;
pub const SINK_EARPIECE: u8 = 1;

/// The level tree's defaults while nothing is kept (`control::UNSET`), sixteenths of an octave under the volume a class: media half an octave (3 dB) under, so an alarm or an alert at the same volume is that much louder than the music (the owner's "louder than media by a ratio set once"); a call's voice, alerts and alarms at the volume itself.
pub const DOWN_DEFAULT: [u8; CLASSES] = [1 << 3, 0, 0, 0];
/// The rules' defaults (owner, 2026-11-28): silent is alert and media off with voice and alarm on; the sleep rule (do not disturb) is everything off but the alarm.
pub const SILENT_DEFAULT: u8 = class_bit(VOICE) | class_bit(ALARM);
pub const SLEEP_DEFAULT: u8 = class_bit(ALARM);
/// Vibrate's rule, not a setting: every class but the alert, which buzzes instead (the haptics driver's).
pub const VIBRATE_RULE: u8 = !class_bit(ALERT) & ((1 << CLASSES) - 1);
/// The most a node takes away, sixteenths of an octave: 255, about 96 dB, as good as off (a dial's left end). Past it a kept word is no level (the document can be stored from the bridge) and is read as unset.
pub const DOWN_MOST: u8 = 255;

/// The sound's knobs as the kernel's control block holds them (`super::controls(control::SOUND)`), read once a turn by the service and by the Sound page.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Knobs {
    /// Each class's level under the volume, sixteenths of an octave (`DOWN_DEFAULT` unset).
    pub down: [u8; CLASSES],
    /// The classes that play in silent and in do not disturb, a bit each.
    pub silent: u8,
    pub sleep: u8,
    /// Where media and a call's voice play (`SINK_*`).
    pub media_sink: u8,
    pub voice_sink: u8,
    /// Whether an alert follows the media's loudness (`follow`).
    pub follow: bool,
}

impl Knobs {
    pub const DEFAULT: Knobs = Knobs { down: DOWN_DEFAULT, silent: SILENT_DEFAULT, sleep: SLEEP_DEFAULT, media_sink: SINK_SPEAKERS, voice_sink: SINK_EARPIECE, follow: true };

    /// The block's words read, each unset or out of its range at its default. WHY the ranges (rule 0, external input): the words come from the settings document, which can be stored from the bridge; a level past `DOWN_MOST`, a rule naming a class past the four, or a sink no build knows is no setting, and is read as never set, never cut down to one.
    pub fn of(words: &[u64; control::WORDS]) -> Knobs {
        let mut k = Knobs::DEFAULT;
        // A kernel from before answers no sound block (`super::controls` gives every word 0 for a link it does not have): every default, as if nothing were kept. A kernel that has the block never answers all zero, its slots past the sound's being unset (all ones).
        if words[1..].iter().all(|&w| w == 0) {
            return k;
        }
        for c in 0..CLASSES {
            let w = words[control::SOUND_DOWN as usize + c];
            if w <= DOWN_MOST as u64 {
                k.down[c] = w as u8;
            }
        }
        let mask = |w: u64, d: u8| if w < 1 << CLASSES { w as u8 } else { d };
        k.silent = mask(words[control::SOUND_SILENT as usize], SILENT_DEFAULT);
        k.sleep = mask(words[control::SOUND_SLEEP as usize], SLEEP_DEFAULT);
        // Media has one sink today, this device's speakers: the field is typed and kept so a car or a USB device joins it later.
        k.media_sink = if words[control::SOUND_MEDIA_SINK as usize] == SINK_SPEAKERS as u64 { SINK_SPEAKERS } else { Knobs::DEFAULT.media_sink };
        k.voice_sink = match words[control::SOUND_VOICE_SINK as usize] {
            0 => SINK_EARPIECE,
            1 => SINK_SPEAKERS,
            _ => Knobs::DEFAULT.voice_sink,
        };
        k.follow = words[control::SOUND_FOLLOW as usize] != 0;
        k
    }

    /// The classes that play now: every one in the sound mode `SOUND`, vibrate's rule in vibrate, the silent rule in silent, and with do not disturb on, only what both its rule and the mode's let thru (the identity's do not disturb is the sleep rule: owner, 2026-11-28, "a sleep rule is everything off but the alarm"). `mode` is preference 39 (`super::SOUND`, `VIBRATE`, `SILENT`), `dnd` do not disturb.
    pub fn playing(&self, mode: u8, dnd: bool) -> u8 {
        let all = (1 << CLASSES) - 1;
        let by_mode = match mode {
            super::SOUND => all,
            super::VIBRATE => VIBRATE_RULE,
            _ => self.silent,
        };
        if dnd { by_mode & self.sleep } else { by_mode }
    }
}

/// The value `voice_sink` keeps for a sink (`control::SOUND_VOICE_SINK`: 0 the earpiece, 1 the speakers).
pub fn voice_sink_word(sink: u8) -> u64 {
    (sink == SINK_SPEAKERS) as u64
}

/// Frames a second, channels, and bytes a frame.
pub const RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
pub const FRAME_BYTES: usize = 4;
/// The service's period, the unit the hardware frees: 256 frames, 5.3 ms.
pub const PERIOD: usize = 1 << 8;
/// A stream's ring when its `OPEN` names none: four periods, 2^10 frames, 21.3 ms, the latency-sensitive default for voice and alerts. An opener asks for its own as a log2 (`OPEN`'s third byte, `open_ring`).
pub const RING_DEFAULT_LOG2: u8 = 10;
pub const RING_DEFAULT: usize = 1 << RING_DEFAULT_LOG2;
/// The most frames one write carries: a call's message is at most 4096 bytes (the kernel's copy), less the op and the handle.
pub const WRITE_MAX: usize = (4096 - 9) / FRAME_BYTES;

/// The volume's level when the preference was never set: two octaves under full scale.
pub const DEFAULT_LEVEL: u8 = 255 - (2 << 4);

/// round(2^15 · 2^(-k/16)), k = 0..15: the fraction of an octave below full scale, for `gain_q15`.
const OCTAVE_16THS: [u32; 16] = [32768, 31379, 30048, 28774, 27554, 26386, 25268, 24196, 23170, 22188, 21247, 20347, 19484, 18658, 17867, 17109];

/// A level (1-255; 0 stands for `DEFAULT_LEVEL`) as a gain, 2^15 for full scale: (255 - level) 16ths of an octave down, the whole octaves a shift and the rest from the table.
pub fn gain_q15(level: u8) -> u32 {
    let l = if level == 0 { DEFAULT_LEVEL } else { level };
    gain_down(255 - l as u32)
}

/// `down` sixteenths of an octave under full scale as a gain, 2^15 for full scale: the level tree's sum (the volume's distance from the top, the class's, the kist's) in one table read and one shift, so the mix multiplies once a stream however deep the tree.
/// WHY `checked_shr` (rule 0): the sum of three bytes reaches 764 sixteenths, 47 whole octaves, and a shift of a u32 by 32 or more is no number (a panic in a debug build, the shift taken mod 32 in a release one: 2^15 >> 32 would come back as 2^15, full scale, from a node turned all the way down). Past 15 octaves the table's value (under 2^16) shifted is 0 already, so the None that a shift past the word gives is the same 0: silence, never a wrap.
pub fn gain_down(down: u32) -> u32 {
    OCTAVE_16THS[(down & 15) as usize].checked_shr(down >> 4).unwrap_or(0)
}

/// The device's volume as set (preference 46).
pub fn level() -> u8 {
    match pref(PREF_VOLUME) {
        0 => DEFAULT_LEVEL,
        l => l,
    }
}

/// An open stream: its handle, and the shape the service gave it.
pub struct Stream {
    pub handle: [u8; 8],
    pub rate: u32,
    pub period: u16,
    pub ring: u32,
}

/// Open a stream of `class` on the `audio` endpoint `cap`, its ring the service's default (`RING_DEFAULT`); None when refused.
pub fn open(cap: u64, class: u8) -> Option<Stream> {
    open_with(cap, &[OPEN, class])
}

/// Open a stream of `class` whose ring holds 2^`ring_log2` frames (at least a `PERIOD`, under 2^32); None when refused. The ring given is the reply's (`Stream::ring`).
pub fn open_ring(cap: u64, class: u8, ring_log2: u8) -> Option<Stream> {
    open_with(cap, &[OPEN, class, ring_log2])
}

fn open_with(cap: u64, m: &[u8]) -> Option<Stream> {
    let mut r = [0u8; 19];
    let n = call(cap, m, &mut r);
    if n != 19 || r[0] != 0 {
        return None;
    }
    let mut handle = [0u8; 8];
    handle.copy_from_slice(&r[1..9]);
    Some(Stream { handle, rate: u32::from_le_bytes([r[9], r[10], r[11], r[12]]), period: u16::from_le_bytes([r[13], r[14]]), ring: u32::from_le_bytes([r[15], r[16], r[17], r[18]]) })
}

impl Stream {
    /// Frames out (left, right, left, right …; at most `WRITE_MAX` frames, so `2 * WRITE_MAX` samples, and at most the stream's `ring`): returns once all are in the ring, with the room left; None for a handle the service no longer knows (open again) or a write longer than the ring.
    pub fn write(&self, cap: u64, samples: &[i16]) -> Option<u32> {
        let mut m = [0u8; 4096];
        m[0] = WRITE;
        m[1..9].copy_from_slice(&self.handle);
        let n = samples.len() & !1;
        for (k, s) in samples[..n].iter().enumerate() {
            m[9 + 2 * k..11 + 2 * k].copy_from_slice(&s.to_le_bytes());
        }
        let mut r = [0u8; 5];
        let got = call(cap, &m[..9 + 2 * n], &mut r);
        (got == 5 && r[0] == 0).then(|| u32::from_le_bytes([r[1], r[2], r[3], r[4]]))
    }

    /// The stream's own gain (32768 unity).
    pub fn gain(&self, cap: u64, gain: u16) -> bool {
        let mut m = [0u8; 11];
        m[0] = GAIN;
        m[1..9].copy_from_slice(&self.handle);
        m[9..11].copy_from_slice(&gain.to_le_bytes());
        let mut r = [0u8; 1];
        call(cap, &m, &mut r) == 1 && r[0] == 0
    }

    /// Closed: what the ring holds still plays.
    pub fn close(self, cap: u64) -> bool {
        let mut m = [0u8; 9];
        m[0] = CLOSE;
        m[1..9].copy_from_slice(&self.handle);
        let mut r = [0u8; 1];
        call(cap, &m, &mut r) != ERR && r[0] == 0
    }
}