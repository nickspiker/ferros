//! ahau: the attest screen (Claude memories/ferros_attest_os_level.md; the capsule the owner named, Māori "I, me"). The first thing on the glass at boot: init starts it before the map, at the system level, so it covers everything until the person proves who they are by typing their handle on the honeycomb keyboard. Then its window goes and the map is there.
//!
//! The derivation is ihi's, computed here without std (ahau_core): the identity seed is BLAKE3 over vsf's `x` encoding of the handle, byte-exact for every character the keyboard can type. Nothing of the identity is written to disk: the seed and proof are handed to the identity service (fgtw) in RAM (op 4), and the device is recognised as its identity's only once the client folds the public chain and finds this device a member (owner, 2026-10-28: "sand on the beach with no keys anywhere and it's all derived from the handle and the ira"). The one exception is opt-in: `device.unlock_at_boot` stores the seed so the device unlocks without the handle being typed — a stolen device then holds the identity. It is not switched here (owner, 2026-10-29: the attest screen carries no toggle); wherever it is switched on must say so.
//!
//! - Default: the handle is typed each boot. Its proof (ihi's memory-hard proof, 24.9 MB of scratch, 17 rounds) is derived, the seed and proof go to the identity service (fgtw) in RAM, and the client looks the identity up. A member unlocks; a fleet to join asks its person to confirm before anything is sent, then says to hold the two devices together (or touch this one on the other's Fleet page), the words only on asking; a free handle is minted.
//! - Opt-in (unlock at boot): the seed is stored, the client loads it from the vault at boot, and the screen unlocks as soon as the client reports membership, with no handle typed.
//! - A kept tag (AUTH.md "Attest with a tag"; owner, 2026-11-05 and 2026-11-11): while the entry is up, a tag kept from settings held to the device attests in place of the handle. The NFC driver hands its UID here (a held call, `tag_thread`), the kernel opens the seed it sealed for that tag and unlocks, and the rest is a typed handle's.
//!
//! The handle shows as it is typed: it is a name the person proves, not a password (owner, 2026-10-27: "this is NOT a password"). A wrong one stays on screen to be corrected; the bar's left key clears it. Minting a new identity asks for the handle a second time, shown as typed like the first, the first cleared so a typo is not simply copied (owner, 2026-10-27: "you only do that once"); clear during the second goes back to the first. The buffer is wiped once attest succeeds.
//!
//! After attest this process stays, its window gone, as the device's keyboard (WINDOWS.md "The keyboard"): for words the identity service wants typed (the Fleet page), and as the system keyboard for the app in front, or for the deck when a field of its own has focus and no app is in front (the WiFi page's passphrase), which asks the display for it as a text field gains focus. Then the same keys, docked at the screen's bottom at the input level, each stroke typed thru the display to the one that asked (ops 69 to 71), nothing typed kept here.
//!
//! The scratch is this process's own .bss (25 MiB): the entry's header (`ferrosRT`, ferros_rt's) tells the kernel how much zeroed memory follows the code, so the arc holds it (payload.ld).
//!
//! The keyboard is the device's layout (`device.layout`, ferros_sys::PREF_LAYOUT: Dvorak unless set), which the last identity to attest leaves on the device (SETTINGS.md). There is no switch on this screen (owner, 2026-10-29: the room went to the mark); the layout is set from the identity's settings or `diag pref`, and the keyboard follows it.
//!
//! A first entry is not a claim (2026-10-28, after it let a person in under a handle that already had a fleet): the handle's roots go into the vault and the identity service (fgtw) looks the identity up, its fleet's devices nearby first and fgtw.org last (photon docs/pairing-v2.md, peers-are-fgtw.md). A fleet: once its person confirms on this device (nothing of the join is sent before), this device joins it, by NFC or a touch on a fleet device's Fleet page, its pairing words shown only when asked for (owner, 2026-11-22). No fleet anywhere: the permanence warning, the handle again, and the client mints the genesis. Nothing answering: nothing is decided, and the screen waits while the client keeps looking. There is no way past the screen but a bind or a mint (owner, 2026-11-04, of the "go on" that let a person in mid-join: "I do not see a point. seems like another security nightmare"); `back` returns to the entry.
//!
//! Grant slots: 0 console, 1 display (use), 2 touch (use), 3 its surface, 4 the vault scope `ahau.`, 5 the vault scope `fgtw.`, 6 the ira key, 7 settings, 8 the identity service, fgtw (use), 9 the identity unlock right, 10 a second surface (the keyboard's back buffer), 11 the GPU service (use), 12 its block of the layer arena (32 MiB, its own), 13 use wlan, 14 use nfc (attest with a tag).
#![no_std]
#![no_main]

extern crate alloc;

use core::alloc::{GlobalAlloc, Layout};
use ferros_sys::{call, cap, console, exit, freq, now, sleep_until, window};
use honeycomb::{Event, Key, Keyboard, Touch, Touches};

/// Typing at the blinkey: `c` into the text bytes `t` (`n` of them, `chars` characters) at byte `at`, the bytes after it moved up. Nothing at `limit` characters (MAX_CHARS for a handle, WORD_CHARS for words), nor when the bytes would not fit the buffer. Returns where the blinkey goes: after `c`.
fn insert_at(t: &mut [u8; TEXT_BYTES], n: &mut usize, chars: &mut usize, at: usize, c: char, limit: usize) -> usize {
    let mut b = [0u8; 4];
    let e = c.encode_utf8(&mut b).as_bytes();
    // WHY the byte check: words allow WORD_CHARS characters and a character is up to four bytes, more than the buffer holds; past its end the copy below would panic. A handle (MAX_CHARS × 4 bytes) always fits.
    if *chars >= limit || *n + e.len() > TEXT_BYTES {
        return at;
    }
    t.copy_within(at..*n, at + e.len());
    t[at..at + e.len()].copy_from_slice(e);
    *n += e.len();
    *chars += 1;
    at + e.len()
}

/// Delete at the blinkey: the character before byte `at` out of the handle bytes, the bytes after it moved down and the freed tail wiped. Returns where the blinkey goes: where that character began.
fn delete_before(t: &mut [u8; TEXT_BYTES], n: &mut usize, chars: &mut usize, at: usize) -> usize {
    if at == 0 {
        return 0;
    }
    // Back to the character's lead byte (the handle is UTF-8: one comes before any continuation byte).
    let mut s = at - 1;
    while t[s] & 0xC0 == 0x80 {
        s -= 1;
    }
    t.copy_within(at..*n, s);
    let gone = at - s;
    for b in t[*n - gone..*n].iter_mut() {
        unsafe { core::ptr::write_volatile(b, 0) };
    }
    *n -= gone;
    *chars -= 1;
    s
}

const S_DISPLAY: u64 = 1;
const S_TOUCH: u64 = 2;
const S_SURF: u64 = 3;
/// The vault scope `ahau.` (identity class, AUTH.md): `proof`, the unlocked identity's handle proof once computed here.
const S_AHAU: u64 = 4;
/// The vault scope `fgtw.` (identity class): the identity service's, where the roots go when unlock-at-boot keeps them.
const S_FGTW: u64 = 5;
const S_SETTINGS: u64 = 7;
/// The ira key: per-purpose keys derived from the device's ira (here the attest mark's salt).
const S_IRA: u64 = 6;
/// The attest mark's pixels as tapuwae renders them (tapuwae::pack16: the surface's own 16-bit gamma-2 light, white = Q14, coverage in the top 16 bits), drawn by the mark's own thread and blitted at every redraw after; its side is FRESH_SIDE.
/// 2²⁰ pixels holds a mark of radius up to 510 (side 2r + 4): w/3 on panels up to 1530 wide.
static mut FRESH: [u64; 1 << 20] = [0; 1 << 20];
static mut FRESH_SIDE: usize = 0;
/// Where the mark stands: PENDING while its thread renders (the screen shows nothing there yet), READY once FRESH holds it, RING when there is none (no ira key, a panel too wide) and the drawn ring stands in.
static FRESH_STATE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(PENDING);
const PENDING: u64 = 0;
const READY: u64 = 1;
const RING: u64 = 2;
/// A board as drawn untinted, its rows from `kb.top` to `kb.bottom`, the bar's foot at its lowest (owner, 2026-10-29: a mask and an index to fill): each pixel's grey (one channel: it is all grey), its key (`Keyboard::tint_index`; 0 off the keys, where the weight is 0), and how much of its key's tint it takes (Q14): whole on the key and its edge (at or below the key's grey), none on the label (at its grey, LABEL) and off the keys, in between across the label's anti-aliased edge, so the labels stay white.
/// 2²⁰ + 2¹⁸ pixels: the 1344-wide board is 788 rows since its foot follows the app's circle down to the screen's bottom (owner, 2026-11-07; 1059072 pixels, past 2²⁰), and this holds 975 of them.
const BOARD_PIXELS: usize = (1 << 20) + (1 << 18);
struct Board {
    base: [u16; BOARD_PIXELS],
    weight: [u16; BOARD_PIXELS],
    index: [u8; BOARD_PIXELS],
    /// Each pixel's see-through part, 0 opaque to 255 clear (the display's working transparency, Q14, in eighths of a byte): the keys' edges and the gaps between them, through which the words under the keyboard show (`words`).
    clear: [u8; BOARD_PIXELS],
}
const NO_BOARD: Board = Board { base: [0; BOARD_PIXELS], weight: [0; BOARD_PIXELS], index: [0; BOARD_PIXELS], clear: [0; BOARD_PIXELS] };
/// Two boards kept (owner, 2026-11-01: copy and tint): the one on show and the one a held key will leave, or the other case, so a shift, a letter or a lift is one tint pass and a copy, with no label drawn. A board missing is drawn once into the slot not on show (`Ahau::board`); `Ahau::boards` says which board each slot holds.
static mut BOARDS: [Board; 2] = [NO_BOARD; 2];
/// What a board's untinted pixels follow: its layout, what its keys show (the letters, or a page of symbols: `Keyboard::face`), upper case or not, the bar's left key's label. The shift key's own look (off, once, lock) is drawn over it at every paint.
type BoardKey = (usize, usize, bool, &'static str, &'static str);

/// The space key's word stands for all the bar's words: they change together, with the language.
fn board_key(kb: &Keyboard) -> BoardKey {
    (kb.layout, kb.face(), kb.shift != honeycomb::Shift::Off, kb.left, kb.bar[honeycomb::B_SPACE])
}

/// The mark thread's work: the grants (for its console line), the radius and the salt, set before it starts; and its stack.
static mut FRESH_JOB: (u64, usize, [u8; 32]) = (0, 0, [0; 32]);
/// The device is bound to an identity: the mark is the attest button (tapuwae `Look::attest()`, `render_button_pack16`) of the handle as typed, not the free device's Mandelbrot (owner, 2026-11-04: the third of tapuwae's marks, designed in tools/attest-mark as "the device bonded to an identity" and never wired here). Drawn from the device's sealed salt and the typed text alone: the owner sees their own picture form as they type their handle, a swapped device or a fake screen cannot draw it, and nothing on the locked device says whose it is.
static mut BONDED: bool = false;
/// The last lift's stages in microseconds (retint, board, tint pass, present), for its console line while the lift's lag is looked at.
static mut LIFT_US: [u64; 4] = [0; 4];
/// Keys type at the press (owner, 2026-11-05: "try 2 and then maybe go to 1"): the handle, the keys' rainbow and the mark move at the press, and a finger sliding off types the key all the same. False: the mark renders a preview at the press and the lift types it (a slide-off then leaves the handle as it was).
const COMMIT_AT_PRESS: bool = true;

static mut FRESH_STACK: [u8; 1 << 16] = [0; 1 << 16];
/// The bonded button's helpers: three more threads on the worker cores, each drawing every fourth row of a pass (tapuwae `render_button_pack16`'s row share), the mark's thread the remaining share. The fresh mark redraws only its components, a quarter of the disc (159k of 630k pixels at 900 px), where the ball is 85 % of it (538k) at the same cost a sample, so one core that kept up with the fresh mark is about four short of the ball (1.0 to 1.4 s a pass alone, 2026-11-04).
const HELPERS: usize = 3;
static mut HELP_STACKS: [[u8; 1 << 16]; HELPERS] = [[0; 1 << 16]; HELPERS];
/// How many helpers run: spawned in order at the mark's start, stopping at the first refused, so their shares (1..=HELPERS_UP) are always contiguous.
static HELPERS_UP: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// A pass for the helpers: HELP_JOB moves on once HELP_PASS holds its arguments; HELP_DONE counts the helpers through with it, HELP_STOPPED that one of them gave it up for a newer handle.
static HELP_JOB: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static HELP_DONE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static HELP_STOPPED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// The pass: the handle's placement (on the mark thread's stack, which outlives the pass, since that thread waits for every helper before it returns), fine (4 × 4) or not, its generation, the mark's side.
static mut HELP_PASS: (*const tapuwae::Params, bool, u64, usize) = (core::ptr::null(), false, 0, 0);
/// What the helpers' job is: 0 a pass (HELP_PASS), 1 J(c)'s address points for the handle's placement (HELP_EXTENT).
static HELP_KIND: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
/// The placement's c and its points (on the mark thread's stack, which waits for every helper before it goes on): each thread fills every (helpers + 1)-th point from its share.
static mut HELP_EXTENT: ((f64, f64), *mut [(f64, f64); tapuwae::EXTENT_POINTS]) = ((0., 0.), core::ptr::null_mut());
/// Which pixels of FRESH hold any of a component (tapuwae::render_fresh's mask): what a new handle redraws.
static mut FRESH_MASK: [u64; (1 << 20) / 64] = [0; (1 << 20) / 64];
/// The mark's two maps (tapuwae::FreshCell, 8 bytes a sample): where the masked pixels' samples fall in the set, worked out once, so a new handle costs the balls' shading alone. Independent, so the coarse pass is a sixteenth of the fine one at boot too: the coarse map, a pixel's centre (2¹⁸ cells, 2 MiB, for the 900 px mark's 171 643 masked pixels); the fine map, 4 × 4 a pixel, filled by the first fine pass to reach each (3·2²⁰ cells, 24 MiB, for 2.75 M). Past either tapuwae works the rest out again.
static mut FRESH_COARSE: [tapuwae::FreshCell; 1 << 18] = [[0; 4]; 1 << 18];
static mut FRESH_MAP: [tapuwae::FreshCell; 3 << 20] = [[0; 4]; 3 << 20];
/// The handle as published for the mark (bytes, length), under FRESH_LOCK; FRESH_GEN counts publications, FRESH_DONE is one past the generation of the last finished frame (0 = none yet).
static mut FRESH_TEXT: ([u8; 4 * MAX_CHARS], usize) = ([0; 4 * MAX_CHARS], 0);
static FRESH_LOCK: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static FRESH_GEN: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static FRESH_DONE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// The generation the last finished frame drew (FRESH_DONE_GEN), and the generation of the handle as typed (SHOW_GEN): the screen puts up only a frame of the typed handle, so a preview drawn while a finger is down waits for the lift, and one the finger slid off never shows.
static FRESH_DONE_GEN: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static SHOW_GEN: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// fgtw's endpoint (payloads/fgtw, the identity service): op 1 its state and, while joining, its pairing words; op 2 mint.
const S_FGTW_EP: u64 = 8;

/// The identity service is asked from two threads of its own, never from the screen's (owner, 2026-11-10: "a blinking attest button and a frozen cursor when I hit attest"): a call waits as long as fgtw's pass does, and a pass took 3 s while it minted binding requests, so the screen froze with it. The map had the same fault the same day (its `fgtw_poller`).
/// The session's roots for op 4 (seed, proof), written by the screen before it moves ROOTS_GEN on; `roots_thread` hands each generation over and sets ROOTS_TAKEN to it once fgtw took it.
static mut ROOTS: [u8; 64] = [0; 64];
static ROOTS_GEN: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static ROOTS_TAKEN: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static mut ROOTS_STACK: [u8; 1 << 15] = [0; 1 << 15];
static mut CLIENT_STACK: [u8; 1 << 15] = [0; 1 << 15];

/// The identity service as `client_thread` last read it: its state byte (op 1), its pairing words while joining, this device's name in the fleet (op 19, while joining), and the roots generation fgtw held when it was read (a copy read before the latest roots says nothing about them).
#[derive(Clone, Copy)]
struct ClientCopy {
    roots: u64,
    state: u8,
    /// Whether any identity holds this device, as the service heard from the network before a handle was typed (fgtw op 48): 0 not known, 1 none, 2 one does.
    holder: u8,
    words: [u8; 512],
    words_len: usize,
    name: [u8; 48],
    name_len: usize,
}
/// The copy under a sequence count (odd while it is written; it moves only when the service rang).
static CLIENT_SEQ: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static mut CLIENT_COPY: ClientCopy = ClientCopy { roots: 0, state: 0, holder: 0, words: [0; 512], words_len: 0, name: [0; 48], name_len: 0 };

/// Waits for fgtw to answer: it starts once the space is open and may restart, and no doorbell exists for a server coming up, so a refused call is made again after a wait that doubles from a sixty-fourth of a second to a second (the one timer on these threads, and why).
fn absent_wait(absent: &mut u64) {
    sleep_until(now() + *absent);
    if *absent < freq() {
        *absent <<= 1;
    }
}

/// The identity service's state byte (its op 1), waited for however long it takes to answer: init starts it once a person is unlocked, which at a boot that unlocked is about when this screen starts, and its device keys take some 600 ms before it serves (the Pro, b970).
/// Its first answer already says whether it holds roots: it reads what it keeps before it serves anything (fgtw `load`).
fn service_state(grants: u64) -> u8 {
    let svc = cap(grants, S_FGTW_EP);
    let mut absent = freq() >> 6;
    loop {
        let mut out = [0u8; 600];
        let n = ferros_sys::call_live(svc, &[1], &mut out);
        if n != ferros_sys::ERR && n != ferros_sys::NOTHING && n >= 1 {
            return out[0];
        }
        absent_wait(&mut absent);
    }
}

/// A copy of the roots on this process's stack overwritten in a way the compiler keeps, then a compiler fence, as `roots_thread` wipes its own: the screen's copies of a seed or proof once handed on.
fn scrub(b: &mut [u8]) {
    for x in b.iter_mut() {
        unsafe { core::ptr::write_volatile(x, 0) };
    }
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
}

/// Hands each new generation of the session's roots to fgtw (op 4), sleeping on ROOTS_GEN between, so the screen never waits on the hand-over.
extern "C" fn roots_thread(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let svc = cap(grants, S_FGTW_EP);
    let mut absent = freq() >> 6;
    loop {
        let g = ROOTS_GEN.load(Ordering::Acquire);
        if g == ROOTS_TAKEN.load(Ordering::Acquire) {
            ferros_sys::wait_world(&ROOTS_GEN, g, 0);
            continue;
        }
        let mut m = [0u8; 65];
        m[0] = 4;
        m[1..].copy_from_slice(unsafe { &*(&raw const ROOTS) });
        // Written again while copied: the newer roots are the ones to hand.
        if ROOTS_GEN.load(Ordering::Acquire) != g {
            continue;
        }
        let mut out = [0u8; 16];
        let n = ferros_sys::call_live(svc, &m, &mut out);
        // Taken when the reply says so (its state byte first, 0 while it holds no identity). Any reply at all is not enough: from 2026-10-28 to 2026-11-04 fgtw ignored the message (it wanted 69 bytes), still replied, and the roots were counted as handed.
        if n == ferros_sys::ERR || n == ferros_sys::NOTHING || n < 1 || out[0] == 0 {
            absent_wait(&mut absent);
            continue;
        }
        absent = freq() >> 6;
        // Taken: the roots overwritten here, the message's copy and the screen's (owner, 2026-11-17: the keys held by the kernel alone; ahau kept them for the whole run). Not when newer roots came meanwhile: those are the next to hand.
        for b in m.iter_mut() {
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        if ROOTS_GEN.load(Ordering::Acquire) == g {
            for b in unsafe { (*(&raw mut ROOTS)).iter_mut() } {
                unsafe { core::ptr::write_volatile(b, 0) };
            }
        }
        core::sync::atomic::compiler_fence(Ordering::SeqCst);
        ROOTS_TAKEN.store(g, Ordering::Release);
        ferros_sys::wake(&ROOTS_TAKEN, 1);
    }
}

/// fgtw's doorbell (op 21), held from the first roots on: answered when what it watches changes (its state, the fleet, the space), and only then is op 1 (and op 19 while joining) read and the copy published. Nothing on a timer but `absent_wait`.
extern "C" fn client_thread(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let svc = cap(grants, S_FGTW_EP);
    // Followed from the start: before a handle is typed the service says whether an identity holds this device (`holder`), which the first line reads.
    let mut c = ClientCopy { roots: 0, state: 0, holder: 0, words: [0; 512], words_len: 0, name: [0; 48], name_len: 0 };
    // u32::MAX is never a count fgtw has given, so the first call is answered at once.
    let mut count = u32::MAX;
    let mut absent = freq() >> 6;
    loop {
        let mut m = [21u8, 0, 0, 0, 0];
        m[1..].copy_from_slice(&count.to_le_bytes());
        let mut r = [0u8; 4];
        // An fgtw without the doorbell answers op 21 as its state (a byte or two), never four bytes: treated as absent.
        if ferros_sys::call_live(svc, &m, &mut r) != 4 {
            absent_wait(&mut absent);
            continue;
        }
        absent = freq() >> 6;
        count = u32::from_le_bytes(r);
        c.roots = ROOTS_TAKEN.load(Ordering::Acquire);
        let mut out = [0u8; 600];
        let n = ferros_sys::call_live(svc, &[1], &mut out);
        if n == ferros_sys::ERR || n == ferros_sys::NOTHING || n < 2 {
            continue;
        }
        // WHY the mins: the reply's length is the service's word; the words are kept only as far as both buffers reach.
        let n = (n as usize).min(out.len());
        let k = (n - 2).min(c.words.len());
        c.state = out[0];
        // An identity service from before op 48 answers it as its state, two bytes or more: only the one byte is taken.
        let mut h = [0u8; 4];
        if ferros_sys::call_live(svc, &[48], &mut h) == 1 {
            c.holder = h[0];
        }
        c.words[..k].copy_from_slice(&out[2..2 + k]);
        c.words_len = k;
        c.name_len = 0;
        // The name while joining, confirmed (1) or not yet (11).
        if c.state == 1 || c.state == 11 {
            let n = ferros_sys::call_live(svc, &[19], &mut c.name);
            if n != ferros_sys::ERR && (1..=48).contains(&(n as usize)) {
                c.name_len = n as usize;
            }
        }
        CLIENT_SEQ.fetch_add(1, Ordering::AcqRel);
        unsafe { *(&raw mut CLIENT_COPY) = c };
        CLIENT_SEQ.fetch_add(1, Ordering::AcqRel);
    }
}

/// The copy `client_thread` last published and its sequence count, read whole (again if it was being written); None when it has not moved from `seen`.
fn client_take(seen: u32) -> Option<(u32, ClientCopy)> {
    use core::sync::atomic::Ordering;
    loop {
        let s0 = CLIENT_SEQ.load(Ordering::Acquire);
        if s0 == seen {
            return None;
        }
        let v = unsafe { *(&raw const CLIENT_COPY) };
        if s0 & 1 == 0 && CLIENT_SEQ.load(Ordering::Acquire) == s0 {
            return Some((s0, v));
        }
    }
}

/// The network page's list comes from a thread of its own (`wlan_thread`), never a call from the screen (owner, 2026-11-10: no scan button, the list filling as networks are found). NET_WANT: 0 while the page is closed, else which opening of it this is (NET_OPENS counts them), so a list from an earlier opening is never shown.
static NET_WANT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static NET_OPENS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// The list as the WiFi driver last answered (SCAN's reply: [scanning, count, networks...]) and its length, under a sequence count (odd while it is written).
static NETS_SEQ: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static mut NETS_COPY: ([u8; 1 << 11], usize) = ([0; 1 << 11], 0);
static mut WLAN_STACK: [u8; 1 << 15] = [0; 1 << 15];

/// The WiFi driver's WATCH (payloads/pcie1 op 7), held while the network page is open: answered when the list changes (a network found, a scan begun or ended), and a WATCH with nothing new starts the driver's next scan, so it scans only while this page waits. The driver answering "the last" (joined: it scans no more) ends the watch for this opening.
extern "C" fn wlan_thread(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let svc = cap(grants, S_WLAN);
    let mut count = u32::MAX;
    let (mut opened, mut done) = (0u64, 0u64);
    let mut absent = freq() >> 6;
    loop {
        let w = NET_WANT.load(Ordering::Acquire);
        if w == 0 || w == done {
            ferros_sys::wait_world(&NET_WANT, w, 0);
            continue;
        }
        // A new opening: u32::MAX is never a count the driver has given, so its first WATCH is answered at once with the list as it stands.
        if w != opened {
            opened = w;
            count = u32::MAX;
        }
        let mut m = [7u8, 0, 0, 0, 0];
        m[1..].copy_from_slice(&count.to_le_bytes());
        let mut out = [0u8; 1 << 11];
        let n = ferros_sys::call_live(svc, &m, &mut out);
        // The driver not serving the page yet (its chip coming up, or a join running) or one without WATCH (a reply of no bytes).
        if n == ferros_sys::ERR || n == ferros_sys::NOTHING || n < 7 {
            absent_wait(&mut absent);
            continue;
        }
        absent = freq() >> 6;
        count = u32::from_le_bytes([out[0], out[1], out[2], out[3]]);
        if out[4] == 0 {
            done = w;
        }
        // The page closed (or opened again) while the call was held: this list is not that page's.
        if NET_WANT.load(Ordering::Acquire) != w {
            continue;
        }
        // WHY the min: the reply's length is the driver's word; the list is kept only as far as the buffer took it.
        let k = (n as usize).min(out.len()) - 5;
        NETS_SEQ.fetch_add(1, Ordering::AcqRel);
        unsafe {
            let c = &mut *(&raw mut NETS_COPY);
            c.0[..k].copy_from_slice(&out[5..5 + k]);
            c.1 = k;
        }
        NETS_SEQ.fetch_add(1, Ordering::AcqRel);
    }
}

/// The list `wlan_thread` last published and its sequence count, read whole (again if it was being written); None when it has not moved from `seen`.
fn nets_take(seen: u32) -> Option<(u32, ([u8; 1 << 11], usize))> {
    use core::sync::atomic::Ordering;
    loop {
        let s0 = NETS_SEQ.load(Ordering::Acquire);
        if s0 == seen {
            return None;
        }
        let v = unsafe { *(&raw const NETS_COPY) };
        if s0 & 1 == 0 && NETS_SEQ.load(Ordering::Acquire) == s0 {
            return Some((s0, v));
        }
    }
}
/// Grant slot 9: the identity unlock right (SYS_UNLOCK, AUTH.md): the person's space opens from the seed, before the proof.
const S_UNLOCK: u64 = 9;
/// Slot 14: use nfc (payloads/nfc), for attest with a tag (AUTH.md; owner, 2026-11-11: "have NFC be on if the screen is on at the attest and have that NFC locked capsule for easy handle entry"). An older init, or a kernel restart before 2026-11-24 (every approve's attest screen), leaves it empty: the tag thread says so once and ends, and the screen is as before.
const S_NFC: u64 = 14;

/// Attest with a tag: `tag_thread` holds the NFC driver's TAG (op 9) while TAG_WANT is set (the attest screen's entry is up) and publishes each unlock tag's UID it is answered with (bytes, length) under TAG_SEQ (odd while written); the screen's loop takes it as it takes `client_thread`'s copy, nothing asked on a timer. The screen off stops the driver's discovery, so nothing is read in the dark.
static TAG_WANT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);
static TAG_SEQ: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static mut TAG_UID: ([u8; 10], usize) = ([0; 10], 0);
static mut TAG_STACK: [u8; 1 << 14] = [0; 1 << 14];

extern "C" fn tag_thread(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    // No slot 14 (an init or a kernel restart that hands no `use nfc`): said once, and the thread ends; asking again could never succeed.
    // Until 2026-11-24 the call failed at once and was asked again every second for as long as the screen stood: the kernel restarted the attest screen without the slot (every approve), so a tag read nothing there.
    // SAFETY: the grant count is the u32 the kernel writes at the grants offset + G#200 (ferros_sys::cap), in this process's own arc.
    let granted = unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + grants + 0x200) as *const u32) } as u64;
    if granted <= S_NFC {
        console(grants, b"ahau: no NFC slot granted (slot 14, use nfc): a tag cannot attest here; the handle typed still does\n");
        ferros_sys::thread_exit(0);
    }
    let nfc = cap(grants, S_NFC);
    let mut absent = freq() >> 6;
    loop {
        let w = TAG_WANT.load(Ordering::Acquire);
        if w == 0 {
            ferros_sys::wait_world(&TAG_WANT, 0, 0);
            continue;
        }
        let mut uid = [0u8; 10];
        match call(nfc, &[9], &mut uid) {
            // WHY the lengths: the reply's length is the driver's word; only an unlock tag's UID (7 or 10 bytes) is one.
            n @ (7 | 10) => {
                absent = freq() >> 6;
                TAG_SEQ.fetch_add(1, Ordering::AcqRel);
                unsafe { *(&raw mut TAG_UID) = (uid, n as usize) };
                TAG_SEQ.fetch_add(1, Ordering::AcqRel);
            }
            // The call failed (no driver behind the slot: it ended while holding the call): asked again after the doubling wait `absent_wait` gives, since no doorbell exists for a driver coming up.
            ferros_sys::ERR => absent_wait(&mut absent),
            // Let go (op 10: the settings page's, or this screen's own as it closes): asked again at once while still wanted.
            _ => absent = freq() >> 6,
        }
    }
}

/// Touches that landed on the attest screen while its entry was empty, counted: each a doorbell for the NFC driver to make sure its chip still reads tags (op 11, `probe_thread`). A person who held a tag and saw nothing touches the screen, and the next hold reads; nothing is asked on a timer (2026-11-17: after hours at the attest screen a tag read nothing, the driver believing discovery ran).
static TAG_PROBE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static mut PROBE_STACK: [u8; 1 << 14] = [0; 1 << 14];

/// Rings the NFC driver's PROBE (op 11) once for every move of TAG_PROBE, however many touches it counted meanwhile, so the screen's loop only counts and never waits on a call.
extern "C" fn probe_thread(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let nfc = cap(grants, S_NFC);
    let mut rung = 0u64;
    loop {
        let c = TAG_PROBE.load(Ordering::Acquire);
        if c == rung {
            ferros_sys::wait_world(&TAG_PROBE, c, 0);
            continue;
        }
        rung = c;
        ferros_sys::nfc::probe(nfc);
    }
}

/// The UID `tag_thread` last published and its sequence count; None when it has not moved from `seen`.
fn tag_take(seen: u32) -> Option<(u32, ([u8; 10], usize))> {
    use core::sync::atomic::Ordering;
    loop {
        let s0 = TAG_SEQ.load(Ordering::Acquire);
        if s0 == seen {
            return None;
        }
        let v = unsafe { *(&raw const TAG_UID) };
        if s0 & 1 == 0 && TAG_SEQ.load(Ordering::Acquire) == s0 {
            return Some((s0, v));
        }
    }
}
/// The keyboard's doorbell as `keyboard_thread` last heard it (display op 69, WINDOWS.md "The keyboard"): the display's count shifted up one, bit 0 whether an app wants the keyboard. The hosting loop waits on it; nothing asks on a timer.
static KEYS_WANT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static mut KEYS_STACK: [u8; 1 << 14] = [0; 1 << 14];

/// Holds the display's keyboard watch (op 69) from attest on, publishing each answer into KEYS_WANT and waking the hosting loop. A display that ended holding the call fails it once, and the next call waits for the display after it; a display without the op, or one that refuses (this process not the system's), fails every call: two failures in a row end the watch, and the keyboard is never shown.
extern "C" fn keyboard_thread(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let display = cap(grants, S_DISPLAY);
    // u32::MAX is never a count the display has given, so the first watch is answered at once with how things stand.
    let mut seen = u32::MAX;
    let mut failed = false;
    loop {
        let Some((count, wanted)) = window::keyboard_watch(display, seen) else {
            if failed {
                console(grants, b"ahau: the display has no keyboard watch for this process; no system keyboard\n");
                ferros_sys::thread_exit(0);
            }
            failed = true;
            seen = u32::MAX;
            continue;
        };
        failed = false;
        seen = count;
        KEYS_WANT.store((count as u64) << 1 | wanted as u64, Ordering::Release);
        ferros_sys::wake(&KEYS_WANT, 1);
    }
}

/// Slot 10: a second surface, the keyboard's back buffer: a board that a key's tap will redraw (shift, a page, a layout) is drawn there whole while the finger is down and copied in at the lift (`prepare`), as the mark's frame is rendered ahead by its thread. Without it the lift redrew the board in place, 59 ms (2026-11-01: draw 14, the key map 37, the tint 8), and the shift showed a few frames late.
const S_BACK: u64 = 10;
/// Slots 11 and 12: the GPU service (`use gpu`) and the layer arena, where the mark's quick pass is drawn on the GPU (GPU.md, "The resident service, and the attest mark's path"). Without them (after a jump, no GPU service) the quick pass stays on the CPU.
const S_GPU: u64 = 11;
const S_LAYERS: u64 = 12;
/// The layer arena through its handle (SANDBOX.md "Handles"), the only way a masked ahau reaches it: every access `base + (offset & mask)`, offsets into the arena. Until 2026-11-11 ahau reached the arena by pointer (`dma` + offset), and the masked build masks a pointer into ahau's own arc (`and x26, xN, x27`): the kernel's words, the stage and both outputs landed 96 MiB and more into its 128 MiB arc, over its own statics (the first ARCS boot's fault at arc offset G#760_0000 was GPU_OUT2's start there), while the GPU service ran whatever the real arena held at GPU_CODE and the screen showed ahau's own arc as the GPU's output. After a scrubbed reset that is zeros: CS_FAULT G#C51 (INSTR_INVALID_ENC) on the Pro, 2026-11-11, and the GPU's queue wedged.
type Arena = ferros_sys::Handle<S_LAYERS>;
/// The WiFi driver's `wlan` (init's slot 44): the network page's SCAN, JOIN and STATUS (pcie1, ATTEST-UI.md "WiFi connect").
const S_WLAN: u64 = 13;
/// The GPU's view of ahau's own block of the layer arena (32 MiB, the kernel's to give: GPU-KISTS.md plan step 1, 2026-11-12; ferros_sys::gpu ARENA_VA): the kernel's words at its start, the quick pass's pixels from 1 MiB. Offsets are into the block (until 2026-11-12 into the whole arena, ahau's part from 32 MiB).
const ARENA_VA: u64 = ferros_sys::gpu::ARENA_VA;
const GPU_CODE: usize = 0;
const GPU_OUT: usize = 1 << 20;
/// The GPU's second output, past the fine passes' sums (11 MiB, 16 bytes a staged pixel): the passes alternate between the two, so the screen shows one while the GPU writes the other.
const GPU_OUT2: usize = 22 << 20;
/// Where the mark is drawn from (`draw_mark`): 0 for FRESH (the CPU drew it), else the arena offset of the GPU output the last pass landed in (GPU_OUT or GPU_OUT2, never 0). No copy out of the arena (1.3 ms a pass for a 900 px mark, 2026-11-05), and no frame showing a pass half written.
static MARK_FRONT: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// The GPU output the next pass writes: whichever of the two the screen is not showing.
fn gpu_back() -> usize {
    if MARK_FRONT.load(core::sync::atomic::Ordering::Acquire) == GPU_OUT { GPU_OUT2 } else { GPU_OUT }
}

/// The surfaces through their handles (SANDBOX.md, "Handles"): the screen draws into `BUF`, a frame-sized buffer in its own arc, and presents the rows it touched through the shown surface's handle, so the same binary runs native and masked and the drawing code (honeycomb, tapuwae, the pills) never holds a pointer outside the arc. Text is the display's to draw, into a surface it knows: the rows go to that surface first (`put_rows`), the text is asked for, and the rows come back (`get_rows`) before anything more is drawn over them. The second surface stays a display surface for that, reached through its own handle. Labels the keyboard draws are recorded while it draws and asked for after the rows are presented, or the presenting would wipe them.
type Front = ferros_sys::Handle<S_SURF>;
type BackS = ferros_sys::Handle<S_BACK>;
static mut BUF: [u64; (32 << 20) / 8] = [0; (32 << 20) / 8];
/// A recorded label: x, baseline, size, value, the text and its length.
static mut LABELS: [(i64, i64, u16, u16, [u8; 32], usize); 256] = [(0, 0, 0, 0, [0; 32], 0); 256];
static mut NLABELS: usize = 0;
/// The system keyboard's surround tops (`Ahau::surround`): the (layout, face) they were worked out for (the keys' outline is the same for every one: worked out once), and four a column, for a panel up to 2¹¹ pixels wide (husky 1344, akita 1080; a wider one panics at the index, a bug to see).
static mut SURROUND: (Option<(usize, usize)>, [[i64; 4]; 1 << 11]) = (None, [[0; 4]; 1 << 11]);
/// The longest handle the screen takes, in characters.
const MAX_CHARS: usize = 64;
/// The entry's buffer, in bytes: a handle (MAX_CHARS characters of up to four bytes) or a newcomer's 23 pairing words (WORD_CHARS).
const TEXT_BYTES: usize = 1 << 9;
/// The most characters of words typed for the identity service (its pairing words: 23 voca words of at most 18 letters with spaces between).
const WORD_CHARS: usize = (1 << 9) - (1 << 6);
/// Grey working values: the mark, the prompt, the status line (gamma 2, white = Q14).
const MARK: u64 = 9000;
const TEXT: u16 = 16384;
const QUIET: u16 = 7000;
/// A warning label's red (owner, 2026-12-10: "a red warning label about why"): half of white in the red lane alone, the text on it the full white.
const WARN: u64 = 1 << 13;
/// VSF RGB's primary green (0, 1, 0) as a working pixel (gamma 2, white Q14, green in bits 16-31): the bound screen's background (owner, 2026-11-10: "background should change from black to VSF primary green at (0.,1.,0.)").
const GREEN: u64 = 16384 << 16;
/// The update's bar (`update_screen`): its track the grey of a button at rest, its fill the mark's.
const BAR_TRACK: u64 = 2600;
const BAR_FILL: u64 = MARK;
/// The update's bell's word (ferros_sys::BELL_UPDATE): the kernel writes a count into it at each move of an approved update's write and wakes what waits there. Whether the kernel took it (one from before 2026-12-09 has no such bell and writes its own line on the glass).
static UPDATE_BELL: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static UPDATE_HEARD: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// A pill under a finger (the network page's rows and buttons): about twice the brightest pill at rest.
const PRESSED: u64 = 1 << 13;
/// The flat dark grey behind the network picked on the network page.
const SELECTED: u64 = 1 << 11;

ferros_sys::entry!(ahau_main);

/// The handle proof's scratch and nothing else: a bump allocator over a zeroed static, whose last allocation can be given back (the proof's one buffer, so a second derivation fits).
#[repr(C, align(64))]
struct Heap([u8; 25 << 20]);
static mut HEAP: Heap = Heap([0; 25 << 20]);
static mut HEAP_NEXT: usize = 0;

struct Bump;

unsafe impl GlobalAlloc for Bump {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        unsafe {
            let base = (&raw mut HEAP) as usize;
            let start = (base + HEAP_NEXT + l.align() - 1) & !(l.align() - 1);
            if start + l.size() > base + (25 << 20) {
                return core::ptr::null_mut();
            }
            HEAP_NEXT = start + l.size() - base;
            start as *mut u8
        }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe {
            let base = (&raw mut HEAP) as usize;
            if p as usize + l.size() == base + HEAP_NEXT {
                HEAP_NEXT = p as usize - base;
            }
        }
    }
}

#[global_allocator]
static ALLOC: Bump = Bump;

/// The heap as it stands, and back to it: everything allocated between is dropped by then (the GPU compile, a keystroke's graph and words; a bump heap that never went back would run out after a dozen handles).
/// Who has the heap: 0 no one, 1 the mark's GPU compile (gpu_quick), 2 the handle proof, 3 a vault document built or read (`with_heap`). A mark and reset around the compile must not span the proof's buffer, and the proof's 24.9 MB must not find the compile's pieces in the way.
static HEAP_USE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
/// Whether the last pass was drawn on the GPU, for its console line.
static GPU_DREW: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn heap_mark() -> usize {
    unsafe { HEAP_NEXT }
}
fn heap_reset(m: usize) {
    unsafe { HEAP_NEXT = m };
}

/// `f` with the heap held (HEAP_USE 3: a vault document built or read, ferros_kept's) and given back as it was after: whatever `f` allocated is gone by then, so it hands back only what lives on the stack. Waits for a GPU compile or the proof to finish with the heap first.
fn with_heap<R>(f: impl FnOnce() -> R) -> R {
    while HEAP_USE.compare_exchange(0, 3, core::sync::atomic::Ordering::Acquire, core::sync::atomic::Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
    let mark = heap_mark();
    let r = f();
    heap_reset(mark);
    HEAP_USE.store(0, core::sync::atomic::Ordering::Release);
    r
}

// ferros_sys keeps Eagle time's rate without vsf (`eagle_now`, the documents' stamp): the two must be the one definition.
const _: () = assert!(ferros_sys::EAGLE_OSCILLATIONS_PER_SECOND == vsf::OSCILLATIONS_PER_SECOND);

/// A 32-byte value of the identity's space `ahau.` from its document (ferros_kept::secret: the handle proof `hP`, the wallpaper seed `hb`); None when absent, refused or not that document.
fn read_secret(grants: u64, kind: ferros_kept::secret::Kind, key: &[u8]) -> Option<[u8; 32]> {
    let mut b = [0u8; 1 << 8];
    let n = ferros_sys::store_get(cap(grants, S_AHAU), key, &mut b)?;
    // WHY: the vault says the whole length and copies at most the buffer; a longer value is not one of these documents, and reading past the copy would be the buffer's end.
    if n > b.len() {
        return None;
    }
    with_heap(|| ferros_kept::secret::parse(kind, &b[..n]))
}

/// A 32-byte value kept in `ahau.` as its document; true when the vault took it.
fn keep_secret(grants: u64, kind: ferros_kept::secret::Kind, key: &[u8], value: &[u8; 32]) -> bool {
    with_heap(|| ferros_kept::secret::build(kind, value, ferros_sys::eagle_now()).is_some_and(|doc| ferros_sys::store_set(cap(grants, S_AHAU), key, &doc)))
}

/// ahau's region of the layer arena, past the quick pass's pixels (GPU_OUT, 6.5 MB): the circle's staged coordinates and the fine passes' sums.
const GPU_STAGE: usize = 8 << 20;
const GPU_SUMS: usize = 11 << 20;
/// How many pixels the stage holds for the size it was staged at (0: not staged yet), and that size.
static mut STAGED: (usize, usize) = (0, 0);

/// One kernel through the GPU service: compiled by `make` with the heap held (HEAP_USE) and given back after, its words into ahau's region of the arena, its uniforms `addrs` then the kernel's constants. False when there is no service receiving (after a jump, or still booting the GPU), the proof holds the heap, or the job did not finish.
/// The last GPU run's compile and job times (µs), for the mark's console line.
static GPU_COMPILE_US: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static GPU_JOB_US: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// The last quick pass's other parts (µs): the handle's parameters, the stage (0 when it was already made), the whole GPU call.
static GPU_PARTS_US: [core::sync::atomic::AtomicU64; 3] = [const { core::sync::atomic::AtomicU64::new(0) }; 3];

/// The page's form with its constants apart, from here on (the recorder tapuwae records thru is this one).
#[cfg(target_arch = "wasm32")]
fn valhall_loose() {
    valhall::ssa::wgsl::loose(true);
}

fn gpu_run(grants: u64, what: &str, addrs: &[u64], groups: u32, make: impl FnOnce() -> tapuwae::gpu::Compiled) -> bool {
    if HEAP_USE.compare_exchange(0, 1, core::sync::atomic::Ordering::Acquire, core::sync::atomic::Ordering::Relaxed).is_err() {
        return false;
    }
    let mark = heap_mark();
    let t0 = now();
    // On a page (docs/TOKA.md, the demo build) the kernel's constants stay out of its shader's text, so the browser compiles three shaders for every handle and pass and not one for each (valhall ssa/wgsl.rs `loose`).
    #[cfg(target_arch = "wasm32")]
    valhall_loose();
    let k = make();
    GPU_COMPILE_US.store(ferros_sys::us_since(t0), core::sync::atomic::Ordering::Relaxed);
    // Into the arena through its handle: a pointer store lands in ahau's own arc under the mask (`Arena`).
    // What the service loads: the kernel's Valhall words; on a page its page form in their place, and the shader's text handed to the page's GPU under its key, as wallgen hands its own.
    #[cfg(not(target_arch = "wasm32"))]
    let words = &k.words;
    #[cfg(target_arch = "wasm32")]
    let words = {
        ferros_sys::gpu::shader(k.page[1], k.wgsl.as_bytes());
        &k.page
    };
    Arena::write_words(GPU_CODE as u64, words);
    // A run (ferros_gpuq::request `run_head`: the preload word with bit 15 for 64 registers, the code's place and its word count whole, the grid, the uniforms' count), then its uniforms, then [n u8]["ahau"][n u8][the kernel's name] (payloads/gpu `label`: a failure says whose job it was).
    let mut msg = [0u8; ferros_sys::gpu::request::RUN_HEAD + 8 * 16 + 2 + 32];
    let nu = addrs.len() + k.consts.len();
    ferros_sys::gpu::request::run_head(&ferros_sys::gpu::request::Code { preload: 0x1000u16 | if k.regs64 { 0x8000 } else { 0 }, at: GPU_CODE as u64, words: words.len() as u64 }, (groups, 1), nu as u8, &mut msg);
    for (i, a) in addrs.iter().chain(k.consts.iter()).enumerate() {
        msg[ferros_sys::gpu::request::RUN_HEAD + 8 * i..ferros_sys::gpu::request::RUN_HEAD + 8 + 8 * i].copy_from_slice(&a.to_le_bytes());
    }
    let mut len = ferros_sys::gpu::request::RUN_HEAD + 8 * nu;
    for name in [&b"ahau"[..], what.as_bytes()] {
        msg[len] = name.len() as u8;
        msg[len + 1..len + 1 + name.len()].copy_from_slice(name);
        len += 1 + name.len();
    }
    drop(k);
    heap_reset(mark);
    HEAP_USE.store(0, core::sync::atomic::Ordering::Release);
    let mut reply = [1u8, 0, 0, 0, 0];
    let n = ferros_sys::call_live(cap(grants, S_GPU), &msg[..len], &mut reply);
    GPU_JOB_US.store(u32::from_le_bytes([reply[1], reply[2], reply[3], reply[4]]) as u64, core::sync::atomic::Ordering::Relaxed);
    n != ferros_sys::ERR && reply[0] == 0
}

/// The circle's stage for radius `r` in ahau's region of the arena, made once per size: every pixel the passes draw (tapuwae::gpu::button_stage); the frame zeroed with it, since no pass writes outside the circle. Returns how many pixels it holds.
fn ensure_stage(r: usize) -> usize {
    if unsafe { STAGED.1 } != r {
        let side = 2 * r + 4;
        // Both outputs zeroed (no pass writes outside the circle); the screen back on FRESH until a pass lands at this size.
        MARK_FRONT.store(0, core::sync::atomic::Ordering::Release);
        for out in [GPU_OUT, GPU_OUT2] {
            Arena::fill64(out as u64, (side * side) as u64, 0);
        }
        let mut n = 0usize;
        tapuwae::gpu::button_stage(r as f32, |i| {
            Arena::write32((GPU_STAGE + 4 * n) as u64, i);
            n += 1;
        });
        unsafe { STAGED = (n, r) };
    }
    unsafe { STAGED.0 }
}

/// Whether a block of the layer arena is granted: its handle names a region (the pair is zero when not, SANDBOX.md "Handles"). WHY the size: the handle masks every offset by the region's size, so in a region smaller than the 32 MiB ahau's offsets assume (GPU_OUT2's frame ends past 28 MiB) they would wrap onto one another without a fault.
fn arena_granted() -> bool {
    Arena::len() >= 32 << 20
}

/// The bonded button's quick pass on the GPU: tapuwae's own shading recorded through valhall (tapuwae::gpu), run by the GPU service into the output of ahau's region of the layer arena the screen is not showing (side x side pack16 words, as render_button_pack16 writes them), which it shows from then (MARK_FRONT). False when the GPU did not draw it: the CPU draws it then.
fn gpu_quick(grants: u64, r: usize, p: &tapuwae::Params) -> bool {
    if !arena_granted() {
        return false;
    }
    // Over the circle's stage only: nothing outside it is computed (~22 % of the square).
    let t = now();
    let staged = ensure_stage(r);
    GPU_PARTS_US[1].store(ferros_sys::us_since(t), core::sync::atomic::Ordering::Relaxed);
    let t = now();
    let back = gpu_back();
    if !gpu_run(grants, "quick", &[ARENA_VA + back as u64, ARENA_VA + GPU_STAGE as u64], staged.div_ceil(16) as u32, || tapuwae::gpu::button_quick_staged_kernel(r as f32, p, &tapuwae::Look::attest())) {
        return false;
    }
    GPU_PARTS_US[2].store(ferros_sys::us_since(t), core::sync::atomic::Ordering::Relaxed);
    MARK_FRONT.store(back, core::sync::atomic::Ordering::Release);
    true
}

/// The handle's placement (tapuwae `Params::new_placed`), J(c)'s address points (half its work) shared with the helpers when they run: each thread fills every (helpers + 1)-th point, this one share 0, then it waits for them all. The same points in the same slots, so the same placement.
fn placed(salt: &[u8; 32], text: &str) -> tapuwae::Params {
    let up = HELPERS_UP.load(core::sync::atomic::Ordering::Acquire);
    if up == 0 {
        return tapuwae::Params::new_placed(salt, text, true);
    }
    tapuwae::Params::new_placed_with(salt, text, true, &mut |c, pts| {
        let at: *mut [(f64, f64); tapuwae::EXTENT_POINTS] = pts;
        HELP_DONE.store(0, core::sync::atomic::Ordering::Relaxed);
        unsafe { HELP_EXTENT = (c, at) };
        HELP_KIND.store(1, core::sync::atomic::Ordering::Release);
        HELP_JOB.fetch_add(1, core::sync::atomic::Ordering::Release);
        ferros_sys::wake(&HELP_JOB, up);
        for i in (0..tapuwae::EXTENT_POINTS).step_by(1 + up as usize) {
            unsafe { (*at)[i] = tapuwae::extent_point(c, i as u32) };
        }
        loop {
            let d = HELP_DONE.load(core::sync::atomic::Ordering::Acquire);
            if d >= up {
                break;
            }
            ferros_sys::wait(&HELP_DONE, d, 0);
        }
    })
}

/// The bonded button's 4 x 4 pass on the GPU as 16 distinct passes over the circle's staged coordinates (owner, 2026-11-05; tapuwae::gpu::button_fine_kernel): each pass one more sample a pixel, its frame published as it stands, so the mark sharpens pass by pass; a newer handle leaves between passes (each ~16 ms). After pass 15 the pixels are the CPU's 4 x 4. False when it stopped for a newer handle or the GPU could not run a pass.
fn gpu_fine_passes(g: u64, frames: &mut u64) -> bool {
    let (grants, r, salt) = unsafe { FRESH_JOB };
    let side = 2 * r + 4;
    if !arena_granted() {
        return false;
    }
    let staged = ensure_stage(r);
    let mut text = [0u8; 4 * MAX_CHARS];
    let n = with_fresh_text(|t, n| {
        text[..n].copy_from_slice(&t[..n]);
        n
    });
    let p = placed(&salt, core::str::from_utf8(&text[..n]).unwrap_or(""));
    for b in text.iter_mut() {
        unsafe { core::ptr::write_volatile(b, 0) };
    }
    let t0 = now();
    for m in 0..16u32 {
        if FRESH_GEN.load(core::sync::atomic::Ordering::Acquire) != g {
            return false;
        }
        let back = gpu_back();
        let addrs = [ARENA_VA + back as u64, ARENA_VA + GPU_STAGE as u64, ARENA_VA + GPU_SUMS as u64];
        if !gpu_run(grants, "fine", &addrs, staged.div_ceil(16) as u32, || tapuwae::gpu::button_fine_kernel(r as f32, &p, &tapuwae::Look::attest(), m)) {
            return false;
        }
        MARK_FRONT.store(back, core::sync::atomic::Ordering::Release);
        *frames += 1;
        FRESH_DONE_GEN.store(g, core::sync::atomic::Ordering::Release);
        FRESH_DONE.store(*frames, core::sync::atomic::Ordering::Release);
    }
    let mut l = Line::new();
    let _ = core::fmt::Write::write_fmt(&mut l, format_args!("ahau: attest mark cleared up ({side} px, 16 passes) in {} ms on the GPU\n", ferros_sys::us_since(t0) / 1000));
    console(grants, l.as_bytes());
    true
}

/// What the screen is waiting for.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// No identity in hand: the entry.
    Fresh,
    /// The roots are with the identity service (fgtw), which is looking the identity up.
    /// No mode holds the seed (2026-11-17): it is the identity service's alone once handed over.
    Looking,
    /// The join confirmed (identity service state 1): the screen says how to finish it, the two devices held together (NFC) with the other's Fleet page open, or this device touched on that page and then its green Add (BLE). The pairing words stay hidden behind "Not in range? Show words to copy/paste or dictate" (`words_open`; owner, 2026-11-22: shoulder surfing). The screen closes when the fleet binds the device.
    Join,
    /// A member selected this device (identity service state 10: its Fleet page's button or an NFC tap, `bind_select`), or the fleet bound it (state 2), and the fleet key has not come yet: the whole screen VSF RGB primary green, the selecting device's name when it is a select, nothing to type. The member's person presses Add once they see it green.
    Bound,
    /// No fleet holds the handle: the permanence warning, and the handle again to mint.
    Mint,
    /// No fleet device and no fgtw.org answer: nothing decided, the client keeps looking.
    Grey,
    /// fgtw.org's chain for the handle is another identity's: enter starts over.
    Wrong,
    /// fgtw.org refused the binding request: this device is in another identity's fleet (fgtw verdict 9). Enter starts over.
    Owned,
    /// After attest, the keyboard for words the identity service wants typed (the Fleet page, fgtw ops 15 and 16): 1 a newcomer's pairing words, 2 a person's handle, 3 the name the person gives them. Nothing of the person's own handle is ever typed here: what needs it is approved on the attest screen itself (`approve`).
    Words(u8),
    /// The removal approved (ahau_core::approve::REMOVE_DEVICE): the roots handed to the identity service, which is waited for until it holds the identity as a member, then asked to remove this device (fgtw op 33) with the seed and proof of the handle typed at the approve.
    Removing,
    /// After an approve's removal that could not start: why, on the status line, and the button that closes the screen (`told`).
    Told,
    /// An approved update is being written (`update_screen`; the owner, 2026-12-09: "keep the attest screen but nix the keyboard and the blinkie/words and put a progress bar and centered text below it"): the mark as it stood, the bar where the status was, one line under it, no entry, no button, no keyboard.
    Updating,
    /// The write has ended, written or refused: the bar where it stopped, the line saying which, and the button that closes the screen.
    Updated,
    /// A written update's end (owner, 2026-12-10: "On the update screen, once the progres bar completes, shouldn't we have two options?", "Yes, restart and later"): the button restarts into it, and a second one under it (`later_at`) lets the screen go.
    Written,
    /// After attest, waiting for words to be wanted, the window gone.
    Hosting,
    /// After attest, the system keyboard for the app in front or the deck's field (WINDOWS.md "The keyboard"): the keys alone, docked at the screen's bottom at the input level, each stroke typed thru the display (op 70) to the one that asked, never kept here.
    Keys,
    /// The network page over the attest screen (ATTEST-UI.md "First use", 2: pulled down from the mark): the networks the WiFi chip sees; the mode under it waits in `under`.
    Networks,
    /// The network page: the passphrase for the network picked, typed on the keyboard (it never feeds the mark or the keys' rainbow).
    Pass,
}

struct Ahau {
    grants: u64,
    display: u64,
    base: u64,
    w: usize,
    h: usize,
    kb: Keyboard,
    mode: Mode,
    /// Whether the device is bound to an identity (one identity per device, AUTH.md): its handle unlocks, any other is denied.
    bound: bool,
    /// The person's wallpaper seed (`ahau_core::wallpaper_seed`, one way from the identity seed), made as the roots are handed over and sent to the display at attest (`attested`).
    /// Until 2026-11-17 the screen kept the identity seed and the handle proof themselves for its whole run (`session_seed`, `session_proof`): the wallpaper is now made from this, a handle typed again takes its proof from the identity's space (`proof_for`), and the mint's retype is compared by the identity service (fgtw op 2), so nothing of the roots outlives their hand-over here.
    wall: Option<[u8; 32]>,
    /// The roots are set but the client has not taken them yet (`send_roots`): the generation published to `roots_thread` (ROOTS_GEN), which ROOTS_TAKEN reaches once fgtw took them.
    roots_pending: bool,
    roots_gen: u64,
    /// `client_thread`'s copy last taken (its sequence count).
    client_seen: u32,
    /// `client_thread`'s copy as `follow_holder` last read it, and what it said of a holder.
    holder_seen: u32,
    holder: u8,
    /// This device bound to the identity in the vault (`mark_member`), once: at the fleet's bind, never at a select.
    marked: bool,
    handle: [u8; TEXT_BYTES],
    len: usize,
    chars: usize,
    /// The blinkey's place in the handle, a byte offset on a character's boundary: typing inserts there, delete takes the character before it, a tap on the entry line moves it.
    caret: usize,
    /// The identity service's pairing words while this device joins its identity's fleet.
    word_buf: [u8; 512],
    word_len: usize,
    /// `wlan_thread`'s list last taken (its sequence count).
    nets_seen: u32,
    /// The back surface's base (0: none granted, the board is drawn in place), where boards are drawn and tinted before they show; which board each slot of BOARDS holds, and the slot on show.
    back: u64,
    boards: core::cell::Cell<[Option<BoardKey>; 2]>,
    shown_board: core::cell::Cell<usize>,
    /// Photon's blinkey: which end of its wave is bright, when it next flips (on the counter), and its xorshift32 state (fluor `BlinkTimer`'s seed).
    wave_top: core::cell::Cell<bool>,
    blink_next: core::cell::Cell<u64>,
    blink_rng: core::cell::Cell<u32>,
    /// The entry line's pan in pixels (TEXT.md: 0 while the handle fits), and the drag that moves it: where its finger landed and the pan then.
    pan: core::cell::Cell<i64>,
    grab: core::cell::Cell<Option<(i64, i64, i64)>>,
    /// The UI scale the text and the buttons follow, 64ths of an octave (preference 14, as the map's pages; owner, 2026-11-09: "make it so the two finger zoom changes the button and text size like Photon"): set live by a pinch above the keyboard, kept as the device's at the lift.
    scale: core::cell::Cell<f32>,
    /// The last status line, drawn again at a new scale.
    status_text: core::cell::Cell<([u8; 256], usize)>,
    /// A denial is on the status line (this device belongs to another identity): the next press puts the screen's own words back (owner, 2026-11-10: "The moment you press anything after the denied message on the attest screen it should go back to the regular message").
    denied: core::cell::Cell<bool>,
    /// An approved shred is under way (`Mode::Removing` carries it out as the removal is carried out, op 33 [2] instead of [0]).
    shredding: bool,
    /// The surface text goes into: the shown one, or the back one while a band is composed there (`compose`).
    text_to: core::cell::Cell<u64>,
    /// The network page: the mode under it, the handle as it stood (put back when the page closes), the last SCAN reply, the network picked (name, length), and a JOIN sent whose link has not come.
    under: Mode,
    stash: ([u8; TEXT_BYTES], usize, usize, usize),
    nets: [u8; 1 << 11],
    nets_len: usize,
    pick: ([u8; 32], usize),
    /// The filter as typed when a network was picked (bytes, length, characters), back in the text box on `back`.
    filter: ([u8; 128], usize, usize),
    joining: bool,
    /// The network page's element under a finger, lit while it is held (0 the button, 1 `back`, 16 + k the list's row k): it acts when the finger lifts still on it (`net_release`), however it moved meanwhile, so a tap that wandered is not taken for a drag.
    pressed: core::cell::Cell<Option<u8>>,
    /// The keys on the GPU (docs/GPU.md "The keys"; the display's op 104): the keys drawn lit (bit `Keyboard::tint_index`), whether the keyboard as it stands is owed to the display at the next show, and whether the display holds one.
    keys_lit: core::cell::Cell<u64>,
    keys_due: core::cell::Cell<bool>,
    keys_sent: core::cell::Cell<bool>,
    /// The status's line count as last drawn (`status`), the join step's band below it (`words_band`): whether it holds the words, its scroll in pixels, the drag that moves it (landing row, scroll then), its last three frames' movements, the fling, its fraction of a pixel, the scroll's end, the panel frame last stepped; and this device's name in the fleet (fgtw op 19).
    status_lines: core::cell::Cell<usize>,
    words_shown: core::cell::Cell<bool>,
    words_scroll: core::cell::Cell<i64>,
    words_grab: core::cell::Cell<Option<(i64, i64)>>,
    words_dys: core::cell::Cell<[i64; 3]>,
    words_fling: core::cell::Cell<f64>,
    words_fling_res: core::cell::Cell<f64>,
    words_max: core::cell::Cell<i64>,
    words_frame: core::cell::Cell<Option<u32>>,
    dev_name: ([u8; 48], usize),
    /// While joining: the person asked to see the pairing words ("Not in range?"). Hidden by default (owner, 2026-11-22); forgotten when the screen leaves the join.
    words_open: bool,
    /// Attest to approve (owner, 2026-11-24; ahau_core::approve; docs/AUTH.md "Approve on the attest screen"): the request the kernel holds, read once as the screen starts. While it is set the entry's button says Approve, the only one; the handle typed approves and the kernel applies exactly that change.
    /// The person is present while it waits (owner, 2026-12-08: "So back button needs to actually go back, not drop the user at the attest screen if they decide not to approve a change."; until then the ask locked the device): this screen is over what they were doing, the kernel compares the handle typed with theirs and locks nothing, and at Back or a good approve the screen leaves the glass to what was under it (`approve_goes`), as it leaves after any attest (`host_words`).
    /// A failed try (a wrong handle, a tag that does not open) leaves it set and the kernel's request waiting: the screen still says Approve with the approve's words, for any number of tries, nothing counted and nothing timed (owner, 2026-12-08: "if they type it wrong or tap it shouldn't cancel. just back should cancel. Approve should be the dominant button that gives infinite tries and no timers for entering the correct handle."; ahau_core::approve `after_try`).
    /// The helm's Back at the entry cancels it (`go_back`, SYS_UNLOCK op 31): nothing applied, and the screen goes; only on a device locked meanwhile is it the plain attest screen after.
    approve: Option<ahau_core::approve::Request>,
    /// The removal's seed and proof, from the handle typed at its approve, held only until the identity service is asked (`remove_go`), then wiped.
    remove_keys: Option<([u8; 32], [u8; 32])>,
    /// Why the approve's removal did not start (`Mode::Told`).
    told: ferros_lang::Msg,
    /// The join confirmed here and the identity service not yet seen saying so (state 1): a copy still saying 11 was read before the press, and does not take the screen back to the question. The service signs the request in the pass that takes the press, so its echo comes a few seconds late.
    confirm_echo: bool,
}

impl Ahau {
    /// The scale's factor on a size: 2^(s/64).
    fn k(&self, v: usize) -> usize {
        (v as f32 * libm::exp2f(self.scale.get() * (1. / (1 << 6) as f32))) as usize
    }

    fn surf(&self) -> &'static mut [u64] {
        unsafe { core::slice::from_raw_parts_mut(&raw mut BUF as *mut u64, self.w * self.h) }
    }

    /// Rows y0..y1 of the buffer onto the shown surface.
    fn present(&self, y0: usize, y1: usize) {
        let rows = &self.surf()[y0 * self.w..y1 * self.w];
        // The system keyboard stands on its black surround (WINDOWS.md "The keyboard"): the keys grown by one gutter, composed under every pixel (`honeycomb::surround_under`), so the gaps and the keys' edges are opaque, as a finger between two keys must stay the keyboard's (the hit map gives a see-through pixel to what is behind it), and above the top row's outline the app shows, its edge antialiased. Until 2026-11-21 every pixel was made opaque, and the rows from the keyboard's top down to the arc of its top row were a black band cutting the app's content (owner: "The black around the keyboard is fine except for the top section").
        // Composed on the way out, the buffer left as drawn: a present of the same rows again (a key lit, then the board) composes the surround once, not twice.
        if self.mode == Mode::Keys {
            let tops = self.surround();
            let mut off = window::PORCH + (y0 * self.w * 8) as u64;
            for (y, row) in (y0..y1).zip(rows.chunks_exact(self.w)) {
                for (p, t) in row.iter().zip(tops) {
                    Front::write64(off, honeycomb::surround_under(*p, y, t));
                    off += 8;
                }
            }
            return;
        }
        self.solid_out(window::PORCH + (y0 * self.w * 8) as u64, rows);
    }

    /// Rows onto the shown surface with nothing see-through in them (the owner, 2026-12-08: "mahere is showing between the attest orb and the keyboard").
    /// The keyboard draws itself see-through above its top row's outline and in its edges (honeycomb `draw`), which is right for the system keyboard over an app and wrong for the attest screen: a kist's window behind showed thru the crescent over the top row, and the display's hit map gave those pixels to the kist.
    /// Outside `Mode::Keys` every pixel leaves folded over the screen's own background, front to back: the pixel's light first, the background under it by what the pixel leaves see-through, and the flags gone.
    /// The buffer is left as drawn, as `present` leaves it for the surround.
    fn solid_out(&self, off: u64, rows: &[u64]) {
        let bg = self.bg();
        let mut off = off;
        for row in rows.chunks_exact(self.w) {
            // A row with no see-through pixel (every row above the keyboard, and the keys' insides) goes out as it is.
            if row.iter().fold(0, |a, p| a | p) >> 49 == 0 {
                Front::write_words(off, row);
            } else {
                for (i, &p) in row.iter().enumerate() {
                    Front::write64(off + (i * 8) as u64, solid(p, bg));
                }
            }
            off += (self.w * 8) as u64;
        }
    }

    /// The surround's tops of every column (`Keyboard::surround_tops`) for the keyboard's layout and face, worked out again only when they change (a board's rows are presented at every stroke; the tops are some 2¹⁷ hex tests).
    fn surround(&self) -> &'static [[i64; 4]] {
        let s = unsafe { &mut *(&raw mut SURROUND) };
        let key = (self.kb.layout, self.kb.face());
        if s.0 != Some(key) {
            for (x, t) in s.1[..self.w].iter_mut().enumerate() {
                *t = self.kb.surround_tops(x);
            }
            s.0 = Some(key);
        }
        &s.1[..self.w]
    }

    /// Rows y0..y1 of the buffer onto surface `tb` (the second surface or the shown one), for the display to draw text into.
    fn put_rows(&self, tb: u64, y0: usize, y1: usize) {
        let rows = &self.surf()[y0 * self.w..y1 * self.w];
        let off = window::PORCH + (y0 * self.w * 8) as u64;
        if tb == self.back && self.back != 0 {
            BackS::write_words(off, rows)
        } else if self.mode == Mode::Keys {
            Front::write_words(off, rows)
        } else {
            // The shown surface of the attest screen: nothing see-through reaches it (`solid_out`).
            self.solid_out(off, rows)
        }
    }

    /// Rows y0..y1 back from surface `tb` into the buffer, with what the display drew there.
    fn get_rows(&self, tb: u64, y0: usize, y1: usize) {
        let rows = &mut self.surf()[y0 * self.w..y1 * self.w];
        let off = window::PORCH + (y0 * self.w * 8) as u64;
        if tb == self.back && self.back != 0 { BackS::read_words(off, rows) } else { Front::read_words(off, rows) }
    }

    /// The labels recorded by the last keyboard draw, drawn by the display onto surface `tb`.
    fn replay_labels(&self, tb: u64) {
        let n = unsafe { NLABELS };
        for i in 0..n {
            let (x, y, px, v, text, len) = unsafe { (*(&raw const LABELS))[i] };
            window::text_centred(self.display, tb, x as i16, y as i16, px, v, &text[..len]);
        }
        unsafe { NLABELS = 0 };
    }

    fn label(&self) -> impl FnMut(i64, i64, u16, u16, &str) + '_ {
        move |x, y, px, v, t| unsafe {
            let n = NLABELS;
            if n < 256 {
                let b = t.as_bytes();
                let len = if b.len() > 32 { 32 } else { b.len() };
                let mut text = [0u8; 32];
                text[..len].copy_from_slice(&b[..len]);
                (*(&raw mut LABELS))[n] = (x, y, px, v, text, len);
                NLABELS = n + 1;
            }
        }
    }

    /// Text centred across the screen on `baseline`, by the keyboard's estimate of the typeface's advance (0.56 em).
    fn centred(&self, baseline: usize, px: usize, value: u16, t: &str) {
        let x = self.centre_x(self.w as i64 / 2, px, t.as_bytes());
        window::text(self.display, self.text_to.get(), x as i16, baseline as i16, px as u16, value, t.as_bytes());
    }

    /// Where text starts so it is centred on `cx`: its width as the display's typeface sets it (op 28, `measure`, in quarter pixels). A width guessed from the character count (0.56 em each) put proportional lines off centre (owner, 2026-11-04).
    fn centre_x(&self, cx: i64, px: usize, t: &[u8]) -> i64 {
        cx - self.measure(px, t) / 8
    }

    /// Rows y0..y1 composed whole before they show (owner, 2026-11-09: "Flickers to black a lot"): the buffer's rows (cleared or with their shapes) put on the back surface, `text` draws there (the display lays each glyph in front, what is under by the room left), the rows taken back and presented once. Drawn in place, a frame caught them cleared or a button bare.
    fn compose(&self, y0: usize, y1: usize, text: impl FnOnce()) {
        let tb = if self.back != 0 { self.back } else { self.base };
        self.put_rows(tb, y0, y1);
        self.text_to.set(tb);
        text();
        self.text_to.set(self.base);
        self.get_rows(tb, y0, y1);
        self.present(y0, y1);
    }

    /// The screen's background: green while bound and waiting for the fleet key, else black.
    fn bg(&self) -> u64 {
        if matches!(self.mode, Mode::Bound) { GREEN } else { 0 }
    }

    fn clear_rows(&self, y0: usize, y1: usize) {
        self.surf()[y0 * self.w..y1 * self.w].fill(self.bg());
        self.present(y0, y1);
    }

    /// Where things go, from the screen's size: the mark's centre and radius, the title's and status line's baselines and sizes, the entry's baseline and size.
    /// The mark: two thirds of the width across (owner, 2026-10-29), its top just under the front camera. The camera's hole is centred 75 px down a 1344-wide panel with a 43.25 px radius (husky's display cutout, Android's device overlay config_mainBuiltInDisplayCutout), so its lower edge is 118.25/1344 = 473/5376 of the width down; the mark starts 2⁻⁶ of the width below that.
    fn mark_at(&self) -> (usize, usize, usize) {
        let r = self.w / 3;
        let top = self.w * 473 / 5376 + self.w / 64;
        (self.w / 2, top + r, r)
    }
    fn status_at(&self) -> (usize, usize) {
        // On the network page the status sits just over the buttons (its three lines' rows and a sixty-fourth of the width above them), and the list runs down to it.
        if self.net_open() {
            let px = self.k(self.w / 34);
            return (self.button_top() - px * 31 / 10 - self.w / 64, px);
        }
        let (_, cy, r) = self.mark_at();
        // The update's screen: its bar is where the status stood, and its line two of its own sizes under the bar's foot (`update_bar`).
        if matches!(self.mode, Mode::Updating | Mode::Updated | Mode::Written) {
            let (bar, px) = (self.update_bar(), self.k(self.w / 34));
            return ((bar.cy + bar.half) as usize + 2 * px, px);
        }
        (cy + r + self.w / 16, self.k(self.w / 34))
    }


    /// A tap on no key: on the entry line, the blinkey moves there. (The buttons act from their own press, `net_press`.)
    fn tap_at(&mut self, x: i64, y: i64) {
        // On the entry line: the blinkey to the nearest character boundary.
        let (b, px) = self.entry_at();
        if self.typing() && ((b - px * 3 / 2) as i64..(b + px / 2) as i64).contains(&y) {
            self.place_caret(x);
            return;
        }
        // The buttons and the network page's rows act from their own press (`net_press`, `net_release`), not from a tap.
    }

    /// The device's layout changed (from anywhere: the identity's settings, `diag pref`): the keyboard follows.
    fn follow_layout(&mut self) -> bool {
        let l = ferros_sys::pref(ferros_sys::PREF_LAYOUT) as usize;
        if l == self.kb.layout || l >= honeycomb::LAYOUTS {
            return false;
        }
        self.kb.layout = l;
        self.show_board();
        true
    }

    /// Whether the screen takes a handle now: the first entry, and the mint's second. Elsewhere (looking, the words, no answer, wrong) there is no text box and keys type nothing.
    fn typing(&self) -> bool {
        matches!(self.mode, Mode::Fresh | Mode::Mint | Mode::Words(_) | Mode::Networks | Mode::Pass)
    }

    /// Whether a step back to the entry exists: from any step after a first entry (owner, 2026-10-28: "we need a way to go back to the previous screen").
    /// At the entry itself Back is the approve's cancel while a request waits (owner, 2026-12-08: "just back should cancel"; ahau_core::approve `back_cancels`); on the plain attest screen there is nothing behind the entry and Back does nothing.
    fn can_go_back(&self) -> bool {
        ahau_core::approve::back_cancels(self.approve, self.mode == Mode::Fresh)
            || matches!(self.mode, Mode::Looking | Mode::Join | Mode::Mint | Mode::Grey | Mode::Wrong | Mode::Owned | Mode::Networks | Mode::Pass) || (self.mode == Mode::Removing && self.remove_keys.is_some())
    }

    /// Whether the button is the join's wide one: a sentence wrapped over as many lines as it takes (the confirmation, "Not in range?"), not a word.
    fn wide_button(&self) -> bool {
        matches!(self.mode, Mode::Join) && !self.words_open
    }

    /// The button's label broken into its lines (`wrap`), at the label's size: one line for a word, as many as a wide button's sentence takes. Their count.
    fn button_lines(&self, t: &str, out: &mut [(usize, usize)]) -> usize {
        if !self.wide_button() {
            out[0] = (0, t.len());
            return 1;
        }
        self.wrap(self.k(self.w / 24), t.as_bytes(), (self.w * 13 / 16) as i64, out)
    }

    /// The button under the entry line: its rectangle (x0, y0, x1, y1). With a step back, it moves right and `back` takes the left.
    fn button_at(&self) -> (usize, usize, usize, usize) {
        let y0 = self.button_top();
        // The height, the label and the width follow the scale, about the centre (at twice, w/8 to 7w/8). There is no `back` button: the bottom-left corner is back (owner, 2026-11-09: "Never show a back button").
        let hgt = self.k(self.w / 10);
        // The join's wide button: the screen's width less a sixteenth each side, its foot where every button's is, growing upward a line pitch for each line past the first (the entry line it covers is not shown in these steps).
        if self.wide_button() {
            let mut lines = [(0usize, 0usize); 8];
            // `wrap` gives every text at least one line.
            let n = self.button_lines(self.button_label().unwrap_or(""), &mut lines);
            let pitch = self.k(self.w / 24) * 13 / 10;
            return (self.w / 16, y0 - (n - 1) * pitch, self.w * 15 / 16, y0 + hgt);
        }
        let half = self.k(self.w * 3 / 16);
        (self.w / 2 - half, y0, self.w / 2 + half, y0 + hgt)
    }

    /// The second button of a written update's end (Later): the first one's rectangle, half its height below it.
    /// The rows are free: the keyboard is not drawn while an update is written or said (`update_screen` clears everything under the mark).
    fn later_at(&self) -> (usize, usize, usize, usize) {
        let (x0, y0, x1, y1) = self.button_at();
        let hgt = y1 - y0;
        (x0, y1 + hgt / 2, x1, y1 + hgt / 2 + hgt)
    }

    /// Back to the entry: the pending roots stay (the client keeps at them); the same handle resumes, another replaces them. Back from a confirmed join withdraws it (fgtw op 32 [0]): the binding request is dropped and the radios stop.
    fn go_back(&mut self) {
        // An approve waiting at the entry: Back cancels it (owner, 2026-12-08: "just back should cancel"). The kernel drops the request (SYS_UNLOCK op 31) with nothing applied, nothing locked and nothing unlocked.
        // The person was present all along, so the screen goes and they are where they were (owner, 2026-12-08: "So back button needs to actually go back, not drop the user at the attest screen if they decide not to approve a change."). Only on a device locked meanwhile, or with the identity service holding no roots, is it the plain attest screen after, what was typed left in its box.
        // A kernel before 2026-12-08 has no op 31 and answers no: its request still waits, so the screen stays the approve's and the next good attest approves, as that kernel would do whatever this screen said.
        if ahau_core::approve::back_cancels(self.approve, self.mode == Mode::Fresh) {
            let present = ferros_sys::identity_unlocked(cap(self.grants, S_UNLOCK)) == Some(true);
            if ferros_sys::approve::cancel(cap(self.grants, S_UNLOCK)) || ferros_sys::approve::pending(cap(self.grants, S_UNLOCK)).is_none() {
                self.approve = None;
                self.denied.set(false);
                if self.approve_goes(present) {
                    console(self.grants, b"ahau: the approve cancelled (back); nothing applied, the person is present as they were: the screen goes\n");
                    self.host_words()
                }
                console(self.grants, b"ahau: the approve cancelled (back); nothing applied; the device is locked (or the identity service holds no roots): the plain attest screen\n");
                self.all();
            } else {
                console(self.grants, b"ahau: back on the approve: the kernel did not cancel it (a kernel without op 31?); it still waits\n");
            }
            return;
        }
        // On the network page: from the passphrase back to the list, from the list back to the screen under it.
        match self.mode {
            Mode::Pass => return self.net_list(),
            Mode::Networks => return self.net_close(),
            // The removal given up before the identity service was asked: its seed and proof wiped, nothing removed, and the screen goes (the device was unlocked by the approve's attest).
            Mode::Removing => {
                if let Some((mut seed, mut proof)) = self.remove_keys.take() {
                    scrub(&mut seed);
                    scrub(&mut proof);
                }
                console(self.grants, b"ahau: the approved removal given up before it started (back); nothing removed\n");
                self.host_words()
            }
            _ => {}
        }
        let whole = matches!(self.mode, Mode::Join);
        if matches!(self.mode, Mode::Join) {
            let mut o = [0u8; 4];
            let _ = ferros_sys::call_live(cap(self.grants, S_FGTW_EP), &[32, 0], &mut o);
            console(self.grants, b"ahau: back from the join: withdrawn\n");
        }
        self.mode = Mode::Fresh;
        self.words_open = false;
        self.confirm_echo = false;
        // From the join's screens, with their tall button: the whole screen again.
        if whole {
            self.all();
            return;
        }
        self.status(self.prompt().as_str());
        self.words();
        self.entry();
        self.button();
    }

    /// What the button does now, or nothing while the client is asked.
    fn button_label(&self) -> Option<&'static str> {
        use ferros_lang::{t, Msg};
        match self.mode {
            // Always "attest", bound or not (owner, 2026-11-10: "needs to say attest, not unlock. always attest"): the prompt above says whether the handle also binds this device.
            // An approve (owner, 2026-11-24: "the button instead of attest ... should say 'approve'"), the one button of the screen, and it stays so after any failed try (owner, 2026-12-08: "Approve should be the dominant button that gives infinite tries and no timers"). No Decline was the rule of 2026-11-24; since 2026-12-08 the helm's Back cancels (`go_back`), and no button is added for it.
            Mode::Fresh if self.approve.is_some() => Some(t(Msg::Approve)),
            Mode::Fresh => Some(t(Msg::Attest)),
            Mode::Told => Some(t(Msg::Done)),
            Mode::Updated => Some(t(Msg::Ok)),
            Mode::Written => Some(t(Msg::UpdateRestart)),
            Mode::Removing | Mode::Updating => None,
            Mode::Mint => Some(t(Msg::Mint)),
            Mode::Wrong | Mode::Owned => Some(t(Msg::StartOver)),
            Mode::Words(_) => Some(t(Msg::Cancel)),
            // The words only when asked for (owner, 2026-11-22: shoulder surfing); once shown, no button, and the words' band runs on under the keyboard.
            Mode::Join if !self.words_open => Some(t(Msg::JoinShowWords)),
            Mode::Networks if self.joining => Some(t(Msg::JoiningButton)),
            // Only a network this device can join (WPA2-PSK outside 6 GHz) gets a join.
            // And only once the passphrase is one a join can take (`pass_ok`; owner, 2026-12-30: "the wifi join lets you join when it's like three chars, which we know ain't valid").
            Mode::Pass if self.net_joinable() && self.pass_ok() => Some(t(Msg::Join)),
            Mode::Pass => None,
            Mode::Looking | Mode::Join | Mode::Bound | Mode::Grey | Mode::Hosting | Mode::Keys | Mode::Networks => None,
        }
    }

    fn button(&self) {
        // While the words show there is no button, and its row is the words' band's (`words`): cleared here it cut a black band thru them.
        if matches!(self.mode, Mode::Join) && self.words_open {
            return;
        }
        // The whole row first, so a button that moved or went leaves nothing behind.
        let (_, ry0, _, ry1) = self.button_at();
        let s = self.surf();
        for y in ry0..ry1 {
            s[y * self.w..(y + 1) * self.w].fill(self.bg());
        }
        let (x0, y0, x1, y1) = self.button_at();
        if self.button_label().is_some() {
            pill(s, self.w, x0, y0, x1, y1, if self.pressed.get() == Some(0) { PRESSED } else if self.joining { 1800 } else { 2600 }, self.k(self.w / 24));
        }
        // The labels in front of the pills, the row composed whole before it shows (`compose`): each of its lines centred, the block of them about the pill's middle.
        self.compose(ry0, ry1, || {
        if let Some(t) = self.button_label() {
            let px = self.k(self.w / 24);
            let pitch = px * 13 / 10;
            let mut lines = [(0usize, 0usize); 8];
            let n = self.button_lines(t, &mut lines);
            let first = (y0 + y1) / 2 + px * 35 / 100 - (n - 1) * pitch / 2;
            for (k, &(a, b)) in lines[..n].iter().enumerate() {
                let line = &t.as_bytes()[a..b];
                let x = self.centre_x((x0 + x1) as i64 / 2, px, line);
                window::text(self.display, self.text_to.get(), x as i16, (first + k * pitch) as i16, px as u16, TEXT, line);
            }
        }
        });
        // A written update's second button (`later_at`), lit under a finger as the first (`pressed` 1).
        if self.mode == Mode::Written {
            let (x0, y0, x1, y1) = self.later_at();
            let s = self.surf();
            for y in y0..y1 {
                s[y * self.w..(y + 1) * self.w].fill(self.bg());
            }
            pill(s, self.w, x0, y0, x1, y1, if self.pressed.get() == Some(1) { PRESSED } else { 2600 }, self.k(self.w / 24));
            self.compose(y0, y1, || {
                let px = self.k(self.w / 24);
                let line = ferros_lang::t(ferros_lang::Msg::UpdateLater).as_bytes();
                let x = self.centre_x((x0 + x1) as i64 / 2, px, line);
                window::text(self.display, self.text_to.get(), x as i16, ((y0 + y1) / 2 + px * 35 / 100) as i16, px as u16, TEXT, line);
            });
        }
    }

    /// The entry's baseline and size: above the button, an entry size over its top, so a larger scale grows them upward, never into the keyboard (2026-11-09: grown downward, a scaled-up button's foot ran into the keyboard's rows and stayed there as a line).
    fn entry_at(&self) -> (usize, usize) {
        let px = self.k(self.w / 16);
        // On the network page the text box is at the top: the filter, then the passphrase (owner, 2026-11-09).
        if self.net_open() {
            return (self.net_top() + px * 3 / 2, px);
        }
        (self.button_top() - px, px)
    }

    /// The button row's top: its foot a fixed 0.15 of the width above the keyboard (where it stood at scale one), its height the scale's.
    fn button_top(&self) -> usize {
        self.kb.top - self.w * 3 / 20 - self.k(self.w / 10)
    }

    /// `t` broken into lines no wider than `width` pixels at `px`: at each newline, and between words where the next would not fit (a word wider than the whole width keeps a line to itself). The lines as byte ranges into `out`; their count.
    fn wrap(&self, px: usize, t: &[u8], width: i64, out: &mut [(usize, usize)]) -> usize {
        let mut n = 0;
        let mut para = 0;
        while para <= t.len() {
            let pend = t[para..].iter().position(|&c| c == b'\n').map_or(t.len(), |k| para + k);
            let mut start = para;
            loop {
                // The longest run of whole words from `start` that fits; the first word always goes in.
                let (mut end, mut j) = (start, start);
                while j < pend {
                    let next = t[j..pend].iter().position(|&c| c == b' ').map_or(pend, |k| j + k);
                    if end > start && self.measure(px, &t[start..next]) / 4 > width {
                        break;
                    }
                    end = next;
                    j = next + 1;
                }
                // WHY the test: `out` is a fixed array the caller sizes for its text; lines past it are not drawn rather than written past its end.
                if n < out.len() {
                    out[n] = (start, end);
                    n += 1;
                }
                if end >= pend {
                    break;
                }
                start = end + 1;
            }
            para = pend + 1;
        }
        n
    }

    /// The status: its lines (a newline breaks one) wrapped to the screen's width, centred (owner, 2026-11-09: "it should word wrap ... not get a nasty black band and disappear"). The rows the last status took are cleared too, so a shorter one leaves nothing of a longer.
    fn status(&self, t: &str) {
        let mut keep = ([0u8; 256], t.len().min(256));
        keep.0[..keep.1].copy_from_slice(&t.as_bytes()[..keep.1]);
        self.status_text.set(keep);
        // A write that did not happen: the same line as a warning (`status_warn`).
        if self.mode == Mode::Updated {
            return self.status_warn(t);
        }
        let (b, px) = self.status_at();
        let mut lines = [(0usize, 0usize); 32];
        let n = self.wrap(px, t.as_bytes(), (self.w * 13 / 16) as i64, &mut lines);
        let rows = n.max(self.status_lines.get()).max(1);
        self.status_lines.set(n);
        let (y0, y1) = (b - px * 3 / 2, b + (rows - 1) * px * 13 / 10 + px / 2);
        self.surf()[y0 * self.w..y1 * self.w].fill(self.bg());
        self.compose(y0, y1, || {
            for (k, &(s, e)) in lines[..n].iter().enumerate() {
                self.centred(b + k * px * 13 / 10, px, QUIET, core::str::from_utf8(&t.as_bytes()[s..e]).unwrap_or(""));
            }
        });
    }

    /// The status as a warning label (owner, 2026-12-10: "A failed write upon update should probably show a red warning label about why and then have an OK button"): its lines in the full white on a red label a sixteenth of the width in from each side, where the status stands.
    /// The label is the button's shape drawn in grey and kept in its red lane alone (R is bits 0 to 15 of a working pixel): the background here is black (`bg` in this mode), so every edge pixel stays its coverage of the red.
    fn status_warn(&self, t: &str) {
        let (b, px) = self.status_at();
        let mut lines = [(0usize, 0usize); 32];
        // `wrap` gives every text at least one line.
        let n = self.wrap(px, t.as_bytes(), (self.w * 3 / 4) as i64, &mut lines);
        self.status_lines.set(n);
        // The status's own top (a size and a half over the first baseline, under the bar's foot) and three quarters of a size under the last baseline.
        let (y0, y1) = (b - px * 3 / 2, b + (n - 1) * px * 13 / 10 + px * 3 / 4);
        let s = self.surf();
        s[y0 * self.w..y1 * self.w].fill(self.bg());
        pill(s, self.w, self.w / 16, y0, self.w * 15 / 16, y1, WARN, px);
        for p in s[y0 * self.w..y1 * self.w].iter_mut() {
            *p &= 0xFFFF;
        }
        self.compose(y0, y1, || {
            for (k, &(a, e)) in lines[..n].iter().enumerate() {
                self.centred(b + k * px * 13 / 10, px, TEXT, core::str::from_utf8(&t.as_bytes()[a..e]).unwrap_or(""));
            }
        });
    }

    /// The join step's band: from under the status's last line down to the button row (the entry line, hidden while joining, is inside it).
    fn words_band(&self) -> (usize, usize) {
        let (b, px) = self.status_at();
        let y0 = b + self.status_lines.get().max(1).saturating_sub(1) * px * 13 / 10 + px / 2 + self.w / 32;
        // Down to the button's top when there is a button (the join's wide one is taller); once its words show the join step has none, and they run on under the keyboard to its foot (owner, 2026-11-09: "literally let you scroll it under the keyboard"), when its board is kept (`show_board`: one too big is drawn straight onto the glass, with no transparency kept to put them under).
        let (top, bottom) = self.kb_rows();
        let y1 = if self.button_label().is_some() {
            self.button_at().1 - self.w / 64
        } else if (bottom - top) * self.w <= BOARD_PIXELS {
            bottom
        } else {
            top - self.w / 64
        };
        // WHY: at a large scale the status can reach the buttons; the band is then empty, not inverted.
        (y0, y1.max(y0))
    }

    /// While joining: this device's name (the one the approving device shows for its request), then the pairing words, split at the capitals they come camelCased with, wrapped to the width. The band scrolls by the pixel with the finger and flings on as the settings pages do (`scroll_words`, `release_words`, `step_words`); its top and bottom edges fade out the text cut there, the fade's depth growing smoothly with what is cut. Otherwise the band is cleared once, when it held them.
    fn words(&self) {
        let px = self.k(self.w / 30);
        let (y0, y1) = self.words_band();
        if !matches!(self.mode, Mode::Join) {
            if self.words_shown.replace(false) {
                self.surf()[y0 * self.w..y1 * self.w].fill(self.bg());
                self.present(y0, y1);
                // The words ran under the keyboard: it is laid again without them.
                self.show_board();
            }
            return;
        }
        self.words_shown.set(true);
        self.surf()[y0 * self.w..y1 * self.w].fill(self.bg());
        let mut t = [0u8; 640];
        let mut n = 0;
        let mut push = |b: &[u8], n: &mut usize| {
            for &c in b {
                // WHY: `t` holds the name (48) and the words (512) with their spaces; anything past it is dropped, not written past its end.
                if *n < t.len() {
                    t[*n] = c;
                    *n += 1;
                }
            }
        };
        if self.dev_name.1 > 0 {
            // The name comes camelCased (two voca words, as the words do): a space before each capital after the first. Said in the person's language as the Fleet page says it ("<name>  this device", fgtw::text), never English alone.
            let mut spaced = [0u8; 96];
            let mut k = 0;
            for (i, &c) in self.dev_name.0[..self.dev_name.1].iter().enumerate() {
                if c.is_ascii_uppercase() && i > 0 {
                    spaced[k] = b' ';
                    k += 1;
                }
                spaced[k] = c;
                k += 1;
            }
            push(fl(ferros_lang::Fleet::MemberThisDevice(core::str::from_utf8(&spaced[..k]).unwrap_or(""))).as_bytes(), &mut n);
            push(b"\n", &mut n);
        }
        let head = n;
        // The words only once the person asked for them ("Not in range?"; owner, 2026-11-22: never shown by default, for shoulder surfing).
        let words = if self.words_open { &self.word_buf[..self.word_len] } else { &[][..] };
        for (i, &c) in words.iter().enumerate() {
            if c.is_ascii_uppercase() && i > 0 {
                push(b" ", &mut n);
            }
            push(&[c], &mut n);
        }
        let mut lines = [(0usize, 0usize); 64];
        let nl = self.wrap(px, &t[..n], (self.w * 13 / 16) as i64, &mut lines);
        let pitch = px * 3 / 2;
        // WHY the bounds: the scroll reaches from the first line to where the last sits at the band's foot; past either end the band would show nothing, and text shorter than the band does not scroll.
        // What can be read is above the keyboard: the scroll ends where the last line clears its top.
        let seen = if y1 > self.kb.top { self.kb.top } else { y1 };
        let max = ((nl * pitch + px / 2) as i64 - (seen - y0) as i64).max(0);
        self.words_max.set(max);
        let scroll = self.words_scroll.get().min(max).max(0);
        self.words_scroll.set(scroll);
        // As `compose`, with the edges faded between the text and the glass.
        let tb = if self.back != 0 { self.back } else { self.base };
        self.put_rows(tb, y0, y1);
        for (k, &(s, e)) in lines[..nl].iter().enumerate() {
            let base = (y0 + px * 5 / 4 + k * pitch) as i64 - scroll;
            if base + (px / 2) as i64 <= y0 as i64 || base - (px * 3 / 2) as i64 >= y1 as i64 {
                continue;
            }
            let v = if s < head { QUIET } else { TEXT };
            let x = self.centre_x(self.w as i64 / 2, px, &t[s..e]);
            window::text(self.display, tb, x as i16, base as i16, px as u16, v, &t[s..e]);
        }
        self.get_rows(tb, y0, y1);
        // The keyboard's rows front to back: each key pixel first, the words under it by what it leaves see-through (the display's `under_pm`: the words' channels by that transparency added), so a key's inside hides them, its edge lets part through, a gap shows them whole. The result is opaque.
        if y1 > self.kb.top {
            let (top, w) = (self.kb.top, self.w);
            let b = unsafe { &(*(&raw const BOARDS))[self.shown_board.get()] };
            let tint = self.kb.tint.unwrap_or([[1 << 14; 3]; 64]);
            let s = self.surf();
            for i in 0..(y1 - top) * w {
                let k = board_px(b, &tint, i);
                let tr = b.clear[i] as u64;
                let p = &mut s[top * w + i];
                *p = if tr == 0 {
                    k
                } else {
                    let ch = |sh: u32| ((k >> sh & 0xFFFF) + ((*p >> sh & 0xFFFF) * tr >> 8)) << sh;
                    ch(0) | ch(16) | ch(32)
                };
            }
            // The shift key as it stands (off, once, lock), as `lay_board` draws it.
            self.kb.draw_key(s, Key::Bar(honeycomb::B_SHIFT), false, &mut |_, _, _, _, _| {});
        }
        // Each edge fades over up to an em: its depth em·tanh(cut/em), where `cut` is the text out of sight past that edge (0 at rest at the top: no fade there), so the fade comes and goes with every derivative continuous. Across it, the entry line's C∞ step, exp(−1/u) against its mirror.
        let fade = |u: f32| {
            let e = |u: f32| if u > 0. { libm::expf(-1. / u) } else { 0. };
            e(u) / (e(u) + e(1. - u))
        };
        let em = px as f32;
        let depth = |cut: i64| em * libm::tanhf(cut as f32 / em);
        let s = self.surf();
        // Only the top: below, the words go under the keyboard.
        for (d, top) in [(depth(scroll), true)] {
            if d < 1. {
                continue;
            }
            for r in 0..(d as usize).min(y1 - y0) {
                let y = if top { y0 + r } else { y1 - 1 - r };
                let k = (libm::sqrtf(fade((r as f32 + 0.5) / d)) * (1u32 << 14) as f32) as u64;
                for p in &mut s[y * self.w..(y + 1) * self.w] {
                    let ch = |v: u64| (v & 0xFFFF) * k >> 14;
                    *p = ch(*p) | ch(*p >> 16) << 16 | ch(*p >> 32) << 32;
                }
            }
        }
        self.present(y0, y1);
    }

    /// A drag on the join step's band: the text follows the finger by the pixel (the scroll at the drag's landing plus how far the finger has come up since), each frame's movement kept for the fling.
    fn scroll_words(&self, y0: i64, y: i64) {
        let start = match self.words_grab.get() {
            Some((g, s)) if g == y0 => s,
            _ => {
                let s = self.words_scroll.get();
                self.words_grab.set(Some((y0, s)));
                self.words_dys.set([0; 3]);
                self.words_fling.set(0.);
                s
            }
        };
        let before = self.words_scroll.get();
        self.words_scroll.set(start + (y0 - y));
        self.words();
        let d = self.words_scroll.get() - before;
        let dys = self.words_dys.get();
        self.words_dys.set([dys[1], dys[2], d]);
    }

    /// The finger lifted from the band: it goes on the way it last went at the largest of its last three frames' movements (the settings pages' `release_settings`).
    fn release_words(&self) {
        if self.words_grab.take().is_none() {
            return;
        }
        let dys = self.words_dys.get();
        let m = dys.iter().map(|d| d.abs()).max().unwrap_or(0);
        let last = dys.iter().rev().find(|&&d| d != 0).copied().unwrap_or(0);
        self.words_fling.set((last.signum() * m) as f64);
        self.words_frame.set(None);
    }

    /// One display frame of the fling: the settings pages' friction (`coast`: a pixel a frame per frame, at rest under one), stopped by the band's ends. Whether it still moves.
    fn step_words(&self) -> bool {
        let v = self.words_fling.get();
        if v == 0. {
            return false;
        }
        let (d, v) = (v, if v.abs() <= 1. { 0. } else { v - v.signum() });
        let res = self.words_fling_res.get() + d;
        let whole = libm::trunc(res);
        self.words_fling_res.set(res - whole);
        let s = self.words_scroll.get() + whole as i64;
        let max = self.words_max.get();
        // WHY: the band's ends stop the fling; past them there is nothing to show.
        self.words_fling.set(if s < 0 || s > max { 0. } else { v });
        self.words_scroll.set(s);
        self.words();
        self.words_fling.get() != 0.
    }

    /// The entry's first line on a device that keeps no identity (owner, 2026-12-16): the plain "Present this device's identity." until the network has said whether an identity holds it, then unbound or bound.
    fn first_line(&self) -> ferros_lang::Msg {
        use ferros_lang::Msg;
        match (self.bound, self.holder) {
            (true, _) | (false, 2) => Msg::AttestBound,
            (false, 1) => Msg::AttestUnbound,
            // A page (the demo build) has no network to say whether an identity holds the device, and its kernel binds it to the first handle attested (kernel service.rs): unbound is what it is.
            #[cfg(target_arch = "wasm32")]
            _ => Msg::AttestUnbound,
            #[cfg(not(target_arch = "wasm32"))]
            _ => Msg::AttestPresent,
        }
    }

    /// What the identity service heard of a holder, from `client_thread`'s copy (nothing here calls fgtw). Returns whether the screen changed.
    fn follow_holder(&mut self) -> bool {
        let Some((seq, c)) = client_take(self.holder_seen) else { return false };
        self.holder_seen = seq;
        if c.holder == self.holder {
            return false;
        }
        self.holder = c.holder;
        if self.mode != Mode::Fresh {
            return false;
        }
        self.all();
        true
    }

    /// While the identity is being looked up or joined: follow the client, from `client_thread`'s copy (nothing here calls fgtw). Returns whether the screen changed.
    fn follow_client(&mut self) -> bool {
        if !matches!(self.mode, Mode::Looking | Mode::Join | Mode::Grey | Mode::Bound) {
            return false;
        }
        if self.roots_pending {
            if ROOTS_TAKEN.load(core::sync::atomic::Ordering::Acquire) != self.roots_gen {
                return false;
            }
            self.roots_pending = false;
            console(self.grants, b"ahau: roots handed to fgtw; it looks the identity up\n");
        }
        let Some((seq, c)) = client_take(self.client_seen) else { return false };
        self.client_seen = seq;
        // A copy read before fgtw took these roots is about the last ones.
        if c.roots != self.roots_gen {
            return false;
        }
        // The words redrawn only when the identity service has new ones (a fresh binding request): redrawn every poll, the words screen flickered four times a second (owner, 2026-11-04).
        let same_words = self.word_buf[..self.word_len] == c.words[..c.words_len];
        self.word_buf = c.words;
        self.word_len = c.words_len;
        if c.state != 11 {
            self.confirm_echo = false;
        }
        let next = match c.state {
            // A copy from before the press: the confirmation not seen yet.
            11 if self.confirm_echo => return false,
            // Joining, the identity service not yet told to send the binding request (fgtw V_CONFIRM): it is told here, with no screen asking first (owner, 2026-12-16: "I don't see why we cannot just drop that second screen. it's not like my fleet is looking for joins unless I tap add device").
            // The service says 11 only once fgtw.org has been asked whether another identity holds this device, so a device that is someone else's is refused before this.
            // A person who went back from a join is at the entry, where no copy is read (the modes above), so this does not undo their Back.
            11 => {
                let mut o = [0u8; 4];
                let n = ferros_sys::call_live(cap(self.grants, S_FGTW_EP), &[32, 1], &mut o);
                if n == ferros_sys::ERR || n == ferros_sys::NOTHING || n < 1 || o[0] != 0 {
                    console(self.grants, b"ahau: the join was not taken (the identity service no longer has a fleet to join)\n");
                    return false;
                }
                console(self.grants, b"ahau: joining; the binding request goes out\n");
                self.words_open = false;
                self.confirm_echo = true;
                Mode::Join
            }
            1 => Mode::Join,
            // Bound, the fleet key not here yet: green until it comes (until 2026-11-10 this was taken as attested, and a device picked from the nearby list went on without the key, past the person's confirm).
            2 => {
                if !self.marked {
                    console(self.grants, b"ahau: bound to the identity's fleet; waiting for its key (green)\n");
                    self.mark_member();
                    self.marked = true;
                }
                Mode::Bound
            }
            3 => {
                console(self.grants, b"ahau: this device is a member of the identity's fleet\n");
                if !self.marked {
                    self.mark_member();
                    self.marked = true;
                }
                self.attested();
            }
            // Selected by a member (fgtw V_SELECTED, owner 2026-11-10): green with its name (the copy's words), nothing bound here; the join completes when the chain and the key come.
            10 => Mode::Bound,
            5 => Mode::Mint,
            6 => Mode::Wrong,
            7 => Mode::Grey,
            9 => Mode::Owned,
            _ => return false,
        };
        if next == self.mode && (same_words || !matches!(next, Mode::Join)) {
            return false;
        }
        let changed = next != self.mode;
        // The screens drawn whole: the bound one on its own background, the join's two with their tall button.
        let was_whole = matches!(self.mode, Mode::Bound | Mode::Join);
        self.mode = next;
        if !matches!(next, Mode::Join) {
            self.words_open = false;
        }
        // This device's name in the fleet, for the join step (fgtw op 19: empty until the roots are in).
        if matches!(next, Mode::Join) && self.dev_name.1 == 0 && c.name_len > 0 {
            self.dev_name = (c.name, c.name_len);
        }
        // Into the bound screen or one of the join's, or out of one: the whole screen again (a new background, or a button of another height).
        if changed && (matches!(next, Mode::Bound | Mode::Join) || was_whole) {
            self.all();
            return true;
        }
        if changed {
            self.status(self.prompt().as_str());
            self.entry_line(false);
            self.button();
        }
        self.words();
        true
    }

    /// Hand the roots to the identity service (fgtw) in RAM (op 4): it takes them, keeps them on disk only if unlock-at-boot is on, and looks the identity up. Nothing is written here. The hand-over is `roots_thread`'s, which waits for fgtw however long it takes; here the roots are only published to it, so the screen never freezes on it.
    fn send_roots(&mut self, seed: &[u8; 32], proof: &[u8; 32]) {
        use core::sync::atomic::Ordering;
        // What the attest needs of the seed later, made one way now: the person's wallpaper.
        // The seed and proof themselves stay only in ROOTS until fgtw takes them.
        self.wall = Some(ahau_core::wallpaper_seed(seed));
        let roots = unsafe { &mut *(&raw mut ROOTS) };
        roots[..32].copy_from_slice(seed);
        roots[32..].copy_from_slice(proof);
        self.roots_gen = ROOTS_GEN.fetch_add(1, Ordering::AcqRel) + 1;
        self.roots_pending = true;
        // Both threads: the roots' to hand them, the client's to start following.
        ferros_sys::wake(&ROOTS_GEN, 2);
    }

    /// The entry: the handle as typed and a cursor.
    fn entry(&self) {
        // The mark is the handle's: words typed for the identity service draw none, nor does a passphrase.
        if !matches!(self.mode, Mode::Words(_) | Mode::Networks | Mode::Pass) {
            publish_fresh_text(&self.handle[..self.len], true);
        }
        // A keystroke restarts the blinkey: bright at the top, its next tick a fresh interval away (Photon: the caret stays solid through typing).
        self.wave_top.set(true);
        self.blink_next.set(self.next_blink());
        self.entry_line(true);
    }

    /// The blinkey's next tick: a geiger on the display's 10 Hz grid (owner, 2026-11-01: "quantize the blinkey to 10hz, or geiger it"): one to three whole tenths of a second away at random (xorshift32, as Photon's fluor `BlinkTimer` draws its 0–300 ms), landing on a tenth of a second of the counter, so a tick never asks for a frame between the dither's own flips. The irregularity still reads as alive.
    fn next_blink(&self) -> u64 {
        let mut r = self.blink_rng.get();
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        self.blink_rng.set(r);
        let tenth = freq() / 10;
        (now() / tenth + 1 + (r % 3) as u64) * tenth
    }
    /// A blinkey tick, when due: the wave flips end and the entry line is drawn again. True when it drew.
    fn blink(&self) -> bool {
        if now() < self.blink_next.get() {
            return false;
        }
        self.wave_top.set(!self.wave_top.get());
        self.blink_next.set(self.next_blink());
        self.entry_line(false);
        true
    }

    /// Photon's blinkey (fluor `paint::draw_blinkey`, owner 2026-11-01: "steal the vertical blinkey"): a caret `h` high from `top` at column `x`, its brightness a wave down its height peaking toward the top or the bottom (`wave_top`; each tick flips it), smeared sideways at half the brightness per step, in front of what is there (the letters and the line under it). The wave peaks at (8/9)(16/9) × 100 ≈ 158 of 255, Photon's CURSOR_BRIGHTNESS, here in the working values (white Q14). The smear scales with the text: fluor halves it every pixel over 7 at Photon's 16-20 px text, a hairline beside the entry's 84 px letters, so here a step is a thirty-second of the text's size `px` (a sixteenth read as a bloom, 2026-11-01), over 7 steps either side, composed in linear light.
    fn blinkey(&self, s: &mut [u64], x: usize, top: usize, h: usize, px: usize) {
        let step = px as f32 / (1 << 5) as f32;
        let reach = (7. * step) as usize;
        // WHY/PROOF: the caret follows the typed text, and a long handle pushes it (and its smear) past the screen's edge — the smear would index into the next row. Photon's textbox guards the same.
        if x < reach || x + reach >= self.w || h < 2 {
            return;
        }
        let half = h / 2;
        let top_bright = self.wave_top.get();
        for y in top..top + h {
            let t = (y as f32 - top as f32 - half as f32) / half as f32;
            let wave = if top_bright { (1. - t * t) * (1. - t) * (1. - t) } else { (1. - t * t) * (1. + t) * (1. + t) } * 100.;
            // A byte's worth (up to ~158) in white's Q14: × 64.
            let w_base = wave * (1 << 6) as f32;
            for dx in -(reach as i64)..=reach as i64 {
                let w = (w_base * libm::exp2f(-(dx.unsigned_abs() as f32) / step)) as u64;
                if w == 0 {
                    continue;
                }
                let i = y * self.w + (x as i64 + dx) as usize;
                let p = s[i];
                // Front to back: the caret is the front layer, white light at α = w²/WHITE² in linear light (the working values are gamma 2, so light is the square), into the empty accumulator first; the letters and the line behind it go under through what it leaves, WHITE² − w² (WHITE² is 2²⁸, a shift). Over black it is w; over white, white. Nothing comes out brighter than white or than what was there, so no clamp: the wave peaks at 27/16 × 100 (at t = −1/2 or 1/2), so w ≤ 10800 < WHITE and the term left is never negative.
                let (front, left) = (w * w, honeycomb::WHITE * honeycomb::WHITE - w * w);
                let under = |c: u64| (front + (c * c * left >> 28)).isqrt();
                s[i] = under(p & 0xFFFF) | under(p >> 16 & 0xFFFF) << 16 | under(p >> 32 & 0xFFFF) << 32;
            }
        }
    }

    /// The handle as the entry line shows it — a newline as ¶ (the typeface has no return arrow), so the handle stays on one line as typed — its length, and where the blinkey falls in it.
    fn shown(&self) -> ([u8; 2 * TEXT_BYTES], usize, usize) {
        let mut t = [0u8; 2 * TEXT_BYTES];
        let (mut n, mut at) = (0, 0);
        for (i, &c) in self.handle[..self.len].iter().enumerate() {
            if i == self.caret {
                at = n;
            }
            if c == b'\n' {
                t[n..n + 2].copy_from_slice("¶".as_bytes());
                n += 2;
            } else {
                t[n] = c;
                n += 1;
            }
        }
        if self.caret >= self.len {
            at = n;
        }
        (t, n, at)
    }

    /// The width of `t` at `px` in the display's typeface, quarter pixels (display op 28); an older display server that cannot say gets the old estimate (0.56 em a character).
    fn measure(&self, px: usize, t: &[u8]) -> i64 {
        match window::width(self.display, px as u16, t) {
            Some(q) => q as i64,
            None => core::str::from_utf8(t).map_or(0, |s| s.chars().count() as i64) * px as i64 * 224 / 100,
        }
    }

    /// The entry line's window (TEXT.md, "The attest line"): the underline's span, from an eighth of the width to seven eighths; the fade's width, half an em of the text size `px`; and inside the fades, where text that fits sits whole.
    fn window_of(&self, px: usize) -> (i64, i64, i64, i64) {
        let (w0, w1, f) = ((self.w / 8) as i64, (self.w * 7 / 8) as i64, (px / 2) as i64);
        (w0, w1, w0 + f, w1 - f)
    }

    /// Where text `tw` pixels wide starts on the line: centred while it fits inside the fades, else centred and moved by the pan.
    fn text_left(&self, px: usize, tw: i64) -> i64 {
        let (_, _, in0, in1) = self.window_of(px);
        let xc = self.w as i64 / 2 - tw / 2;
        if tw <= in1 - in0 { xc } else { xc + self.pan.get() }
    }

    /// A pan held to the text's ends: its left end no further right than the window's inner left edge, its right end no further left than the inner right edge. WHY/PROOF: past either the text would leave the window with blank line beside it, the ends the owner asked to stop at (TEXT.md, Open 2: a hard stop, a bound with a velocity step, the owner's to accept or replace); text that fits has no pan.
    fn bound_pan(&self, px: usize, tw: i64, p: i64) -> i64 {
        let (_, _, in0, in1) = self.window_of(px);
        if tw <= in1 - in0 {
            return 0;
        }
        let xc = self.w as i64 / 2 - tw / 2;
        let (lo, hi) = (in1 - tw - xc, in0 - xc);
        if p < lo { lo } else if p > hi { hi } else { p }
    }

    /// A one-finger drag that landed on the entry line at (x0, y0) is at x now: the text pans with it, the character it grabbed staying under the finger (TEXT.md). The pan at the landing is kept for the drag, keyed by where it landed.
    fn drag_text(&self, x0: i64, y0: i64, x: i64) -> bool {
        let (b, px) = self.entry_at();
        if !((b - px * 3 / 2) as i64..(b + px / 2) as i64).contains(&y0) {
            return false;
        }
        let grab = match self.grab.get() {
            Some(g) if g.0 == x0 && g.1 == y0 => g.2,
            _ => {
                self.grab.set(Some((x0, y0, self.pan.get())));
                self.pan.get()
            }
        };
        let (t, n, _) = self.shown();
        let tw = self.measure(px, &t[..n]) / 4;
        let p = self.bound_pan(px, tw, grab + x - x0);
        if p == self.pan.get() {
            return false;
        }
        self.pan.set(p);
        self.entry_line(false);
        true
    }

    /// A tap on the entry line: the blinkey to the character boundary nearest `x` (each boundary measured by the display), solid again.
    fn place_caret(&mut self, x: i64) {
        let (_, px) = self.entry_at();
        let (t, n, _) = self.shown();
        let left = self.text_left(px, self.measure(px, &t[..n]) / 4);
        // Walk the handle's character boundaries and the shown text's together (a newline is one byte here, two there).
        let (mut best, mut best_d) = (0usize, i64::MAX);
        let (mut i, mut j) = (0usize, 0usize);
        loop {
            let d = (left + self.measure(px, &t[..j]) / 4 - x).abs();
            if d < best_d {
                (best, best_d) = (i, d);
            }
            if i >= self.len {
                break;
            }
            let c = self.handle[i];
            let step = if c < 0x80 { 1 } else if c >= 0xF0 { 4 } else if c >= 0xE0 { 3 } else { 2 };
            j += if c == b'\n' { 2 } else { step };
            i += step;
        }
        self.caret = best;
        self.wave_top.set(true);
        self.blink_next.set(self.next_blink());
        self.entry_line(false);
    }

    /// The typed handle on the entry line, the blinkey after it, and the line under them. Centred while it fits; wider, inside the underline's window, panned, its ends fading out over half an em (TEXT.md, "The attest line"). `chase`: after a keystroke the pan first follows the caret, landing it exactly on the window's inner edge it crossed (fluor `update_scroll`), so typing at the end keeps the newest characters in view.
    fn entry_line(&self, chase: bool) {
        let (b, px) = self.entry_at();
        let (r0, r1) = ((b - px * 3 / 2) * self.w, (b + px / 2) * self.w);
        // No entry while nothing is typed: the words screen and the others between entries have no text box (owner, 2026-11-04).
        if !self.typing() {
            // While joining, these rows belong to the words' band (`words`): cleared here they cut a black band through the words (owner, 2026-11-09).
            if !matches!(self.mode, Mode::Join) {
                self.surf()[r0..r1].fill(self.bg());
                self.present(r0 / self.w, r1 / self.w);
            }
            return;
        }
        // Built whole in the back surface's rows and copied in, so a frame the display composes meanwhile never catches them cleared: drawn in place, the line flickered black at the blinkey's ticks (2026-11-01). Without a back surface, in place. The keyboard's boards use the back surface's rows below these.
        let tb = if self.back != 0 { self.back } else { self.base };
        let s = self.surf();
        s[r0..r1].fill(self.bg());
        let (t, n, at) = self.shown();
        let shown = core::str::from_utf8(&t[..n]).unwrap_or("");
        // Measured by the typeface's own advances (display op 28), the blinkey where the text before it ends.
        let (tw, caret_px) = (self.measure(px, &t[..n]) / 4, self.measure(px, &t[..at]) / 4);
        let (w0, w1, in0, in1) = self.window_of(px);
        if chase {
            let xc = self.w as i64 / 2 - tw / 2;
            let cx = xc + self.pan.get() + caret_px;
            let p = if cx < in0 { in0 - xc - caret_px } else if cx > in1 { in1 - xc - caret_px } else { self.pan.get() };
            self.pan.set(self.bound_pan(px, tw, p));
        }
        let x = self.text_left(px, tw);
        self.put_rows(tb, r0 / self.w, r1 / self.w);
        window::text(self.display, tb, x as i16, b as i16, px as u16, TEXT, shown.as_bytes());
        self.get_rows(tb, r0 / self.w, r1 / self.w);
        // The window: nothing outside it, and over the last half em at each end the text fades by a C∞ smooth step (exp(−1/t) against its mirror: exactly 0 at the window's edge and 1 at the fade's inner edge, every derivative matching there), in linear light: the gamma-2 value times √f. Fixed in place, so text that fits (inside the fades) is never dimmed and nothing jumps as the handle grows past the edge.
        let fade = |t: f32| {
            let e = |u: f32| if u > 0. { libm::expf(-1. / u) } else { 0. };
            e(t) / (e(t) + e(1. - t))
        };
        let f = (in0 - w0) as f32;
        let (y0, y1) = (r0 / self.w, r1 / self.w);
        for col in (0..in0).chain(in1..self.w as i64) {
            let t = (if col < in0 { (col - w0) as f32 + 0.5 } else { (w1 - col) as f32 - 0.5 }) / f;
            let k = (libm::sqrtf(fade(t)) * (1u32 << 14) as f32) as u64;
            for y in y0..y1 {
                let p = &mut s[y * self.w + col as usize];
                let ch = |v: u64| (v & 0xFFFF) * k >> 14;
                *p = ch(*p) | ch(*p >> 16) << 16 | ch(*p >> 32) << 32;
            }
        }
        // The blinkey where the caret is, while it is in the window: a drag can carry it out (typing brings it back, `chase`). In front of the letters, already in the rows it composes over. (No line under the handle: the owner, 2026-11-09, "nix the underline for the handle".)
        if (w0..w1).contains(&(x + caret_px)) {
            self.blinkey(s, (x + caret_px) as usize, b - px * 7 / 8, px * 17 / 16, px);
        }
        self.present(r0 / self.w, r1 / self.w);
    }

    /// Everything between the mark and the keyboard drawn again at the scale now (the status, the pairing words, the entry, the buttons), the rows cleared first so a smaller size leaves nothing of the larger.
    fn rescale(&self) {
        let (_, cy, r) = self.mark_at();
        let (y0, y1) = (cy + r + 2, self.kb.top);
        // The network page is laid out from top to buttons by the scale: drawn whole again.
        if self.net_open() {
            self.all();
            self.show();
            return;
        }
        // Cleared in the buffer only: each piece composes its own band and shows it whole, then the region is shown once more from the buffer, which now holds their text too, so what a smaller size no longer covers goes black with no frame of it blank in between.
        self.surf()[y0 * self.w..y1 * self.w].fill(self.bg());
        let (t, n) = self.status_text.get();
        self.status(core::str::from_utf8(&t[..n]).unwrap_or(""));
        self.words();
        self.entry_line(true);
        self.button();
        self.present(y0, y1);
        self.show();
    }

    fn all(&self) {
        // The screen is drawn again from nothing: the display's keys go with it, and a screen with the keyboard hands them back as it draws its board.
        self.keys_gone();
        self.surf().fill(self.bg());
        Front::fill64(window::PORCH, (self.w * self.h) as u64, self.bg());
        // The bound screen: green, its one line, nothing to type or press.
        if matches!(self.mode, Mode::Bound) {
            // Selected: the selecting device's name came in the copy's words (fgtw op 1); bound: none.
            let name = core::str::from_utf8(&self.word_buf[..self.word_len]).unwrap_or("");
            // Selected: who selected it (Photon's line), then that the keys follow, a line each.
            let l = if name.is_empty() {
                self.prompt()
            } else {
                let mut l = fl(ferros_lang::Fleet::SelectedBy(name));
                let _ = core::fmt::Write::write_str(&mut l, "\n");
                let _ = ferros_lang::fleet(ferros_lang::Fleet::WaitingFleetKeys, &mut l);
                l
            };
            self.status(l.as_str());
            self.show();
            return;
        }
        if self.net_open() {
            // The network page: its list where the mark was, its own status line.
            self.net_draw();
            self.net_status();
        } else {
            if !matches!(self.mode, Mode::Words(_)) {
                let (cx, cy, r) = self.mark_at();
                draw_mark(self.surf(), self.w, cx, cy, r);
                self.present(cy - r - 2, cy + r + 2);
            }
            self.status(self.prompt().as_str());
        }
        self.entry();
        self.button();
        self.show_board();
        // The join's band (this device's name, and the words once asked for): `show_board` draws it only when it was up already.
        if matches!(self.mode, Mode::Join) && !self.words_shown.get() {
            self.words();
        }
    }

    /// Whether the network page is up.
    fn net_open(&self) -> bool {
        matches!(self.mode, Mode::Networks | Mode::Pass)
    }

    /// The network page pulled down over the screen: the mode under it and the handle as typed are kept for its closing; `wlan_thread` watches the driver's list from now until it closes.
    fn net_pull(&mut self) {
        if self.net_open() || matches!(self.mode, Mode::Words(_) | Mode::Hosting) {
            return;
        }
        self.under = self.mode;
        self.stash = (self.handle, self.len, self.chars, self.caret);
        self.zero_text();
        self.mode = Mode::Networks;
        self.joining = false;
        self.nets_len = 0;
        NET_WANT.store(NET_OPENS.fetch_add(1, core::sync::atomic::Ordering::AcqRel) + 1, core::sync::atomic::Ordering::Release);
        ferros_sys::wake(&NET_WANT, 1);
        self.all();
    }

    /// The network page closed: the screen under it back as it was, the handle as typed.
    fn net_close(&mut self) {
        // The watch ends: `wlan_thread` calls no more, so the driver scans no more.
        NET_WANT.store(0, core::sync::atomic::Ordering::Release);
        self.zero_text();
        (self.handle, self.len, self.chars, self.caret) = self.stash;
        for b in self.stash.0.iter_mut() {
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        self.mode = self.under;
        self.joining = false;
        self.all();
    }

    /// From the passphrase back to the list.
    fn net_list(&mut self) {
        self.zero_text();
        // The filter as it was when the network was picked.
        let (f, n, chars) = self.filter;
        self.handle[..n].copy_from_slice(&f[..n]);
        (self.len, self.chars, self.caret) = (n, chars, n);
        self.mode = Mode::Networks;
        self.all();
    }

    /// The text box emptied, its bytes overwritten (a passphrase never lingers in memory).
    fn zero_text(&mut self) {
        for b in self.handle.iter_mut() {
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        self.len = 0;
        self.chars = 0;
        self.caret = 0;
        self.pan.set(0);
    }

    /// The list's `k`th network from the last SCAN reply (pcie1: [scanning, count], then name length, name, dBm, flags): its name, signal and flags.
    fn net_entry(&self, k: usize) -> Option<(&[u8], i8, u8)> {
        // WHY `get`: the reply is another process's bytes (the driver's), its lengths unchecked here; a short or malformed one ends the list rather than indexing past the reply.
        let b = &self.nets[..self.nets_len];
        if b.len() < 2 || k >= b[1] as usize {
            return None;
        }
        let mut at = 2;
        for j in 0..=k {
            let n = *b.get(at)? as usize;
            let e = b.get(at + 1..at + 3 + n)?;
            if j == k {
                return Some((&e[..n], e[n] as i8, e[n + 1]));
            }
            at += 3 + n;
        }
        None
    }

    /// The page's top: below the console's circles, which run along the top of the glass over the mark's top three eighths. The text box sits here (`entry_at`), the list or the network picked under it (owner, 2026-11-09: "textbox needs to go up top to filter the networks").
    fn net_top(&self) -> usize {
        let (_, cy, r) = self.mark_at();
        cy - r * 5 / 8
    }

    /// The list's rows: their size, pitch, the first row's baseline and the list's foot (the band's), under the text box.
    fn net_rows(&self) -> (usize, usize, usize, usize) {
        let (b, epx) = self.entry_at();
        let px = self.k(self.w / 24);
        let pitch = px * 2;
        (px, pitch, b + epx / 2 + px * 11 / 8, self.net_band().1)
    }

    /// The rows' band: from under the text box down to the status line's rows.
    fn net_band(&self) -> (usize, usize) {
        let (b, epx) = self.entry_at();
        let (sb, spx) = self.status_at();
        (b + epx / 2, sb - spx * 3 / 2)
    }

    /// Row `k`'s pill (x0, y0, x1, y1): three quarters of the pitch tall, centred on its text's middle (a third of an em above the baseline), across all but a sixteenth of the width each side.
    fn net_row_rect(&self, k: usize) -> (usize, usize, usize, usize) {
        let (px, pitch, first, _) = self.net_rows();
        let mid = first + k * pitch - px / 3;
        (self.w / 16, mid - pitch * 3 / 8, self.w * 15 / 16, mid + pitch * 3 / 8)
    }

    /// Whether `name` holds the filter as typed, letters matched either case (an empty filter holds every name).
    fn net_matches(&self, name: &[u8]) -> bool {
        let f = &self.handle[..self.len];
        f.is_empty() || name.windows(f.len()).any(|w| w.eq_ignore_ascii_case(f))
    }

    /// The `k`th network the filter lets through, as `net_entry` gives it.
    fn net_visible(&self, k: usize) -> Option<(&[u8], i8, u8)> {
        let mut seen = 0;
        let mut j = 0;
        while let Some(e) = self.net_entry(j) {
            if self.net_matches(e.0) {
                if seen == k {
                    return Some(e);
                }
                seen += 1;
            }
            j += 1;
        }
        None
    }

    /// The network picked, as the last scan has it (signal and flags), if it was seen.
    fn net_found(&self) -> Option<(i8, u8)> {
        let pick = &self.pick.0[..self.pick.1];
        let mut j = 0;
        while let Some((name, dbm, flags)) = self.net_entry(j) {
            if name == pick {
                return Some((dbm, flags));
            }
            j += 1;
        }
        None
    }

    /// How many rows are shown: the networks the filter lets through, as many as fit above the list's foot.
    fn net_shown(&self) -> usize {
        let (px, pitch, first, foot) = self.net_rows();
        let mut k = 0;
        while self.net_visible(k).is_some() && first + k * pitch + px / 2 <= foot {
            k += 1;
        }
        k
    }

    /// The row whose pill holds `y`, among the rows shown.
    fn net_row_at(&self, y: i64) -> Option<usize> {
        (0..self.net_shown()).find(|&k| {
            let (_, y0, _, y1) = self.net_row_rect(k);
            (y0 as i64..y1 as i64).contains(&y)
        })
    }

    /// The screen's element under (x, y), as `pressed` names them: the button, `back`, or on the network page a row (rows only while no join runs).
    fn net_hit(&self, x: i64, y: i64) -> Option<u8> {
        let inside = |(x0, y0, x1, y1): (usize, usize, usize, usize)| (x0 as i64..x1 as i64).contains(&x) && (y0 as i64..y1 as i64).contains(&y);
        if self.button_label().is_some() && inside(self.button_at()) {
            return Some(0);
        }
        if self.mode == Mode::Networks && !self.joining {
            return self.net_row_at(y).map(|k| 16 + k as u8);
        }
        None
    }

    /// The pressed element drawn again (lit, or at rest once `pressed` is cleared).
    fn net_redraw(&self, what: u8) {
        if what >= 16 {
            self.net_draw();
        } else {
            self.button();
        }
    }

    /// A finger down: the element under it lit at once.
    fn net_press(&self, x: i64, y: i64) -> bool {
        let Some(e) = self.net_hit(x, y) else { return false };
        self.pressed.set(Some(e));
        self.net_redraw(e);
        true
    }

    /// The finger moved: off its element, the element goes back to rest and will not act.
    fn net_follow(&self, x: i64, y: i64) {
        if let Some(e) = self.pressed.get() {
            if self.net_hit(x, y) != Some(e) {
                self.pressed.set(None);
                self.net_redraw(e);
            }
        }
    }

    /// The finger lifted: the element it was still on acts (the button scans, joins or attests, `back` steps back, a row is picked).
    fn net_release(&mut self) {
        let Some(e) = self.pressed.take() else { return };
        self.net_redraw(e);
        match e {
            0 if self.mode == Mode::Pass => self.net_join(),
            // The list fills by itself (`wlan_thread`); while a join runs the button says so and does nothing.
            0 if self.mode == Mode::Networks => {}
            // The attest screen's own button (bind, unlock, mint, start over, cancel).
            0 => {
                self.attest();
                self.entry();
                self.button();
                self.words();
            }
            k if k >= 16 => self.net_pick((k - 16) as usize),
            _ => {}
        }
    }

    /// Under the text box: the networks the filter lets through (each a pill: its name, bright when this device can join it, quiet otherwise, and at the right its signal in dBm, or `kept` for the one the device keeps), or, once one is picked, that network alone, lit, with what the scan knows of it.
    fn net_draw(&self) {
        let (y0, y1) = self.net_band();
        self.surf()[y0 * self.w..y1 * self.w].fill(self.bg());
        let (px, pitch, first, foot) = self.net_rows();
        let picked = self.mode == Mode::Pass || self.joining;
        // The rows are text, not buttons (owner, 2026-11-09: "No buttons for the network, just a solid dark grey fill behind selected with bold text"): one flat dark grey behind the network picked, or behind the row under a finger while it is held.
        let lit = if picked { Some(0) } else { self.pressed.get().filter(|&e| e >= 16).map(|e| (e - 16) as usize) };
        if let Some(k) = lit {
            let (x0, ry0, x1, ry1) = self.net_row_rect(k);
            for y in ry0..ry1 {
                self.surf()[y * self.w + x0..y * self.w + x1].fill(grey(SELECTED));
            }
        }
        self.compose(y0, y1, || {
            if picked {
                let found = self.net_found();
                self.net_row_text(0, &self.pick.0[..self.pick.1], found.map(|f| f.0), found.map_or(0, |f| f.1), true);
                // What the scan knows of it, a line each under its pill.
                let mut lines: [Line; 4] = core::array::from_fn(|_| Line::new());
                let mut n = 0;
                match found {
                    None => {
                        lines[0] = tx(ferros_lang::Msg::NotSeenLastScan);
                        n = 1;
                    }
                    Some((dbm, flags)) => {
                        lines[n] = sx(ferros_lang::Say::Signal(signed(dbm as i64).as_str()));
                        n += 1;
                        let bands = [(5, "2.4 GHz"), (3, "5 GHz"), (6, "6 GHz")];
                        let mut first_band = true;
                        for (bit, name) in bands {
                            if flags >> bit & 1 != 0 {
                                let _ = core::fmt::Write::write_str(&mut lines[n], if first_band { "" } else { ", " });
                                let _ = core::fmt::Write::write_str(&mut lines[n], name);
                                first_band = false;
                            }
                        }
                        if !first_band {
                            n += 1;
                        }
                        lines[n] = tx(if flags & 1 != 0 { ferros_lang::Msg::Wpa2Personal } else if flags & 2 != 0 { ferros_lang::Msg::OpenNotJoined } else { ferros_lang::Msg::Wpa3NotJoined });
                        n += 1;
                        if flags & (1 << 4) != 0 {
                            lines[n] = tx(ferros_lang::Msg::KeptOnDevice);
                            n += 1;
                        }
                    }
                }
                for (j, l) in lines[..n].iter().enumerate() {
                    let b = first + pitch + j * px * 3 / 2;
                    if b + px / 2 > foot {
                        break;
                    }
                    window::text(self.display, self.text_to.get(), (self.w / 8) as i16, b as i16, px as u16, QUIET, l.as_bytes());
                }
            } else {
                for k in 0..self.net_shown() {
                    let Some((name, dbm, flags)) = self.net_visible(k) else { break };
                    self.net_row_text(k, name, Some(dbm), flags, lit == Some(k));
                }
            }
        });
    }

    /// Row `k`'s text: the name at the left (bright when joinable or picked), the signal (or `kept`) at the right; a name too long for the row at the scale ends in "..." short of the signal.
    fn net_row_text(&self, k: usize, name: &[u8], dbm: Option<i8>, flags: u8, lit: bool) {
        let (px, pitch, first, _) = self.net_rows();
        let b = first + k * pitch;
        let mut l = Line::new();
        if flags & (1 << 4) != 0 {
            l = tx(if wifi_joined() { ferros_lang::Msg::Connected } else { ferros_lang::Msg::KeptTag });
        } else if let Some(d) = dbm {
            // The signal in the person's base (dBm, a unit symbol, stays).
            l = signed(d as i64);
            let _ = core::fmt::Write::write_str(&mut l, " dBm");
        }
        let x = (self.w * 7 / 8) as i64 - self.measure(px, l.as_bytes()) / 4;
        window::text(self.display, self.text_to.get(), x as i16, b as i16, px as u16, QUIET, l.as_bytes());
        let (mut shown, mut n) = printable(name);
        let room = x - (self.w / 8) as i64 - (px / 2) as i64;
        if self.measure(px, &shown[..n]) / 4 > room {
            while n > 0 {
                n -= 1;
                shown[n..n + 3].copy_from_slice(b"...");
                if self.measure(px, &shown[..n + 3]) / 4 <= room {
                    break;
                }
            }
            n += 3;
        }
        let v = if lit || flags & 1 != 0 { TEXT } else { QUIET };
        window::text(self.display, self.text_to.get(), (self.w / 8) as i16, b as i16, px as u16, v, &shown[..n]);
        // Bold, as the typeface has no heavier weight: the name drawn again a twenty-fourth of an em to the right.
        if lit {
            window::text(self.display, self.text_to.get(), (self.w / 8 + px.div_ceil(24)) as i16, b as i16, px as u16, v, &shown[..n]);
        }
    }

    /// The page's status line: what it is doing, or what to do.
    fn net_status(&self) {
        let name = printable(&self.pick.0[..self.pick.1]);
        let name = core::str::from_utf8(&name.0[..name.1]).unwrap_or("");
        let scanning = self.nets_len >= 1 && self.nets[0] == 1;
        let count = if self.nets_len >= 2 { self.nets[1] } else { 0 };
        use ferros_lang::{Msg, Say};
        let l = match self.mode {
            _ if self.joining => sx(Say::JoiningNet(name)),
            Mode::Pass if self.net_joinable() => sx(Say::PassphraseFor(name)),
            Mode::Pass if self.net_found().is_none() => sx(Say::OutOfReach(name)),
            Mode::Pass => sx(Say::SecurityUnsupported(name)),
            _ if self.nets_len == 0 => tx(Msg::WifiStarting),
            _ if count == 0 && scanning => tx(Msg::LookingForNetworks),
            _ if count == 0 => tx(Msg::NoNetworksFound),
            _ if self.net_visible(0).is_none() => tx(Msg::NoNetworkMatches),
            _ => tx(Msg::TypeToNarrow),
        };
        self.status(l.as_str());
    }

    /// The list as `wlan_thread` last published it, kept and drawn when it changed (no call here). Until the driver first answers, the page stays as it was ("The WiFi is starting.").
    fn net_take(&mut self) -> bool {
        let Some((seq, (out, n))) = nets_take(self.nets_seen) else { return false };
        self.nets_seen = seq;
        if n < 2 {
            return false;
        }
        if n == self.nets_len && out[..n] == self.nets[..n] {
            return false;
        }
        self.nets[..n].copy_from_slice(&out[..n]);
        self.nets_len = n;
        self.net_draw();
        self.net_status();
        true
    }

    /// A network picked: its passphrase is typed next.
    fn net_pick(&mut self, k: usize) {
        let Some((name, _, _)) = self.net_visible(k) else { return };
        let n = name.len();
        let mut pick = [0u8; 32];
        pick[..n].copy_from_slice(name);
        self.pick = (pick, n);
        // The filter kept for `back`; the text box takes the passphrase.
        // 32 characters of up to four bytes each (`type_char`'s limit for the filter).
        let mut f = [0u8; 128];
        f[..self.len].copy_from_slice(&self.handle[..self.len]);
        self.filter = (f, self.len, self.chars);
        self.zero_text();
        self.mode = Mode::Pass;
        self.all();
    }

    /// Whether the network picked is in range and one this device can join (the driver's flag bit 0: WPA2-PSK outside 6 GHz).
    fn net_joinable(&self) -> bool {
        self.net_found().is_some_and(|f| f.1 & 1 != 0)
    }

    /// Whether the text typed can be a WPA2 passphrase: 8 to 63 ASCII characters.
    /// WHY: it is a person's typing, and IEEE 802.11's passphrase to key mapping is defined for that range alone.
    /// PROOF: the driver refuses any other (its answer 1, said as `PassphraseLength`), so a join offered outside it could only be refused.
    fn pass_ok(&self) -> bool {
        let pass = &self.handle[..self.len];
        (8..=63).contains(&pass.len()) && pass.is_ascii()
    }

    /// JOIN: the network picked and the passphrase typed, handed to the WiFi driver, which keeps them and joins (the page then waits for the link: `net_poll`). The request's bytes and the text box overwritten after.
    fn net_join(&mut self) {
        let (name, n) = self.pick;
        let pass = &self.handle[..self.len];
        if !self.pass_ok() {
            self.status(sx(ferros_lang::Say::PassphraseLength { min: 8, max: 63 }).as_str());
            return;
        }
        let mut q = [0u8; 2 + 32 + 63];
        q[0] = 5;
        q[1] = n as u8;
        q[2..2 + n].copy_from_slice(&name[..n]);
        q[2 + n..2 + n + pass.len()].copy_from_slice(pass);
        let len = 2 + n + pass.len();
        let mut out = [0u8; 8];
        let r = ferros_sys::call_live(cap(self.grants, S_WLAN), &q[..len], &mut out);
        for b in q.iter_mut() {
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        match (r, out[0]) {
            (r, _) if r == ferros_sys::ERR || r == 0 => self.status(tx(ferros_lang::Msg::WifiNotAnswering).as_str()),
            (_, 0) => {
                self.zero_text();
                self.joining = true;
                self.mode = Mode::Networks;
                self.entry();
                self.button();
                self.net_status();
            }
            (_, 1) => self.status(sx(ferros_lang::Say::PassphraseLength { min: 8, max: 63 }).as_str()),
            (_, 3) => self.status(tx(ferros_lang::Msg::AlreadyOnNetwork).as_str()),
            _ => self.status(tx(ferros_lang::Msg::CouldNotKeepNetwork).as_str()),
        }
    }

    /// The page's turn of the main loop: while a join runs, its outcome (the data link up closes the page; the driver answering STATUS again with no link means it failed); otherwise the list as `wlan_thread` last had it.
    fn net_poll(&mut self) -> bool {
        if !self.joining {
            // The driver's list as `wlan_thread` has it: a page opened before the driver serves fills the moment it does (owner, 2026-11-09: "I waited there for a minute, then I pressed scan and it immediately populated").
            return self.net_take();
        }
        // While it joins, the driver answers nothing (a call would hold this screen until the join ended): its WiFi link's measures in the facts say how it goes. STATE 2: joined (the page closes; the address follows). JOIN 1-3: it failed, and why.
        let f = ferros_sys::facts();
        let wifi = |kind: u16| f.0[33 + 8..41 + 8].iter().filter_map(|&m| ferros_sys::measure_of(m)).find(|m| m.0 == kind).map(|m| m.1);
        if wifi(ferros_sys::measure::STATE) == Some(2) {
            self.net_close();
            return true;
        }
        let outcome = match wifi(ferros_sys::measure::JOIN) {
            Some(o @ 1..=3) => o,
            _ => return false,
        };
        self.joining = false;
        self.mode = Mode::Pass;
        let shown = printable(&self.pick.0[..self.pick.1]);
        let name = core::str::from_utf8(&shown.0[..shown.1]).unwrap_or("");
        let l = sx(match outcome {
            1 => ferros_lang::Say::OutOfReach(name),
            3 => ferros_lang::Say::DidNotAnswer(name),
            _ => ferros_lang::Say::RefusedPassphrase(name),
        });
        self.status(l.as_str());
        self.entry();
        self.button();
        true
    }

    /// The keyboard's rows: from its top to the bar's foot at its lowest (on the app's circle, its bottom).
    fn kb_rows(&self) -> (usize, usize) {
        (self.kb.top, self.kb.bottom)
    }

    /// One key drawn lit or at rest, onto the glass: into the frame buffer, its label drawn in by the display (on the board's target, then read back, as `board` bakes its labels, so a later present of these rows keeps it), then the keyboard's rows presented and shown.
    /// Since the sandbox (730cb8a, 2026-11-03) the frame buffer is ahau's own, not the shown surface: a key drawn into it and shown without a present never reached the glass, so a press stopped brightening its key.
    /// Only the key's own rows: laid first from the board on show, since the frame buffer's keyboard rows are also where a board is drawn ahead (`board`, at start and at a press), so they can hold a board not on show (the upper-case one flashed at the first press, 2026-11-04); the whole keyboard's rows took 20-53 ms a press.
    fn light(&self, key: Key, lit: bool) {
        let (y0, y1) = self.kb.key_rows(key);
        let (top, bottom) = self.kb_rows();
        if (bottom - top) * self.w <= BOARD_PIXELS {
            self.lay_board(self.shown_board.get(), y0, y1);
        }
        // The same to the display's keys, at this press's show.
        // No key has no bit (`tint_index` gives it key 0's).
        let bit = if matches!(key, Key::None) { 0 } else { 1u64 << Keyboard::tint_index(key) };
        self.keys_lit.set(if lit { self.keys_lit.get() | bit } else { self.keys_lit.get() & !bit });
        self.keys_due.set(true);
        unsafe { NLABELS = 0 };
        self.kb.draw_key(self.surf(), key, lit, &mut self.label());
        let (tb, _) = self.target();
        self.put_rows(tb, y0, y1);
        self.replay_labels(tb);
        self.get_rows(tb, y0, y1);
        self.present(y0, y1);
        self.show();
        if self.words_shown.get() {
            self.words();
            self.show();
        }
    }

    /// Where a board is drawn and painted before it shows: the back surface (its base and pixels), or, without one, the screen itself.
    fn target(&self) -> (u64, &'static mut [u64]) {
        (if self.back != 0 { self.back } else { self.base }, self.surf())
    }

    /// The board for `kb` (its keys, labels and case, untinted), as a slot of BOARDS: kept, or drawn now into the slot not on show — every key and label through the display (some 50 ms), its greys read back, each pixel's key and tint weight worked out. The key map is the board on show's when the layout and face are the same (a shift, the left key), else hit-tested afresh (some 37 ms).
    fn board(&self, kb: &Keyboard) -> usize {
        let key = board_key(kb);
        let mut keys = self.boards.get();
        if let Some(slot) = (0..2).find(|&i| keys[i] == Some(key)) {
            return slot;
        }
        let shown = self.shown_board.get();
        let slot = 1 - shown;
        let (top, bottom) = self.kb_rows();
        let w = self.w;
        let (tb, t) = self.target();
        let mut plain = kb.clone();
        plain.tint = None;
        plain.draw(t, &mut self.label());
        self.put_rows(tb, top, bottom);
        self.replay_labels(tb);
        self.get_rows(tb, top, bottom);
        let boards = unsafe { &mut *(&raw mut BOARDS) };
        let (b, other) = if slot == 0 { let (x, y) = boards.split_at_mut(1); (&mut x[0], &y[0]) } else { let (x, y) = boards.split_at_mut(1); (&mut y[0], &x[0]) };
        let n = (bottom - top) * w;
        let same = keys[shown].is_some_and(|k| k.0 == key.0 && k.1 == key.1);
        if same {
            b.index[..n].copy_from_slice(&other.index[..n]);
        }
        let label = honeycomb::LABEL as u64;
        for y in top..bottom {
            for x in 0..w {
                let i = (y - top) * w + x;
                let p = t[y * w + x] & 0xFFFF;
                b.base[i] = p as u16;
                let tr = if t[y * w + x] >> 63 != 0 { 16384 } else { t[y * w + x] >> 49 & 0x3FFF };
                b.clear[i] = (tr * 255 >> 14) as u8;
                let k = if same {
                    b.index[i] as usize
                } else {
                    let k = match kb.hit(x as i64, y as i64) {
                        Key::None => 64,
                        k => Keyboard::tint_index(k),
                    };
                    b.index[i] = if k == 64 { 0 } else { k as u8 };
                    k
                };
                let f = if k < 48 { honeycomb::KEY } else { honeycomb::BAR_KEY };
                // Off the keys (k 64, kept as key 0) no tint at all: the pixel stays the grey it was drawn.
                b.weight[i] = if k == 64 || p >= label { 0 } else if p <= f { 1 << 14 } else { (((label - p) << 14) / (label - f)) as u16 };
            }
        }
        keys[slot] = Some(key);
        self.boards.set(keys);
        slot
    }

    /// The keyboard on the glass as `self.kb` stands: its board (`board`), the rainbow laid on from the base in one pass (three multiplies a channel), the shift key drawn over it as it stands (off, once or lock; it has no label), then copied in whole, so the display never composes it half done. Its rows: the keyboard's, from its top to the bar's foot.
    fn show_board(&self) {
        // The board whole and at rest to the display's keys, at the next show.
        self.keys_lit.set(0);
        self.keys_due.set(true);
        let (top, bottom) = self.kb_rows();
        let n = (bottom - top) * self.w;
        // WHY: the board's size follows the panel's; one too big for BOARDS is drawn tinted the slow way (every key and label again) instead of indexing past it.
        if n > BOARD_PIXELS {
            self.kb.draw(self.surf(), &mut self.label());
            self.present(top, self.h);
            self.replay_labels(self.base);
            return;
        }
        let t0 = now();
        let slot = self.board(&self.kb);
        let t1 = now();
        self.lay_board(slot, top, bottom);
        let t2 = now();
        self.present(top, bottom);
        let t3 = now();
        self.shown_board.set(slot);
        // While joining, the words go under the board just laid (`words` composes the keyboard's rows with them).
        if self.words_shown.get() {
            self.words();
        }
        // The lift's stages, for its console line (`Touch::Tap`): the board (drawn or kept), the tint pass, the present.
        let us = |a: u64, b: u64| b.wrapping_sub(a) * 1_000_000 / freq();
        unsafe { LIFT_US[1..4].copy_from_slice(&[us(t0, t1), us(t1, t2), us(t2, t3)]) };
    }

    /// Rows y0..y1 (inside the keyboard's) of board `slot` laid into the frame buffer in the handle's tints, the shift key's ▲ on top: what `show_board` presents.
    fn lay_board(&self, slot: usize, y0: usize, y1: usize) {
        let (top, w) = (self.kb_rows().0, self.w);
        let b = unsafe { &(*(&raw const BOARDS))[slot] };
        let t = self.surf();
        let tint = self.kb.tint.unwrap_or([[1 << 14; 3]; 64]);
        for i in (y0 - top) * w..(y1 - top) * w {
            t[top * w + i] = board_px(b, &tint, i) | clear_bits(b.clear[i]);
        }
        self.kb.draw_key(t, Key::Bar(honeycomb::B_SHIFT), false, &mut |_, _, _, _, _| {});
    }

    /// A finger is down on `key`: if its tap will change the board (a shift, a page, a layout, the letter ending a one-letter shift), that board is drawn now (`prepare_board`), the way the mark's next frame is rendered ahead by its thread, so the lift is a tint and a copy.
    fn prepare(&self, key: Key) {
        let mut next = self.kb.clone();
        next.tap(key);
        if board_key(&next) != board_key(&self.kb) {
            self.prepare_board(&next);
        }
    }

    /// Board `kb` drawn ahead into BOARDS. Only into the back surface: drawn on the screen it would show untinted. And only one that fits (`show_board`'s check).
    fn prepare_board(&self, kb: &Keyboard) {
        if self.back != 0 && (self.kb_rows().1 - self.kb_rows().0) * self.w <= BOARD_PIXELS {
            self.board(kb);
        }
    }

    /// The state line, then what an approve approves (ahau_core::approve): the words the person's language has for the request's kind, never anything the requester wrote. The charge cap's in the person's base, in mV.
    fn approve_words(&self) -> Line {
        use ahau_core::approve as ap;
        use ferros_lang::Msg;
        let Some(r) = self.approve else { return Line::new() };
        let l = match (r.kind, r.arg as u8) {
            (ap::ATTEST_AT_BOOT_ON, _) => tx(Msg::ApproveAttestAtBootOn),
            (ap::ATTEST_AT_BOOT_OFF, _) => tx(Msg::ApproveAttestAtBootOff),
            (ap::ANDROID_ON, _) => tx(Msg::ApproveAndroidOn),
            (ap::REMOVE_DEVICE, _) => tx(Msg::ApproveRemoveDevice),
            (ap::GUARD_OFF, ap::guard::CHARGE_CAP) => tx(Msg::ApproveGuardOffChargeCap),
            (ap::GUARD_OFF, _) => tx(Msg::ApproveGuardOffDeveloper),
            (ap::CHARGE_CAP, _) => {
                let mut mv = signed(r.arg as i64);
                let _ = core::fmt::Write::write_str(&mut mv, " mV");
                sx(ferros_lang::Say::ApproveChargeCap(mv.as_str()))
            }
            (ap::FLEET_ADD, _) => tx(Msg::ApproveFleetAdd),
            // The Security page's (fgtw::security; owner, 2026-11-24): the device a revoke names is said by kind alone, never by text the requester could choose.
            (ap::SHRED, _) => tx(Msg::ApproveShred),
            (ap::REVOKE, _) => tx(Msg::ApproveRevoke),
            (ap::REINSTATE, _) => tx(Msg::ApproveReinstate),
            // "Allow unlocking" (docs/FLASHER.md "Updating while locked" (b)), its number the new value: 1 on, 0 off (Request::new takes no other).
            (ap::ALLOW_UNLOCK, 1) => tx(Msg::ApproveAllowUnlockingOn),
            (ap::ALLOW_UNLOCK, _) => tx(Msg::ApproveAllowUnlockingOff),
            // An update (docs/FLASHER.md "Updating while locked" (a)): its number names the image, which the screen does not say; the kernel writes only the image it checked.
            (ap::UPDATE, _) => tx(Msg::ApproveUpdate),
            // Device remote control, on and off (docs/FLEET-SESSION.md "Device remote control, the switch"; the owner as relayed by the Photon session, 2026-12-08: "attest gated both ways").
            (ap::REMOTE_CONTROL_ON, _) => tx(Msg::ApproveRemoteControlOn),
            (ap::REMOTE_CONTROL_OFF, _) => tx(Msg::ApproveRemoteControlOff),
            // A computer admitted (docs/KISTS.md "A signed offer"; owner, 2026-12-09: "get that tap to stow thing gone so you can do it without me"): the first bytes of its key, from the request's number alone (`host_words`, the same the computer prints), so the person approves the computer in front of them and no other. Never its name: that is the computer's own text.
            (ap::HOST_ADMIT, _) => {
                let mut number = Line::new();
                let _ = ap::host_words(r.arg, &mut number);
                sx(ferros_lang::Say::ApproveHostAdmit(number.as_str()))
            }
            // Every admitted computer forgotten.
            (ap::HOST_OFF, _) => tx(Msg::ApproveHostOff),
            _ => tx(Msg::ApproveDeveloper),
        };
        // The state line first, as on the plain screen (owner, 2026-11-24), then what is approved under it.
        let mut out = tx(self.first_line());
        let _ = core::fmt::Write::write_str(&mut out, "\n");
        let _ = core::fmt::Write::write_str(&mut out, l.as_str());
        out
    }

    fn prompt(&self) -> Line {
        use ferros_lang::{Fleet, Msg};
        match self.mode {
            // The screen's words (owner, 2026-10-31: simple and direct; AUTH.md "What the attest screen says"), in the person's language; the fleet's and identity's are fgtw's, the same Photon shows.
            // An approve: what is approved, in the person's words from the request's kind alone, then what to do.
            Mode::Fresh if self.approve.is_some() => self.approve_words(),
            // The state line (owner, 2026-11-24: "1 device, 1 identity"), never whose.
            Mode::Fresh => tx(self.first_line()),
            // No data link, nothing can be found: said so rather than looking (owner, 2026-11-09). The loop redraws it when a link comes or goes.
            Mode::Looking if !ferros_sys::data_link_up(&ferros_sys::facts()) => tx(Msg::WaitingConnectivity),
            Mode::Looking => tx(Msg::FindingIdentity),
            // The join (owner, 2026-11-22): asked first, then how to finish it, NFC first and the touch to add second; the words only behind the button.
            Mode::Join => tx(Msg::JoinTogether),
            Mode::Bound => fl(Fleet::BoundWaitingKeys),
            Mode::Mint => tx(Msg::MintPrompt),
            Mode::Grey if !ferros_sys::data_link_up(&ferros_sys::facts()) => tx(Msg::WaitingConnectivity),
            Mode::Grey => tx(Msg::NoAnswerYet),
            Mode::Wrong => tx(Msg::RecordMismatch),
            Mode::Owned => fl(Fleet::OwnedByOther),
            // The People page's add (docs/FACETS.md "People"): their handle, then the name the person gives them.
            Mode::Words(2) => tx(Msg::TypeTheirHandle),
            Mode::Words(3) => tx(Msg::WhatDoYouCallThem),
            Mode::Words(_) => fl(Fleet::TypeWords),
            Mode::Hosting | Mode::Keys => Line::new(),
            // The approve's removal: waiting for the identity service to hold the identity, then under way (the power goes when it is done).
            Mode::Removing if self.remove_keys.is_some() => tx(Msg::FindingIdentity),
            Mode::Removing if self.shredding => tx(Msg::ShreddingDevice),
            Mode::Removing => tx(Msg::RemovingDevice),
            Mode::Told => tx(self.told),
            // The network page writes its own lines (`net_status`); the update's screen its one line under the bar (`update_screen`).
            Mode::Networks | Mode::Pass | Mode::Updating | Mode::Updated | Mode::Written => Line::new(),
        }
    }

    /// Whether the display took the window.
    /// The window shown, and the keyboard handed to the display when it is owed (`keys_send`): before the show where the display takes it (the window is on the glass), so the one frame holds the keys as they stand; else after the show that puts the window there, with a second show for the keys' frame.
    /// In this step the keys are still drawn here too (`show_board`, `light`): a display that does not take the op leaves those on the glass.
    fn show(&self) -> bool {
        let due = self.keys_due.replace(false);
        if due && self.keys_send() {
            return self.show_now();
        }
        let shown = self.show_now();
        if due && self.keys_send() {
            self.show_now();
        }
        shown
    }

    /// The keyboard as it stands to the display (op 104, ferros_sys `window::OP_KEYS`), which draws it on the GPU in front of this window: the layout, the page, shift, alt, the keys lit, the tints and the bar's words; on its black surround for the system keyboard. Whether the display took it.
    fn keys_send(&self) -> bool {
        let kb = &self.kb;
        let mut m = alloc::vec::Vec::with_capacity(1 << 9);
        let flags = window::KEYS_UP | if kb.alt { window::KEYS_ALT } else { 0 } | if self.mode == Mode::Keys { window::KEYS_SURROUND } else { 0 } | if kb.tint.is_some() { window::KEYS_TINTS } else { 0 };
        m.extend_from_slice(&[window::OP_KEYS, flags]);
        m.extend_from_slice(&self.base.to_le_bytes());
        m.extend_from_slice(&[kb.layout as u8, kb.page as u8, kb.shift as u8]);
        m.extend_from_slice(&self.keys_lit.get().to_le_bytes());
        if let Some(t) = &kb.tint {
            for c in t.iter().flatten() {
                m.extend_from_slice(&c.to_le_bytes());
            }
        }
        for w in core::iter::once(kb.left).chain(kb.bar) {
            // WHY the cut: a word's length is a byte in the op; the bar's words are a few letters, and one past 255 bytes is sent as nothing and not as part of a character.
            let w = if w.len() < 256 { w } else { "" };
            m.push(w.len() as u8);
            m.extend_from_slice(w.as_bytes());
        }
        let mut r = [0u8; 4];
        let taken = ferros_sys::call(self.display, &m, &mut r) >= 1 && r[0] == 0;
        self.keys_sent.set(taken);
        taken
    }

    /// The keyboard is no longer on this screen: the display's keys taken down (their rows are published by the next show).
    fn keys_gone(&self) {
        self.keys_due.set(false);
        self.keys_lit.set(0);
        if self.keys_sent.replace(false) {
            let mut m = [0u8; 10];
            (m[0], m[1]) = (window::OP_KEYS, 0);
            m[2..10].copy_from_slice(&self.base.to_le_bytes());
            let mut r = [0u8; 4];
            ferros_sys::call(self.display, &m, &mut r);
        }
    }

    fn show_now(&self) -> bool {
        // The system keyboard: its rows alone, from the keys' top to the screen's bottom, at the input level over the app in front; only they changed.
        if self.mode == Mode::Keys {
            let top = self.kb.top as u16;
            let rows = (self.h - self.kb.top) as u16;
            return window::show_changed(self.display, self.base, 0, top, self.w as u16, rows, window::INPUT, window::WORKING, (0, top, self.w as u16, rows));
        }
        // Opaque, said to the display: it reads nothing the attest screen covers and gives every pixel's touch to it (`solid_out` keeps the promise).
        window::show_full(self.display, self.base, 0, 0, self.w as u16, self.h as u16, window::SYSTEM, window::WORKING, (0, 0, self.w as u16, self.h as u16), window::OPAQUE)
    }

    /// The entry line's rows alone presented (`window::show_changed`): a blinkey tick changes nothing else, and a whole show republishes the screen in every dither phase (four full-screen publishes, some 33 ms each on the X3, 2026-11-01).
    fn show_entry(&self) {
        let (b, px) = self.entry_at();
        let (y0, y1) = (b - px * 3 / 2, b + px / 2);
        window::show_full(self.display, self.base, 0, 0, self.w as u16, self.h as u16, window::SYSTEM, window::WORKING, (0, y0 as u16, self.w as u16, (y1 - y0) as u16), window::OPAQUE);
    }

    /// The typed handle gone from memory.
    fn wipe(&mut self) {
        for b in self.handle.iter_mut() {
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        self.len = 0;
        self.chars = 0;
        self.caret = 0;
        publish_fresh_text(&[], true);
    }

    /// The attest button (or a mint's second enter): a first entry derives the proof and hands the roots to the client; a mint confirms; wrong starts over; a join's words are shown on asking (Join). No answer has no button, and a confirmed join closes only when the fleet binds the device.
    fn attest(&mut self) {
        match self.mode {
            Mode::Words(_) => {
                self.end_words(true);
                return;
            }
            Mode::Hosting | Mode::Keys | Mode::Removing => return,
            // Done, after an approve's removal that did not start: the device is unlocked (the approve's attest), so the screen goes.
            Mode::Told => self.host_words(),
            // "Not in range? Show words to copy/paste or dictate": the words shown, the button gone.
            Mode::Join if !self.words_open => {
                // The explicit edge on which the identity service also puts the request in fgtw.org's registry, the last rung (fgtw op 32 [2]): a fleet device not in range finds it there by the words.
                let mut o = [0u8; 4];
                let _ = ferros_sys::call_live(cap(self.grants, S_FGTW_EP), &[32, 2], &mut o);
                console(self.grants, b"ahau: the pairing words shown (not in range); the request to fgtw.org too\n");
                self.words_open = true;
                self.all();
                return;
            }
            Mode::Join | Mode::Grey => return,
            Mode::Wrong | Mode::Owned => {
                self.mode = Mode::Fresh;
                self.status(self.prompt().as_str());
                self.words();
                return;
            }
            Mode::Looking => return,
            _ => {}
        }
        if self.chars == 0 {
            return;
        }
        let mut seed = match core::str::from_utf8(&self.handle[..self.len]).ok().map(ahau_core::identity_seed) {
            Some(Ok(s)) => s,
            // Unreachable by construction: the encoder's table is generated from the keyboard's own characters (ahau_core build.rs), so a key without a code fails the build. Said on the console, not the screen.
            _ => {
                console(self.grants, b"ahau: the handle has a character the encoder has no code for (the keyboard and ahau_core out of step?)\n");
                return;
            }
        };
        // The person's space (AUTH.md): unlocked from the seed at once; the memory-hard proof is the identity service's business (the public registry), not the unlock's. One identity per device: on a device its fleet has bound, the kernel opens only that identity's space, so an open space there is the device's own person and the screen goes now, the proof made behind it; another handle is refused. On a device not bound yet the look-up and the join run as before (closing on "the space is not empty" closed Brittany's screen before her join, 2026-10-31).
        if self.mode == Mode::Fresh {
            // An approve waiting: the kernel applies its change at this try (or holds it for the process that carries it out) when the handle is the person's; when it is not, the request waits as it was and so does this screen's copy (ahau_core::approve `after_try`; owner, 2026-12-08: "if they type it wrong ... it shouldn't cancel").
            // With the person present (asked before the try) the kernel compares and locks nothing, whichever way it comes out; `Opened` is then "the person's" and `Belongs` "not theirs".
            let approving = self.approve;
            let present = approving.is_some() && ferros_sys::identity_unlocked(cap(self.grants, S_UNLOCK)) == Some(true);
            let tried = ferros_sys::unlock_identity(cap(self.grants, S_UNLOCK), &seed);
            self.approve = ahau_core::approve::after_try(approving, matches!(tried, ferros_sys::Unlock::Opened(_)));
            match tried {
                // The removal approved: carried out from here, the screen staying up until the power goes (`remove_approved`).
                ferros_sys::Unlock::Opened(_) if approving.is_some_and(|r| r.kind == ahau_core::approve::REMOVE_DEVICE) => {
                    console(self.grants, b"ahau: approved: remove this device\n");
                    self.shredding = false;
                    self.remove_approved(&mut seed);
                    return;
                }
                // A shred approved (fgtw::security): carried out as the removal is, without the departure (`remove_go`, op 33 [2]), the screen staying up until the restart.
                ferros_sys::Unlock::Opened(_) if approving.is_some_and(|r| r.kind == ahau_core::approve::SHRED) => {
                    console(self.grants, b"ahau: approved: shred this device's copy of the identity\n");
                    self.shredding = true;
                    self.remove_approved(&mut seed);
                    return;
                }
                // An update approved: the screen stays while the kernel writes it, the bar and its line in place of the entry and the keyboard (`update_screen`), and goes after as it would have gone at the approve.
                ferros_sys::Unlock::Opened(_) if approving.is_some_and(|r| r.kind == ahau_core::approve::UPDATE) && UPDATE_HEARD.load(core::sync::atomic::Ordering::Acquire) => {
                    console(self.grants, b"ahau: approved: the update; the screen stays while the kernel writes it
");
                    self.update_approved(present, &mut seed)
                }
                // Approved with the person present all along, and nothing of it for the identity service to take with the roots (ahau_core::approve `hands_roots`): the screen goes and they are where they were, the identity service and everything else as it was (owner, 2026-12-08: "So back button needs to actually go back").
                ferros_sys::Unlock::Opened(_) if approving.is_some_and(|r| !r.hands_roots()) && self.approve_goes(present) => {
                    scrub(&mut seed);
                    console(self.grants, b"ahau: approved; the kernel applied it (or holds it for the process that carries it out); nothing was locked: the screen goes\n");
                    self.host_words()
                }
                // Opened on a bound device: this is the identity the device belongs to (and an approve's change is applied). The roots go to the identity service, as after any attest: after an approve with the person present that is a revoke and a reinstatement alone (`hands_roots`).
                ferros_sys::Unlock::Opened(_) if ferros_sys::identity_bound(cap(self.grants, S_UNLOCK)) == Some(true) => {
                    if approving.is_some() {
                        console(self.grants, b"ahau: approved; the kernel applied it; the roots go to the identity service again\n");
                    }
                    self.unlocked_known(&mut seed)
                }
                ferros_sys::Unlock::Opened(_) => console(self.grants, b"ahau: unlocked; this device is not bound to a fleet yet: looking the identity up\n"),
                ferros_sys::Unlock::Belongs => {
                    scrub(&mut seed);
                    console(self.grants, b"ahau: refused: the handle does not open this bound device\n");
                    // A failed try at an approve (owner, 2026-12-08: it does not cancel): nothing applied, the request still waits, whoever was present still is, and the screen is the approve's still: the button says Approve, the denial below stands on the status line until the next press, which puts the approve's words back (`prompt`).
                    if approving.is_some() {
                        console(self.grants, if present { b"ahau: the approve's attest failed; nothing applied, the request still waits, the person stays present\n".as_slice() } else { b"ahau: the approve's attest failed; nothing applied, the request still waits, the device stays locked\n" });
                    }
                    // The handle stays as typed, the caret at its end (owner, 2026-11-11: "not have it clear the handle if you attest with a wrong letter, usually it's just one that needs fixed"): a handle is not a secret (owner, 2026-10-28), and the seed derived from it was never kept.
                    self.caret = self.len;
                    // One refusal for every handle that does not open this bound device, its own mistyped or another identity's alike: the kernel cannot tell them apart, nothing is looked up, and nothing says whether such an identity exists.
                    self.status(tx(ferros_lang::Msg::DeniedNotThisIdentity).as_str());
                    self.denied.set(true);
                    self.entry();
                    return;
                }
                ferros_sys::Unlock::Failed => {
                    console(self.grants, b"ahau: the identity could not be unlocked (no Unlock right, or no ira)\n");
                    // With an approve waiting nothing was opened and nothing is looked up: the request still waits and the screen stays the approve's.
                    if approving.is_some() {
                        scrub(&mut seed);
                        self.caret = self.len;
                        self.entry();
                        return;
                    }
                }
            }
        }
        match self.mode {
            Mode::Fresh => {
                // The same handle again this session (after `back`) finds its proof in the identity's space, which the unlock above opened (`proof_for`): no second derivation, and no copy of the roots kept here (until 2026-11-17 the session's seed and proof were, for this).
                let mut proof = self.proof_for(&seed, true);
                // The roots to the client in RAM; it keeps them on disk only if unlock-at-boot is on.
                self.send_roots(&seed, &proof);
                scrub(&mut seed);
                scrub(&mut proof);
                console(self.grants, b"ahau: roots set; their thread hands them to fgtw\n");
                self.wipe();
                self.mode = Mode::Looking;
                self.status(self.prompt().as_str());
            }
            Mode::Mint => {
                self.status(tx(ferros_lang::Msg::Minting).as_str());
                self.entry();
                self.show();
                // The handle typed again goes to the identity service with the mint (fgtw op 2): it holds the roots handed over and compares the two; this screen kept no seed to compare with (2026-11-17).
                let mut m = [0u8; 33];
                m[0] = 2;
                m[1..].copy_from_slice(&seed);
                scrub(&mut seed);
                let mut out = [0u8; 600];
                let n = ferros_sys::call_live(cap(self.grants, S_FGTW_EP), &m, &mut out);
                scrub(&mut m);
                let r = if n == ferros_sys::ERR || n == 0 { 255 } else { out[0] };
                match r {
                    // Not the handle typed first: nothing minted; type it again.
                    6 => {
                        self.status(fl(ferros_lang::Fleet::HandlesDontMatch).as_str());
                    }
                    0 => {
                        console(self.grants, b"ahau: minted; this device is the identity's first member\n");
                        self.mark_member();
                        self.attested();
                    }
                    4 => {
                        // Another device's genesis won the handle first: it has a fleet now, and this device joins it as any does: the identity service's next word (state 11) carries it on.
                        self.mode = Mode::Looking;
                        self.all();
                    }
                    _ => {
                        let mut l = Line::new();
                        let _ = core::fmt::Write::write_fmt(&mut l, format_args!("ahau: mint refused, client says {r}\n"));
                        console(self.grants, l.as_bytes());
                        self.status(tx(ferros_lang::Msg::MintingFailed).as_str());
                    }
                }
            }
            _ => scrub(&mut seed),
        }
    }

    /// Attest with a tag (AUTH.md; owner, 2026-11-05: the tag in his glasses, no handle typed): the kernel opens what it keeps for this tag and unlocks its identity as a typed handle's seed would, handing the seed back. On a bound device the screen goes now (`unlocked_known`); on one not bound yet the look-up and join run as after a first entry. Refused: the denial on the status line, cleared by the next press. True when it opened.
    /// An approve waiting is settled by the tag as by a typed handle (owner, 2026-11-24: "cannot use a tag, prolly should be able to"): the kernel applies it when the tag opens and leaves it waiting when it does not (owner, 2026-12-08: "if they type it wrong or tap it shouldn't cancel"; a refused tag dropped a checked update's approve on 2026-12-07), the screen still the approve's with the tag's denial on its status line. Attest at boot on is the exception (a tag never keeps the seed): the tag is not offered for it (the main loop) and the kernel refuses one.
    fn tag_attest(&mut self, uid: &[u8]) -> bool {
        let mut seed = [0u8; 32];
        let approving = self.approve;
        // As a typed handle's try (`attest`): with the person present the kernel compares the tag's seed with theirs and locks nothing.
        let present = approving.is_some() && ferros_sys::identity_unlocked(cap(self.grants, S_UNLOCK)) == Some(true);
        let tried = ferros_sys::unlock_by_tag(cap(self.grants, S_UNLOCK), uid, &mut seed);
        self.approve = ahau_core::approve::after_try(approving, matches!(tried, ferros_sys::Unlock::Opened(_)));
        match tried {
            // The removal approved by the tag: carried out as after a typed handle (`remove_approved`).
            ferros_sys::Unlock::Opened(_) if approving.is_some_and(|r| r.kind == ahau_core::approve::REMOVE_DEVICE) => {
                console(self.grants, b"ahau: approved by a kept tag: remove this device\n");
                self.shredding = false;
                self.remove_approved(&mut seed);
                true
            }
            ferros_sys::Unlock::Opened(_) if approving.is_some_and(|r| r.kind == ahau_core::approve::SHRED) => {
                console(self.grants, b"ahau: approved by a kept tag: shred this device's copy of the identity\n");
                self.shredding = true;
                self.remove_approved(&mut seed);
                true
            }
            // An update approved by the tag: drawn as after a typed handle (`update_approved`).
            ferros_sys::Unlock::Opened(_) if approving.is_some_and(|r| r.kind == ahau_core::approve::UPDATE) && UPDATE_HEARD.load(core::sync::atomic::Ordering::Acquire) => {
                console(self.grants, b"ahau: approved by a kept tag: the update; the screen stays while the kernel writes it
");
                self.update_approved(present, &mut seed)
            }
            // Approved by the tag with the person present all along: the screen goes, as after a typed handle (`attest`).
            ferros_sys::Unlock::Opened(_) if approving.is_some_and(|r| !r.hands_roots()) && self.approve_goes(present) => {
                scrub(&mut seed);
                console(self.grants, b"ahau: approved by a kept tag; the kernel applied it (or holds it for the process that carries it out); nothing was locked: the screen goes\n");
                self.host_words()
            }
            ferros_sys::Unlock::Opened(_) if ferros_sys::identity_bound(cap(self.grants, S_UNLOCK)) == Some(true) => {
                console(self.grants, if approving.is_some() { b"ahau: approved by a kept tag; the kernel applied it; the roots go to the identity service again\n".as_slice() } else { b"ahau: unlocked by a kept tag\n" });
                self.unlocked_known(&mut seed)
            }
            ferros_sys::Unlock::Opened(_) => {
                console(self.grants, b"ahau: unlocked by a kept tag; this device is not bound to a fleet yet: looking the identity up\n");
                let mut proof = self.proof_for(&seed, true);
                self.send_roots(&seed, &proof);
                scrub(&mut seed);
                scrub(&mut proof);
                self.wipe();
                self.mode = Mode::Looking;
                self.status(self.prompt().as_str());
                self.entry();
                true
            }
            // One refusal for every way a tag does not open (AUTH.md): kept for nothing here, a record that does not open, another identity's.
            _ => {
                // With an approve waiting: nothing applied, the request still waits (the kernel kept it), and the screen stays the approve's; the next press puts its words back.
                console(self.grants, if approving.is_some() { b"ahau: a tag was refused; the approve still waits\n".as_slice() } else { b"ahau: a tag was refused\n" });
                self.status(tx(ferros_lang::Msg::TagDenied).as_str());
                self.denied.set(true);
                false
            }
        }
    }

    /// The removal approved (owner, 2026-11-22 and 2026-11-24; docs/AUTH.md "Remove this device"): the handle typed at the approve was compared with the person present's by the kernel (or unlocked a device locked meanwhile), so its seed is the person's.
    /// Its memory-hard proof (from the identity's space, or made now) and the seed go to the identity service as roots, as at any attest; once it holds the identity as a member again (it takes roots handed to it afresh, forgetting what it held), it is asked to remove this device with them (fgtw op 33, `remove_go`), which tells the fleet and has the kernel erase this identity's data, with this approve held for it, and power off.
    /// The screen stays up meanwhile; back gives the removal up while it waits (nothing removed).
    fn remove_approved(&mut self, seed: &mut [u8; 32]) {
        self.wipe();
        self.mode = Mode::Removing;
        let mut proof = self.proof_for(seed, true);
        self.send_roots(seed, &proof);
        self.remove_keys = Some((*seed, proof));
        scrub(seed);
        scrub(&mut proof);
        self.all();
        self.show();
    }

    /// While the approve's removal waits: once the roots are taken and the identity service holds the identity as a member (its state 3, `client_thread`'s copy), the removal is asked for. Whether the screen changed.
    fn follow_removal(&mut self) -> bool {
        if self.mode != Mode::Removing || self.remove_keys.is_none() {
            return false;
        }
        if self.roots_pending {
            if ROOTS_TAKEN.load(core::sync::atomic::Ordering::Acquire) != self.roots_gen {
                return false;
            }
            self.roots_pending = false;
            console(self.grants, b"ahau: roots handed to fgtw; the removal waits for it to hold the identity as a member\n");
        }
        let Some((seq, c)) = client_take(self.client_seen) else { return false };
        self.client_seen = seq;
        // A removal waits for the identity as a member (state 3); a shred only for the roots taken (any state but none: it tells nobody).
        if c.roots != self.roots_gen || if self.shredding { c.state == 0 } else { c.state != 3 } {
            return false;
        }
        self.remove_go();
        true
    }

    /// The identity service asked to remove this device (fgtw op 33 [0][seed][proof]), the seed and proof wiped once sent. Started: the screen says so and stays until the power goes. Refused: why, and Done closes the screen.
    fn remove_go(&mut self) {
        let Some((mut seed, mut proof)) = self.remove_keys.take() else { return };
        let mut m = [0u8; 66];
        m[0] = 33;
        // [33][2][seed]: a shred (fgtw security.rs), no proof needed (no departure goes out).
        m[1] = if self.shredding { 2 } else { 0 };
        m[2..34].copy_from_slice(&seed);
        if !self.shredding {
            m[34..].copy_from_slice(&proof);
        }
        scrub(&mut seed);
        scrub(&mut proof);
        let mut o = [0u8; 8];
        let n = ferros_sys::call_live(cap(self.grants, S_FGTW_EP), &m, &mut o);
        scrub(&mut m);
        let r = if n == ferros_sys::ERR || n == ferros_sys::NOTHING || n < 1 { 255 } else { o[0] };
        let (line, msg): (&[u8], ferros_lang::Msg) = match r {
            0 if self.shredding => (b"ahau: shred: this identity's data is erased here, then the device restarts at the attest screen\n", ferros_lang::Msg::ShreddingDevice),
            6 if self.shredding => (b"ahau: shred: the handle is not the identity's in hand; nothing changed\n", ferros_lang::Msg::TheyDontMatch),
            255 if self.shredding => (b"ahau: shred: the identity service did not answer; nothing changed\n", ferros_lang::Msg::IdentityServiceNotAnswering),
            _ if self.shredding => (b"ahau: shred: not started; nothing changed\n", ferros_lang::Msg::RemoveNotStarted),
            0 => (b"ahau: unbind: the fleet is asked; once a member consents this device's secret is renewed and it powers off\n", ferros_lang::Msg::RemovingDevice),
            6 => (b"ahau: remove: the handle is not the identity's in hand; nothing changed\n", ferros_lang::Msg::TheyDontMatch),
            4 => (b"ahau: remove: the identity's last device; nothing changed\n", ferros_lang::Msg::RemoveLastDevice),
            1 => (b"ahau: remove: this device is not a member of a fleet; nothing changed\n", ferros_lang::Msg::RemoveNotMember),
            255 => (b"ahau: remove: the identity service did not answer; nothing changed\n", ferros_lang::Msg::IdentityServiceNotAnswering),
            _ => (b"ahau: remove: not started; nothing changed\n", ferros_lang::Msg::RemoveNotStarted),
        };
        console(self.grants, line);
        // Refused, or an unbind now waiting on the fleet's consent (owner, 2026-11-24: nothing happens without it, however long it takes): why, or what follows, and Done closes the screen. A shred stays up until its restart.
        if r != 0 || !self.shredding {
            self.told = msg;
            self.mode = Mode::Told;
        }
        self.all();
        self.show();
    }

    /// Clear during the mint's second entry only clears it: the verdict stands.
    fn unconfirm(&mut self) {}

    /// The identity's fleet has this device: the kernel binds it to the unlocked identity, so from the next boot only that identity's handle opens it (until a departure releases it).
    fn mark_member(&self) {
        if !ferros_sys::bind_identity(cap(self.grants, S_UNLOCK)) {
            console(self.grants, b"ahau: could not bind this device to the identity\n");
        }
    }

    /// The handle proof for the unlocked identity: kept in its own sealed space after the first time (`ahau.proof`; the proof is public, it is what beacons and the registry carry), so a handle this device recognizes never computes it again. Otherwise computed on the X3 (about 5 s; 9.5 s on a worker core, 2026-10-31), the status saying so when `say`, and kept.
    fn proof_for(&mut self, seed: &[u8; 32], say: bool) -> [u8; 32] {
        if let Some(p) = read_secret(self.grants, ferros_kept::secret::Kind::HandleProof, b"proof") {
            console(self.grants, b"ahau: handle proof from this identity's space (recognized)\n");
            return p;
        }
        if say {
            self.status(tx(ferros_lang::Msg::ComputingKeys).as_str());
            self.entry();
            self.show();
            // Let the display put the status up before the proof holds the core.
            sleep_until(now() + freq() / 30);
        }
        ferros_sys::pin(ferros_sys::CORES_BIG);
        sleep_until(now() + freq() / 1000);
        let t0 = now();
        // The heap is the proof's while it runs: a GPU compile in progress (a keystroke's, half a millisecond) finishes first (HEAP_USE).
        while HEAP_USE.compare_exchange(0, 2, core::sync::atomic::Ordering::Acquire, core::sync::atomic::Ordering::Relaxed).is_err() {
            core::hint::spin_loop();
        }
        let proof = *ihi::handle_proof(&blake3::Hash::from(*seed)).as_bytes();
        HEAP_USE.store(0, core::sync::atomic::Ordering::Release);
        let ms = ferros_sys::us_since(t0) / 1000;
        let mut l = Line::new();
        let _ = core::fmt::Write::write_fmt(&mut l, format_args!("ahau: handle proof in {ms} ms on the X3\n"));
        console(self.grants, l.as_bytes());
        if !keep_secret(self.grants, ferros_kept::secret::Kind::HandleProof, b"proof", &proof) {
            console(self.grants, b"ahau: could not keep the handle proof in the identity's space\n");
        }
        proof
    }

    /// The person's wallpaper (owner, 2026-11-07: handle entry unlocks it): their wallpaper seed to the display (op 42), which makes their wallpaper from it unless they set their own. The seed is one-way from their identity seed (BLAKE3's key derivation under a context of its own), so it shows nothing of the handle, and it is the same on every device of theirs and theirs alone. It is kept in their space (`ahau.wallpaper`) for a boot that unlocks without the handle being typed (`send_wallpaper`).
    /// Takes the wallpaper seed itself (`ahau_core::wallpaper_seed`), made where the identity seed was in hand.
    fn wallpaper(&self, ws: &[u8; 32]) {
        let ws = *ws;
        // Kept only when it is not already (every attest of a device's person but the first): a write is a vault commit, and this is on the way to the deck (owner, 2026-11-08: "should be milliseconds").
        let same = read_secret(self.grants, ferros_kept::secret::Kind::WallpaperSeed, b"wallpaper") == Some(ws);
        if !same && !keep_secret(self.grants, ferros_kept::secret::Kind::WallpaperSeed, b"wallpaper", &ws) {
            console(self.grants, b"ahau: the wallpaper seed was not kept\n");
        }
        send_wallpaper(self.display, &ws);
    }

    /// Whether the approve's screen leaves the glass to what was under it once its request is settled or cancelled (ahau_core::approve `screen_goes`): `present`, a person was present before the try or the Back (so nothing was locked and nothing unlocked for it), and the identity service holds their roots (its state, asked now; it runs whenever a person is present).
    /// Otherwise the screen stays for an attest: a device locked meanwhile, or a service with no roots, which the handle typed hands over (AUTH.md "Never stuck").
    fn approve_goes(&self, present: bool) -> bool {
        present && ahau_core::approve::screen_goes(present, service_state(self.grants))
    }

    /// An update approved (`attest`, `tag_attest`): the write drawn (`update_screen`), then the screen goes as it would have at the approve.
    /// The person present all along (`approve_goes`): the seed is wiped now, the screen stays at the write's end until its button is pressed, and then leaves the glass to what was under it.
    /// A device locked meanwhile, which the approve's attest unlocked: the seed is owed to the identity service (`unlocked_known`), so it is held only for the write itself and the screen goes at the write's end with no press waited for, the hand-over following at once.
    fn update_approved(&mut self, present: bool, seed: &mut [u8; 32]) -> ! {
        let goes = self.approve_goes(present);
        if goes {
            scrub(seed);
        }
        self.update_screen(goes);
        if goes { self.host_words() } else { self.unlocked_known(seed) }
    }

    /// The update's bar (ahau_core::update `Bar`), from the screen's width and the scale: its middle on the row the status line stood on, a sixteenth of the width under the mark.
    fn update_bar(&self) -> ahau_core::update::Bar {
        let (_, cy, r) = self.mark_at();
        ahau_core::update::Bar::new(self.w as f32, (cy + r + self.w / 16) as f32, libm::exp2f(self.scale.get() * (1. / (1 << 6) as f32)))
    }

    /// The bar's rows drawn at fraction `f` and put on the shown surface: every pixel whole (the fill, the track under it, the background under both; `Bar::pixel`), so nothing of the last drawing is read.
    fn update_draw(&self, f: f32) -> (usize, usize) {
        let bar = self.update_bar();
        let (y0, y1) = bar.rows();
        let bg = self.bg() & 0xFFFF;
        let s = self.surf();
        for y in y0..y1 {
            for (x, p) in s[y * self.w..(y + 1) * self.w].iter_mut().enumerate() {
                *p = grey(bar.pixel(x, y, f, BAR_FILL, BAR_TRACK, bg));
            }
        }
        self.present(y0, y1);
        (y0, y1)
    }

    /// The line under the bar for what the write is at: the words the kernel's own line on the glass had (its system.rs `programs_note`, its update.rs), in the person's language, the programs' count in their base.
    fn update_words(p: &ahau_core::update::Progress) -> Line {
        use ahau_core::update as up;
        use ferros_lang::Msg;
        match p.step {
            up::PROGRAMS => sx(ferros_lang::Say::AttestUpdatePrograms { done: p.kept, all: p.programs }),
            up::WRITE => tx(Msg::AttestUpdateWriting),
            // The set, the record and the switch follow the read back in a few milliseconds and have no line of their own.
            up::READ | up::SWITCH => tx(Msg::AttestUpdateReading),
            up::WRITTEN => tx(Msg::AttestUpdateWritten),
            _ => tx(Msg::AttestUpdateNotWritten),
        }
    }

    /// The attest screen while an approved update is written (the owner, 2026-12-09: "can we keep the attest screen but nix the keyboard and the blinkie/words and put a progress bar and centered text below it showing what the old amber and black terminal text did?"): the mark and the background stay as they are; the status, the entry, the button and the keyboard go; the bar stands where the status was, its one line under it.
    /// Told by the kernel, never asked on a timer: the update's bell (`UPDATE_BELL`) is rung at each move of the write, and each ring's numbers are read (SYS_UNLOCK op 33) and drawn. Rings that come while a drawing is made are one drawing, the newest numbers.
    /// The write is the kernel's service loop's, off its lock; this process, the display and the GPU all run on beside it, so every step is drawn as it happens. The whole write is under a second on the Pro (2026-12-09: 495 to 674 ms), so what a person reads is its end: the bar whole and "written; restart to start it", or the bar where it stopped and "NOT written".
    /// `wait`: the end stays until the person presses a button; without it this returns as the write ends.
    /// A written update ends on two (owner, 2026-12-10: "restart and later"): the button restarts into it (SYS_UNLOCK op 28, which the kernel takes from this screen's right), and Later under it lets the screen go. A write that did not happen ends on Done alone.
    fn update_screen(&mut self, wait: bool) {
        use core::sync::atomic::Ordering::Acquire;
        let unlock = cap(self.grants, S_UNLOCK);
        // The handle typed is wiped as after any attest; its copy for the mark is left (`wipe` publishes an empty one), so the mark stays as it stood at the approve.
        for b in self.handle.iter_mut() {
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        (self.len, self.chars, self.caret) = (0, 0, 0);
        self.mode = Mode::Updating;
        self.pressed.set(None);
        self.denied.set(false);
        // Everything under the mark cleared: the status, the entry, the button, the keyboard.
        self.keys_gone();
        let (cx, cy, r) = self.mark_at();
        let top = cy + r + 2;
        self.surf()[top * self.w..].fill(self.bg());
        self.present(top, self.h);
        self.status_lines.set(0);
        let mut mark_shown = None;
        let mut said: Option<(u8, u64)> = None;
        let mut whole = true;
        let ended = loop {
            ferros_sys::pet();
            // The bell's word before the numbers: a move after this read finds the word changed and the wait below returns at once.
            let rung = UPDATE_BELL.load(Acquire);
            let Some(p) = ferros_sys::update::progress(unlock).map(|b| ahau_core::update::Progress::read(&b)) else {
                console(self.grants, b"ahau: the update's progress was not given (no right?): the screen goes
");
                return;
            };
            // The mark's last frame, if one was finished since it was last put on the glass.
            let done = FRESH_DONE.load(Acquire);
            if mark_shown != Some(done) {
                draw_mark(self.surf(), self.w, cx, cy, r);
                self.present(cy - r - 2, cy + r + 2);
                mark_shown = Some(done);
                whole = true;
            }
            let (y0, _) = self.update_draw(p.fraction());
            let mut y1 = self.update_bar().rows().1;
            if said != Some((p.step, p.kept)) {
                said = Some((p.step, p.kept));
                self.status(Self::update_words(&p).as_str());
                // The line's rows, and those a longer line before it took (`status` cleared them): everything under the bar is said changed.
                y1 = self.h;
            }
            if core::mem::take(&mut whole) {
                self.show();
            } else {
                window::show_full(self.display, self.base, 0, 0, self.w as u16, self.h as u16, window::SYSTEM, window::WORKING, (0, y0 as u16, self.w as u16, (y1 - y0) as u16), window::OPAQUE);
            }
            // No write waits (the approve named no image the kernel holds): said as a write that did not happen.
            if p.ended() || !p.any() {
                break p;
            }
            ferros_sys::wait_world(&UPDATE_BELL, rung, 0);
        };
        let mut l = Line::new();
        let _ = core::fmt::Write::write_fmt(&mut l, format_args!("ahau: the update's write ended: step A#{}, programs A#{} of A#{}, blocks written A#{} read back A#{} of A#{}\n", ended.step, ended.kept, ended.programs, ended.written, ended.read, ended.blocks));
        console(self.grants, l.as_bytes());
        if !wait {
            return;
        }
        // The end: the button that closes the screen, lit under a finger and acting at its lift while still on it, as every button here.
        // Written: restart into it, or later. Not written: the warning and the one button (OK) that closes the screen.
        let written = ended.step == ahau_core::update::WRITTEN;
        self.mode = if written { Mode::Written } else { Mode::Updated };
        // Not written: why, in the kernel's own words for its last step (SYS_UNLOCK op 24), under the heading, as a warning.
        if !written {
            let mut why = alloc::string::String::from(ferros_lang::t(ferros_lang::Msg::AttestUpdateNotWritten));
            if let Some(st) = ferros_sys::update::state(unlock) {
                why.push('\n');
                why.push_str(st.words());
            }
            self.status(&why);
        }
        self.button();
        self.show();
        let touch = cap(self.grants, S_TOUCH);
        let mut r = [0u8; ferros_sys::touch::REPLY];
        // Whether the touch server holds a call until a contact comes (its op 2, bit 0): one from before 2026-11-28 answers at once, and is asked at the main loop's pace.
        let waits = call(touch, &[2], &mut r) as usize >= 6 && r[5] & 1 != 0;
        // What was touched while the write ran is not a press of the button: read and dropped.
        while { let n = call(touch, &[0], &mut r); n != ferros_sys::ERR && n >= 1 && r[0] != 0 } {}
        let inside = |(x0, y0, x1, y1): (usize, usize, usize, usize), x: i64, y: i64| (x0 as i64..x1 as i64).contains(&x) && (y0 as i64..y1 as i64).contains(&y);
        // The contact that landed on a button, and which (0 the button, 1 Later).
        let mut on: Option<(u8, u8)> = None;
        loop {
            ferros_sys::pet();
            let n = call(touch, if waits { &[0, 1] } else { &[0] }, &mut r) as usize;
            // WHY the bounds: the count and the length are the touch server's answer, another process's; the records read are those the reply holds.
            let count = if n >= 1 && n != ferros_sys::ERR as usize { (r[0] as usize).min(16) } else { 0 };
            let mut k = 0;
            while k < count && 1 + (k + 1) * ferros_sys::touch::REC <= n {
                let rec = &r[1 + k * ferros_sys::touch::REC..1 + (k + 1) * ferros_sys::touch::REC];
                let (id, phase, x, y) = (rec[0], rec[1], u16::from_le_bytes([rec[4], rec[5]]) as i64, u16::from_le_bytes([rec[6], rec[7]]) as i64);
                k += 1;
                let at = if inside(self.button_at(), x, y) { Some(0u8) } else if written && inside(self.later_at(), x, y) { Some(1) } else { None };
                match (phase, on) {
                    // A landing on a button with no other finger on one: lit.
                    (0, None) if at.is_some() => {
                        on = at.map(|b| (id, b));
                        self.pressed.set(at);
                        self.button();
                        self.show();
                    }
                    // Slid off: at rest again, and its lift does nothing.
                    (1, Some((f, b))) if f == id && at != Some(b) => {
                        on = None;
                        self.pressed.set(None);
                        self.button();
                        self.show();
                    }
                    // Let go on Restart: the kernel restarts into the update (SYS_UNLOCK op 28), and nothing returns; refused, said in the log and the buttons stay.
                    (2, Some((f, 0))) if f == id && written => {
                        on = None;
                        self.pressed.set(None);
                        self.button();
                        self.show();
                        console(self.grants, b"ahau: restart into the update asked by its button\n");
                        if !ferros_sys::update::restart(unlock) {
                            console(self.grants, b"ahau: the restart into the update was refused\n");
                        }
                    }
                    // Let go on the other one (Later, or Done after a write that did not happen): the screen goes.
                    (2, Some((f, _))) if f == id => {
                        self.pressed.set(None);
                        console(self.grants, b"ahau: the update's screen closed by its button\n");
                        return;
                    }
                    _ => {}
                }
            }
            if !waits {
                sleep_until(now() + freq() / 240);
            }
        }
    }

    /// A person this device knows: the screen closes now, then the handle proof is made behind it and the roots go to the identity service (fgtw) (made again until it takes them: it starts once the space is open), then this process ends.
    /// The caller's seed is overwritten here once handed over: this never returns, so the caller's frame (and its copy) would otherwise stay on the stack for the rest of the run.
    fn unlocked_known(&mut self, seed: &mut [u8; 32]) -> ! {
        self.wipe();
        console(self.grants, b"ahau: unlocked (this device knows the identity); the screen goes, the proof follows\n");
        // The screen first, then the wallpaper's seed (the display loads it on a thread of its own and answers at once): the deck waits for neither (owner, 2026-11-08: "4 seconds from attest to showing homescreen ... should be milliseconds").
        window::done(self.display, self.base);
        self.wallpaper(&ahau_core::wallpaper_seed(seed));
        let mut proof = self.proof_for(seed, false);
        self.send_roots(seed, &proof);
        scrub(seed);
        scrub(&mut proof);
        // `roots_thread` hands them over; this waits on its word, no timer.
        loop {
            let t = ROOTS_TAKEN.load(core::sync::atomic::Ordering::Acquire);
            if t == self.roots_gen {
                break;
            }
            ferros_sys::wait_world(&ROOTS_TAKEN, t, 0);
        }
        self.roots_pending = false;
        console(self.grants, b"ahau: roots handed to fgtw\n");
        self.host_words()
    }

    fn attested(&mut self) -> ! {
        if let Some(ws) = self.wall {
            self.wallpaper(&ws);
        }
        console(self.grants, b"ahau: attested\n");
        self.host_words()
    }

    /// After attest this process stays, its window gone, as the keyboard for words the identity service wants typed (the Fleet page's add flow and departure approvals, fgtw ops 15 and 16, the sponsor's side of photon docs/pairing-v2.md): asked four times a second, and while words are wanted the screen shows its keyboard and an entry line, each stroke sent to the identity service and its answer on the status line, until they match, the person cancels, or the service no longer wants them. The handle was wiped at attest; nothing of it is here.
    fn host_words(&mut self) -> ! {
        self.wipe();
        self.mode = Mode::Hosting;
        window::done(self.display, self.base);
        // Attest is over: no tag is wanted here any more, and the NFC driver lets the held call go (the settings page's too, if one is held; it asks again).
        TAG_WANT.store(0, core::sync::atomic::Ordering::Release);
        ferros_sys::nfc::tag_let_go(cap(self.grants, S_NFC));
        console(self.grants, b"ahau: staying as the keyboard for words the identity service asks for (the Fleet page), and as the system keyboard for the app in front or the deck's field\n");
        // The system keyboard's doorbell (`keyboard_thread`): the display rings it as an app in front or the deck wants the keyboard or lets it go.
        ferros_sys::thread_spawn(keyboard_thread, unsafe { &mut *(&raw mut KEYS_STACK) }, self.grants);
        let touch = cap(self.grants, S_TOUCH);
        let mut touches = Touches::new(self.w);
        touches.trace_words = false;
        let mut held = [(0u8, 0i64, 0i64); 16];
        let mut r = [0u8; ferros_sys::touch::REPLY];
        let mut pressed: Option<Key> = None;
        loop {
            ferros_sys::pet();
            let keys = KEYS_WANT.load(core::sync::atomic::Ordering::Acquire);
            // The words wanted (none asked while the system keyboard is up).
            if keys & 1 == 1 {
                self.keys_up();
            } else {
                let kind = self.words_asked();
                if kind == 0 {
                    // Asleep until the keyboard is wanted (its doorbell) or the identity service is asked again (four times a second, as before the keyboard).
                    ferros_sys::wait_world(&KEYS_WANT, keys, now() + freq() / 4);
                    continue;
                }
                self.mode = Mode::Words(kind);
                self.wipe();
                self.retint();
                self.all();
                self.show();
                console(
                    self.grants,
                    match kind {
                        1 => b"ahau: words wanted: a new device's\n".as_slice(),
                        _ => b"ahau: words wanted: a person's handle (the People page)\n",
                    },
                );
            }
            let mut polls = 0u32;
            // Whether the lone finger down now has been offered to the Cancel button (`net_press`), as the attest screen's loop offers its buttons once a landing.
            let mut press_asked = false;
            // The helm's Back (owner, 2026-12-07, of the WiFi passphrase's screen this loop showed until 2026-12-11: "Back button is already on the device, just make sure it works"): what the display said is under a lone finger's landing (op 41, asked once a landing, only where the glass is not this screen's own), and whether the finger has moved since. Until then nothing read it here: the map sent Escape, which the display hands only to an app window, and this screen stayed up.
            let mut helm: Option<(u8, i64, i64, bool)> = None;
            let mut helm_asked = false;
            while matches!(self.mode, Mode::Words(_) | Mode::Keys) {
                ferros_sys::pet();
                // The app in front, or the deck, let the keyboard go (its field lost focus, it went behind, back's tap, the keyboard's own key): down.
                if self.mode == Mode::Keys && KEYS_WANT.load(core::sync::atomic::Ordering::Acquire) & 1 == 0 {
                    self.keys_down();
                    break;
                }
                // The blinkey is the words' entry line's: the system keyboard has none.
                if matches!(self.mode, Mode::Words(_)) && self.blink() {
                    self.show_entry();
                }
                let n = call(touch, &[1], &mut r) as usize;
                let count = if n >= 1 && n != ferros_sys::ERR as usize { (r[0] as usize).min(16) } else { 0 };
                let mut k = 0;
                while k < count && 1 + (k + 1) * ferros_sys::touch::REC <= n {
                    let rec = &r[1 + k * ferros_sys::touch::REC..1 + (k + 1) * ferros_sys::touch::REC];
                    held[k] = (rec[0], u16::from_le_bytes([rec[4], rec[5]]) as i64, u16::from_le_bytes([rec[6], rec[7]]) as i64);
                    k += 1;
                }
                // The helm's Back on a screen of words: a still tap on its circle lets the words go (`end_words`: the text wiped, nothing joined or sent), as the screen's own Cancel does. The map sees the same tap and leaves its page as it is (ahau_core `back::goes`).
                if matches!(self.mode, Mode::Words(_)) {
                    if k == 1 {
                        let (x, y) = (held[0].1, held[0].2);
                        match helm {
                            None if !helm_asked => {
                                helm_asked = true;
                                if !window::mine(self.display, self.base, x as u16, y as u16) {
                                    let mut m = [41u8, 0, 0, 0, 0];
                                    m[1..3].copy_from_slice(&(x as u16).to_le_bytes());
                                    m[3..5].copy_from_slice(&(y as u16).to_le_bytes());
                                    let mut q = [0xFFu8; 1];
                                    if call(self.display, &m, &mut q) == 1 {
                                        helm = Some((q[0], x, y, false));
                                    }
                                }
                            }
                            // Moved past the tap's slop (a sixty-fourth of the width, the attest screen's own): the helm's swipe, not a tap.
                            Some((hit, x0, y0, false)) if (x - x0).abs() + (y - y0).abs() > (self.w / 64) as i64 => helm = Some((hit, x0, y0, true)),
                            _ => {}
                        }
                    } else if k >= 2 {
                        // A second finger: no tap.
                        helm = helm.map(|(hit, x0, y0, _)| (hit, x0, y0, true));
                    } else {
                        helm_asked = false;
                        if let Some((hit, _, _, moved)) = helm.take() {
                            if ahau_core::back::screen_takes(hit, moved) {
                                console(self.grants, b"ahau: the words' screen left (the helm's Back); the text wiped\n");
                                self.end_words(true);
                                break;
                            }
                        }
                    }
                }
                // The words' Cancel button (`button_label`), taken as the attest screen's loop takes its buttons: lit at a lone finger's landing above the keys, back at rest if the finger leaves it, a second finger lets it go, and at the lift while still on it the words are let go (fgtw op 15 [0], `end_words`). Until 2026-11-18 this loop never asked, so the button drawn here did nothing (the 8a, the WiFi page's passphrase: Cancel tapped, the keyboard stayed).
                if matches!(self.mode, Mode::Words(_)) {
                    if k == 1 {
                        let (x, y) = (held[0].1, held[0].2);
                        if !press_asked {
                            press_asked = true;
                            if y < self.kb.top as i64 && self.net_press(x, y) {
                                self.show();
                            }
                        } else if self.pressed.get().is_some() {
                            self.net_follow(x, y);
                            if self.pressed.get().is_none() {
                                self.show();
                            }
                        }
                    } else if k >= 2 {
                        if let Some(e) = self.pressed.take() {
                            self.net_redraw(e);
                            self.show();
                        }
                    } else {
                        press_asked = false;
                        if let Some(e) = self.pressed.take() {
                            match (self.mode, e) {
                                (_, 0) => {
                                    console(self.grants, b"ahau: the words cancelled (the Cancel button)\n");
                                    self.end_words(true);
                                }
                                _ => {}
                            }
                            if !matches!(self.mode, Mode::Words(_)) {
                                break;
                            }
                            self.net_redraw(e);
                            self.show();
                        }
                    }
                }
                let mut outs = [Touch::Traced; 48];
                let mut no = 0;
                let (display, base) = (self.display, self.base);
                touches.poll(&mut self.kb, &held[..k], &mut |x, y| window::mine(display, base, x as u16, y as u16), &mut |t| {
                    outs[no] = t;
                    no += 1;
                });
                // A key let go without its tap (the finger slid off), decided after the whole poll as the attest screen's loop does: a lift reports the key's Unlight just before its Tap, and taken at once the Unlight forgot the press, so the Tap typed the key a second time (every stroke twice on the system keyboard, 2026-11-12, "hhii" for "hi" in Photon's handle field; the words had the same).
                let mut slid = None;
                for &t in &outs[..no] {
                    if !matches!(self.mode, Mode::Words(_) | Mode::Keys) {
                        break;
                    }
                    match t {
                        // Typed at the press, as the handle is (COMMIT_AT_PRESS): the lift only lets the key go. The system keyboard types the same way, its keys the attest screen's.
                        Touch::Light(key) => {
                            self.light(key, true);
                            self.prepare(key);
                            self.tap(key);
                            if matches!(self.mode, Mode::Words(_) | Mode::Keys) {
                                self.light(key, true);
                            }
                            pressed = Some(key);
                        }
                        Touch::Unlight(key) => slid = Some(key),
                        Touch::Tap(key) => {
                            slid = None;
                            if pressed == Some(key) {
                                pressed = None;
                                self.light(key, false);
                            } else {
                                self.tap(key);
                            }
                        }
                        // The entry line's (the words'): the system keyboard has no line of its own, the app's field is the app's.
                        Touch::TapAt(x, y) if self.mode != Mode::Keys => self.tap_at(x, y),
                        Touch::Drag(x0, y0, x, _) if self.mode != Mode::Keys => {
                            self.drag_text(x0, y0, x);
                        }
                        Touch::TapAt(..) | Touch::Drag(..) | Touch::Trail(..) | Touch::Traced => {}
                    }
                }
                if let Some(key) = slid {
                    if pressed == Some(key) {
                        pressed = None;
                    }
                    if matches!(self.mode, Mode::Words(_) | Mode::Keys) {
                        self.light(key, false);
                    }
                }
                // The identity service no longer wants them (matched on its side, the Fleet page closed the flow, the departure gone): the screen goes.
                polls += 1;
                if polls % 64 == 0 && matches!(self.mode, Mode::Words(k) if self.words_asked() != k) {
                    self.end_words(false);
                }
                if matches!(self.mode, Mode::Words(_) | Mode::Keys) && (no > 0 || self.follow_layout()) {
                    self.show();
                }
                sleep_until(now() + freq() / 240);
            }
        }
    }

    /// The words the identity service wants typed now (fgtw op 16): 0 none, 1 a newcomer's, 2 a person's handle, 3 the name the person gives them.
    /// A departure asked of another device takes no words since 2026-11-10 (owner: Approve or Deny), the person's own handle is never asked here since 2026-11-24 (what needs it is approved on the attest screen itself, `approve`), and a WiFi passphrase is typed into the WiFi page's own field since 2026-12-11 (payloads/map wifi.rs).
    fn words_asked(&self) -> u8 {
        let mut o = [0u8; 2];
        let t0 = now();
        let n = ferros_sys::call_live(cap(self.grants, S_FGTW_EP), &[16], &mut o);
        let ticks = now() - t0;
        // A call that waited 2^-3 s or more (the identity service takes its calls between its pass's steps, and a step that waits on fgtw.org holds them all): said with its time, so a healthy device stays quiet.
        // A measurement (2026-12-10, a tap on a WiFi network's Connect and no passphrase screen).
        if ticks >= freq() >> 3 {
            let mut l = Line::new();
            let _ = core::fmt::Write::write_fmt(&mut l, format_args!("ahau: the words wanted (op A#16) waited A#{} ms for the identity service\n", ticks * 1000 / freq()));
            console(self.grants, l.as_bytes());
        }
        // WHY the range: another process's reply; a kind this screen has no words for is none wanted.
        if n == ferros_sys::ERR || n == ferros_sys::NOTHING || n < 1 || o[0] > 3 {
            return 0;
        }
        o[0]
    }

    /// The words as typed to the identity service: a newcomer's, matched at every stroke (fgtw op 11, the live matcher). The answer on the status line; a match ends the words.
    fn send_words(&mut self) {
        let Mode::Words(_) = self.mode else { return };
        let mut m = [0u8; 1 + TEXT_BYTES];
        m[0] = 11;
        m[1..1 + self.len].copy_from_slice(&self.handle[..self.len]);
        let mut o = [0u8; 128];
        let n = ferros_sys::call_live(cap(self.grants, S_FGTW_EP), &m[..1 + self.len], &mut o);
        if n == ferros_sys::ERR || n == ferros_sys::NOTHING || n < 1 {
            self.status(tx(ferros_lang::Msg::IdentityServiceNotAnswering).as_str());
            return;
        }
        // WHY the min: the reply's length is the service's word; what follows the kind is read only as far as this buffer took it.
        let n = (n as usize).min(o.len());
        let text = |from: usize| core::str::from_utf8(o.get(from..n).unwrap_or(&[])).unwrap_or("");
        // The service's verdict in the person's words (fgtw's, the same Photon shows); the word typed and the device's name as they are.
        let l = match o[0] {
            // Matched: the identity service adds it now; the Fleet page shows how it goes.
            2 => {
                self.end_words(false);
                return;
            }
            0 if n > 2 => fl(ferros_lang::Fleet::InvalidWord(text(2))),
            0 => fl(ferros_lang::Fleet::WaitingForDevice),
            1 => self.prompt(),
            3 => fl(ferros_lang::Fleet::NoMatchingDevice(text(2))),
            4 => fl(ferros_lang::Fleet::MatchingDevice(text(2))),
            5 => {
                // The count in the person's base, and as a value for the languages whose words agree with it.
                let count = o.get(1).copied().unwrap_or(0) as u64;
                fl(ferros_lang::Fleet::MatchingMultiple { count, shown: signed(count as i64).as_str() })
            }
            _ => {
                self.end_words(false);
                return;
            }
        };
        self.status(l.as_str());
    }

    /// Enter on the People page's add (docs/FACETS.md "People"; photon identity-profile.md "type it once, derive, pin, drop"). Their handle (kind 2): its identity seed and the memory-hard proof computed here, where the proof's scratch is (the identity service's heap is far smaller), both handed to the identity service (fgtw op 30), which pins the identity key the seed gives and looks them up; the text, the seed and the proof wiped at once, never kept or written anywhere. Then the name the person gives them (kind 3, fgtw op 31), and the keyboard goes. The outcome is the People page's.
    fn person_enter(&mut self) {
        let Mode::Words(kind) = self.mode else { return };
        if kind == 3 {
            let mut m = [0u8; 1 + TEXT_BYTES];
            m[0] = 31;
            m[1..1 + self.len].copy_from_slice(&self.handle[..self.len]);
            let mut o = [0u8; 4];
            let _ = ferros_sys::call_live(cap(self.grants, S_FGTW_EP), &m[..1 + self.len], &mut o);
            self.end_words(false);
            return;
        }
        if self.len == 0 {
            return;
        }
        let Ok(mut seed) = core::str::from_utf8(&self.handle[..self.len]).map_err(|_| ()).and_then(|h| ahau_core::identity_seed(h).map_err(|_| ())) else {
            self.status(tx(ferros_lang::Msg::NobodyHasHandle).as_str());
            return;
        };
        self.wipe();
        self.status(tx(ferros_lang::Msg::ComputingKeys).as_str());
        self.entry();
        self.show();
        // Let the display put the status up before the proof holds the core.
        sleep_until(now() + freq() / 30);
        ferros_sys::pin(ferros_sys::CORES_BIG);
        sleep_until(now() + freq() / 1000);
        // The heap is the proof's while it runs, as at attest (HEAP_USE).
        while HEAP_USE.compare_exchange(0, 2, core::sync::atomic::Ordering::Acquire, core::sync::atomic::Ordering::Relaxed).is_err() {
            core::hint::spin_loop();
        }
        let proof = *ihi::handle_proof(&blake3::Hash::from(seed)).as_bytes();
        HEAP_USE.store(0, core::sync::atomic::Ordering::Release);
        ferros_sys::pin(0);
        let mut m = [0u8; 65];
        m[0] = 30;
        m[1..33].copy_from_slice(&seed);
        m[33..65].copy_from_slice(&proof);
        for b in seed.iter_mut() {
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        let mut o = [0u8; 4];
        let n = ferros_sys::call_live(cap(self.grants, S_FGTW_EP), &m, &mut o);
        for b in m.iter_mut() {
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        console(self.grants, b"ahau: a person's handle handed to the identity service as its seed and proof; the text wiped\n");
        // Taken: the name next, on the same keyboard. Refused, or the identity service gone: the keyboard goes, and the People page says why.
        if n == ferros_sys::ERR || n == ferros_sys::NOTHING || n < 1 || o[0] != 0 || self.words_asked() != 3 {
            self.end_words(false);
            return;
        }
        self.mode = Mode::Words(3);
        self.wipe();
        self.status(self.prompt().as_str());
        self.entry();
        self.show();
    }

    /// The words done: the screen goes, the text wiped; `cancel` tells the identity service they are no longer wanted (op 15 [0]).
    fn end_words(&mut self, cancel: bool) {
        if cancel {
            let mut o = [0u8; 4];
            let _ = ferros_sys::call_live(cap(self.grants, S_FGTW_EP), &[15, 0], &mut o);
        }
        self.wipe();
        self.mode = Mode::Hosting;
        window::done(self.display, self.base);
    }

    /// The system keyboard up for the app in front or the deck's field (WINDOWS.md "The keyboard"): the attest screen's own keys and their drawing (the boards, the back buffer, a key lit at its press), docked at the screen's bottom at the input level. The bar's left key puts it away; the keys untinted, the rainbow staying the attest screen's own; opaque (`present`).
    fn keys_up(&mut self) {
        use ferros_lang::{t, Msg};
        self.mode = Mode::Keys;
        self.kb.left = t(Msg::KeyHide);
        self.kb.bar[0] = t(Msg::KeyHide);
        self.kb.shift = honeycomb::Shift::Off;
        // It comes up on the letters, whatever page of symbols it went down on.
        self.kb.alt = false;
        self.kb.tint = None;
        // Below the bar's foot, if the circle's bottom is above the screen's: nothing of the keyboard's, black.
        let (bottom, w) = (self.kb.bottom, self.w);
        self.surf()[bottom * w..self.h * w].fill(0);
        self.present(bottom, self.h);
        self.show_board();
        self.show();
        console(self.grants, b"ahau: the keyboard up for the app in front or the deck's field\n");
    }

    /// The system keyboard down: its window gone, the bar's left key the attest screen's clear again for the words.
    fn keys_down(&mut self) {
        use ferros_lang::{t, Msg};
        self.mode = Mode::Hosting;
        window::done(self.display, self.base);
        self.kb.left = t(Msg::KeyClear);
        self.kb.bar[0] = t(Msg::KeyClear);
        console(self.grants, b"ahau: the keyboard down\n");
    }

    /// A stroke on the system keyboard: a character typed to the one that asked for the keyboard (display op 70, which takes it to the window that asked while it is in front, or to the deck while its field has it and no window is in front, and nowhere else), enter and delete as their keys, the left key puts the keyboard away (op 71). A shift, alt or a page of its symbols, or a letter that ended a one-letter shift, brings its board, drawn at the press (`prepare`). Nothing typed is kept here.
    fn keys_tap(&mut self, key: Key) {
        let was = board_key(&self.kb);
        match self.kb.tap(key) {
            Some(Event::Char(c)) => {
                let mut b = [0u8; 4];
                window::type_text(self.display, c.encode_utf8(&mut b).as_bytes());
            }
            Some(Event::Back) => {
                window::type_key(self.display, window::KEY_BACKSPACE);
            }
            Some(Event::Enter) => {
                window::type_key(self.display, window::KEY_ENTER);
            }
            Some(Event::Leave) => {
                window::keyboard_away(self.display);
                return;
            }
            Some(Event::Redraw) => {
                self.show_board();
                return;
            }
            None => return,
        }
        if board_key(&self.kb) != was {
            self.show_board();
        }
    }

    /// A finger is down on `key`: the handle as that key would make it goes to the mark's thread now, so its frame is ready by the lift; the text itself changes only at the lift (`tap`). The key's effect is found on a copy of the keyboard (its shift and page are the real one's), so nothing here changes until the tap.
    fn preview(&self, key: Key) {
        if !self.typing() || matches!(self.mode, Mode::Words(_) | Mode::Networks | Mode::Pass) {
            return;
        }
        let mut kb = self.kb.clone();
        // The handle as the key will leave it, at the blinkey, as `tap` will make it.
        let (mut t, mut n, mut ch) = (self.handle, self.len, self.chars);
        match kb.tap(key) {
            Some(Event::Char(c)) => {
                insert_at(&mut t, &mut n, &mut ch, self.caret, c, MAX_CHARS);
            }
            Some(Event::Enter) => {
                insert_at(&mut t, &mut n, &mut ch, self.caret, '\n', MAX_CHARS);
            }
            Some(Event::Back) => {
                delete_before(&mut t, &mut n, &mut ch, self.caret);
            }
            Some(Event::Leave) => n = 0,
            _ => return,
        }
        publish_fresh_text(&t[..n], false);
        for b in t.iter_mut() {
            unsafe { core::ptr::write_volatile(b, 0) };
        }
    }

    fn type_char(&mut self, c: char) {
        let limit = match self.mode {
            // A person's handle as a handle is typed; the name the person gives them, a line.
            Mode::Words(2) => MAX_CHARS,
            Mode::Words(3) => 63,
            Mode::Words(_) => WORD_CHARS,
            // WPA2's longest passphrase.
            Mode::Pass => 63,
            // A filter on names, which are 32 bytes at most.
            Mode::Networks => 32,
            _ => MAX_CHARS,
        };
        self.caret = insert_at(&mut self.handle, &mut self.len, &mut self.chars, self.caret, c, limit);
        self.entry();
    }

    fn tap(&mut self, key: Key) {
        if self.mode == Mode::Keys {
            self.keys_tap(key);
            return;
        }
        let typing = self.typing();
        let pass_was = self.pass_ok();
        match self.kb.tap(key) {
            Some(Event::Char(_) | Event::Back | Event::Enter | Event::Leave) if !typing => return,
            Some(Event::Char(c)) => self.type_char(c),
            Some(Event::Back) => {
                self.caret = delete_before(&mut self.handle, &mut self.len, &mut self.chars, self.caret);
                self.entry();
            }
            // The passphrase: enter joins, clear empties it (the mark is not the passphrase's, so nothing is published).
            Some(Event::Enter) if self.mode == Mode::Pass => {
                self.net_join();
                return;
            }
            Some(Event::Leave) if self.mode == Mode::Pass => {
                self.zero_text();
                self.entry();
            }
            // The filter: enter picks the one network it leaves, clear empties it.
            Some(Event::Enter) if self.mode == Mode::Networks => {
                if self.net_visible(0).is_some() && self.net_visible(1).is_none() {
                    self.net_pick(0);
                }
                return;
            }
            Some(Event::Leave) if self.mode == Mode::Networks => {
                self.zero_text();
                self.entry();
            }
            // A person's handle or their name: enter hands it on (a handle with a newline in it cannot be added here; attest takes one).
            Some(Event::Enter) if matches!(self.mode, Mode::Words(2 | 3)) => {
                self.person_enter();
                return;
            }
            // Words: enter sends them as typed (they hold no newline).
            Some(Event::Enter) if matches!(self.mode, Mode::Words(_)) => {
                self.send_words();
                return;
            }
            // Enter is a character of the handle (owner, 2026-10-28: "enter is a valid char"); the button under the entry line attests.
            Some(Event::Enter) => self.type_char('\n'),
            Some(Event::Leave) => {
                self.wipe();
                self.unconfirm();
                self.entry();
            }
            // A shift, alt, a page of its symbols or a layout: the board, drawn at the press (`prepare`), tinted and copied in.
            Some(Event::Redraw) => {
                self.show_board();
                return;
            }
            None => return,
        }
        // Words: matched as they are typed (the newcomer's), the result on the status line. A person's handle and name go only at enter.
        if matches!(self.mode, Mode::Words(1)) {
            self.send_words();
            if !matches!(self.mode, Mode::Words(_)) {
                return;
            }
        }
        // Every stroke: the keys take the new handle's rainbow, laid on from the board in one pass; a letter that ended a one-letter shift brings the lower-case board, drawn at its press. A passphrase leaves the handle's rainbow as it was: the keys would otherwise show a hash of it.
        let t = now();
        if !self.net_open() {
            self.retint();
        } else if self.mode == Mode::Networks {
            // The filter changed: the list follows.
            self.net_draw();
            self.net_status();
        } else if self.mode == Mode::Pass && self.pass_ok() != pass_was {
            // The passphrase became one a join can take, or stopped being one: the join button comes or goes.
            self.button();
        }
        unsafe { LIFT_US[0] = now().wrapping_sub(t) * 1_000_000 / freq() };
        self.show_board();
    }


    /// The keys' rainbow for the handle as typed (owner, 2026-10-29): every key its own hue, the hues spread evenly round the wheel and dealt to the keys by a hash of the handle keyed by the mark's salt (the device's), so the board is always a whole rainbow and every stroke deals it afresh. Each tint is a quarter saturation at the key's own brightness: in linear VSF RGB the grey mixed a quarter of the way to a hue of the same photopic luminance (through LMS, vsf::colour::convert::vsf_rgb_to_photopic_f32; Rec. 709 weights until 2026-11-01, an sRGB assumption the display never shared), back to gamma 2 as a multiplier per channel.
    fn retint(&mut self) {
        self.kb.tint = Some(self.tint_for(&self.handle[..self.len]));
    }

    /// The rainbow for `handle` (`retint`'s).
    fn tint_for(&self, handle: &[u8]) -> [[u16; 3]; 64] {
        let salt = unsafe { FRESH_JOB.2 };
        let mut deal = [0u8; 64];
        blake3::Hasher::new_keyed(&salt).update(b"attest keys").update(handle).finalize_xof().fill(&mut deal);
        let hexes = self.kb.hexes();
        let n = hexes + honeycomb::BAR_KEYS.len();
        // A shuffle of the slots 0..n (Fisher-Yates on the hash's bytes; the small modulo bias does not show in a hue).
        let mut order = [0u8; 64];
        for (i, o) in order[..n].iter_mut().enumerate() {
            *o = i as u8;
        }
        for i in (1..n).rev() {
            order.swap(i, deal[i] as usize % (i + 1));
        }
        let turn = deal[0] as f32 * (1. / (1 << 8) as f32);
        let quarter = 1. / (1 << 2) as f32;
        let mut tint = [[1u16 << 14; 3]; 64];
        for k in 0..n {
            let hue = (order[k] as f32 + turn) / n as f32;
            // A smooth rainbow in linear VSF RGB: each primary a raised cosine a third of a turn from the next, a point in its triangle.
            let lin = [0, 1, 2].map(|c| {
                let v = 0.5 + 0.5 * libm::cosf(core::f32::consts::TAU * (hue - c as f32 / 3.));
                v * v
            });
            let luma = vsf::colour::convert::vsf_rgb_to_photopic_f32(lin[0], lin[1], lin[2]);
            let slot = if k < hexes { k } else { 48 + k - hexes };
            tint[slot] = lin.map(|l| (libm::sqrtf(1. - quarter + quarter * l / luma) * (1u32 << 14) as f32) as u16);
        }
        tint
    }
}

/// Photon's attest button in grey (`PILL_*`), filling (x0, y0)–(x1, y1) on the surface: the outer squircle rounded rectangle in the two edge greys, the inner one (inset by the hairline) in `fill`, each corner a superellipse of power 3 with fluor's asymmetric radii (h/2 at the top left and bottom right, h/4 at the others), every edge anti-aliased by its distance across the curve. `label_px` sizes the hairline as fluor's Button does: a 32nd of the label's size, plus a pixel.
fn pill(s: &mut [u64], w: usize, x0: usize, y0: usize, x1: usize, y1: usize, fill: u64, label_px: usize) {
    let (bw, bh) = ((x1 - x0) as f32, (y1 - y0) as f32);
    let stroke = (label_px / (1 << 5) + 1) as f32;
    let big = bh * 0.5;
    // The edge greys from the fill as the honeycomb's keys have theirs: light √(fill² + BEVEL²) on the top left, shadow fill² / light on the bottom right.
    let light = (fill * fill + honeycomb::BEVEL * honeycomb::BEVEL).isqrt();
    let shadow = fill * fill / light;
    // Coverage of the rounded rectangle inset by `inset` at (fx, fy) from the box's corner: inside its straight edges whole; in a corner square, the superellipse |u/r|³ + |v/r|³ = 1, by the distance across it along the ray from the corner's centre (its own length scaled by f^(−1/3), f the superellipse's value there), half a pixel either side.
    let cover = |fx: f32, fy: f32, inset: f32| -> f32 {
        let (x, y, w, h) = (fx - inset, fy - inset, bw - 2. * inset, bh - 2. * inset);
        if x <= 0. || y <= 0. || x >= w || y >= h {
            return 0.;
        }
        let r_big = big - inset;
        let radii = [r_big, r_big * 0.5, r_big, r_big * 0.5];
        // The corner this point is in, if any: its radius and the point's distances in from the corner square's inner edges.
        let corner = [(x, y, radii[0]), (w - x, y, radii[1]), (w - x, h - y, radii[2]), (x, h - y, radii[3])];
        for (dx, dy, r) in corner {
            if dx < r && dy < r {
                let (u, v) = (r - dx, r - dy);
                let rho = libm::sqrtf(u * u + v * v);
                let f = (u * u * u + v * v * v) / (r * r * r);
                let to_edge = rho / libm::cbrtf(f) - rho;
                // WHY: a coverage is a fraction of the pixel, 0 to 1 by what it means; the edge's one-pixel ramp is held to that.
                return (to_edge + 0.5).max(0.).min(1.);
            }
        }
        1.
    };
    for y in y0..y1 {
        for x in x0..x1 {
            let (fx, fy) = ((x - x0) as f32 + 0.5, (y - y0) as f32 + 0.5);
            let outer = cover(fx, fy, 0.);
            if outer <= 0. {
                continue;
            }
            let inner = cover(fx, fy, stroke);
            // The hairline's tone by the box's anti-diagonal: light above it, shadow below, lit from the top left as the keys are (owner, 2026-11-09: "TL should be brightish like the keymap and the bottom right should be darker"): the honeycomb's rule on this fill.
            let edge = if fx / bw + fy / bh <= 1. { light } else { shadow };
            let v = fill as f32 * inner + edge as f32 * outer * (1. - inner);
            s[y * w + x] = grey(v as u64);
        }
    }
}

fn grey(v: u64) -> u64 {
    v | v << 16 | v << 32
}

/// The ferros mark (the owner's icon idea for ahau): the iron ring, broken at the top, closed around a single centre point. Coverage from the squared distance, so only the one-pixel band at each edge takes a root (integer, Q8); the break is a vertical slot whose sides cover by fraction.
fn mark(s: &mut [u64], w: usize, cx: usize, cy: usize, r: usize) {
    let (ro, ri, rd) = ((r as i64) << 8, (r as i64 * 3 / 4) << 8, (r as i64 / 5) << 8);
    let half_gap = (r as i64 / 6) << 8;
    // Coverage of a disc of radius `rad` (Q8) at squared distance `d2` (Q16), 0 to 256.
    let disc = |rad: i64, d2: i64| -> i64 {
        let (lo, hi) = (rad - 128, rad + 128);
        if d2 <= lo * lo {
            256
        } else if d2 >= hi * hi {
            0
        } else {
            hi - (d2 as u64).isqrt() as i64
        }
    };
    let (ccx, ccy) = ((cx as i64) << 8, (cy as i64) << 8);
    for y in cy - r - 1..cy + r + 2 {
        for x in cx - r - 1..cx + r + 2 {
            let (dx, dy) = (((x as i64) << 8) + 128 - ccx, ((y as i64) << 8) + 128 - ccy);
            let d2 = dx * dx + dy * dy;
            let mut ring = disc(ro, d2) - disc(ri, d2);
            if dy < 0 && ring > 0 {
                // The break: how much of this pixel's width lies outside the slot.
                let (px0, px1) = (((x as i64) << 8) - ccx, ((x as i64 + 1) << 8) - ccx);
                let inside = (px1.min(half_gap) - px0.max(-half_gap)).max(0);
                ring = ring * (256 - inside) >> 8;
            }
            let cov = ring + disc(rd, d2);
            if cov > 0 {
                s[y * w + x] = grey(MARK * ((cov as u64) << 8).isqrt() >> 8);
            }
        }
    }
}

/// The attest mark for a device no identity has attested on yet (tapuwae::render_fresh): the Mandelbrot set in the device's own colour, from a key the ira derives for this purpose alone ("attest mark"), so it is this device's and no other's, with the device's attest ball inside every component, following the handle as it is typed.
/// Rendered on a thread of its own pinned to the X3 (the one big core), so the screen and the keyboard are never held: the whole mark once, then on every change to the handle only the components again (the outline never changes); the main loop blits each finished frame (FRESH_DONE).
/// Without the ira grant, or on a panel too wide for the buffer, the state is RING and the drawn ring stands in.
fn start_fresh_mark(grants: u64, r: usize) {
    let side = 2 * r + 4;
    // WHY: r comes from the display server's panel width; a wider panel than this buffer was sized for falls back to the drawn ring instead of rendering past FRESH's end.
    if side * side > unsafe { (&*(&raw const FRESH)).len() } {
        console(grants, b"ahau: the panel is too wide for the mark's buffer; the ring stands in\n");
        FRESH_STATE.store(RING, core::sync::atomic::Ordering::Release);
        return;
    }
    let Some(salt) = ferros_sys::ira_key(cap(grants, S_IRA), "attest mark") else {
        console(grants, b"ahau: no ira key; the ring stands in\n");
        FRESH_STATE.store(RING, core::sync::atomic::Ordering::Release);
        return;
    };
    unsafe { FRESH_JOB = (grants, r, salt) };
    // The bonded button's helpers, before the mark's thread starts its first pass.
    if unsafe { BONDED } {
        for t in 0..HELPERS {
            let stack = unsafe { &mut (*(&raw mut HELP_STACKS))[t] };
            if ferros_sys::thread_spawn(help_thread, stack, t as u64 + 1) == ferros_sys::ERR {
                break;
            }
            HELPERS_UP.store(t as u64 + 1, core::sync::atomic::Ordering::Release);
        }
    }
    let stack = unsafe { &mut *(&raw mut FRESH_STACK) };
    if ferros_sys::thread_spawn(fresh_thread, stack, 0) == ferros_sys::ERR {
        // No thread: the whole mark here, once, before the screen comes up; it then does not follow the handle.
        console(grants, b"ahau: no thread for the mark; rendering it once, first\n");
        render_fresh_mark(true, false, 0);
        FRESH_DONE.store(1, core::sync::atomic::Ordering::Release);
    }
}

/// The mark's thread: the whole mark, then each new handle's components, waiting on FRESH_GEN between. Each time two passes (owner, 2026-10-29): a coarse one, a sample a pixel, on the glass at once; then a fine one, 4 × 4 a pixel, a moment later, which a newer handle stops at the next row. FRESH_DONE counts the frames finished, for the main loop to put up.
extern "C" fn fresh_thread(_: u64) -> ! {
    // On the worker cores, not the X3: the display server lives on the X3, and the mark's renders (200 ms a keystroke, seconds of refining) shared it in 10 ms slices with every label, measure and frame the display drew — a board drawn at a shift's press took 300 ms, not 59, and everything on the glass lagged (measured 2026-11-01). Typing holds the workers at their active clocks.
    ferros_sys::pin(ferros_sys::CORES_WORKERS);
    sleep_until(now() + freq() / 1000);
    let mut full = true;
    let mut frames = 0u64;
    loop {
        let g = FRESH_GEN.load(core::sync::atomic::Ordering::Acquire);
        for fine in [false, true] {
            // After a quick pass the GPU drew, the 4 x 4 as 16 GPU passes, each published as it lands; the CPU's pass only when the GPU could not finish them for this handle.
            if fine && GPU_DREW.load(core::sync::atomic::Ordering::Relaxed) && (gpu_fine_passes(g, &mut frames) || FRESH_GEN.load(core::sync::atomic::Ordering::Acquire) != g) {
                full = false;
                continue;
            }
            if render_fresh_mark(full, fine, g) {
                frames += 1;
                FRESH_DONE_GEN.store(g, core::sync::atomic::Ordering::Release);
                FRESH_DONE.store(frames, core::sync::atomic::Ordering::Release);
            }
            full = false;
        }
        while FRESH_GEN.load(core::sync::atomic::Ordering::Acquire) == g {
            ferros_sys::wait(&FRESH_GEN, g, 0);
        }
    }
}

/// A helper of the bonded button's passes (HELPERS): share `t` of every pass's rows, `t` from 1 (the mark's thread draws share 0). Each draws only its own rows of FRESH, so the threads never write the same pixel.
extern "C" fn help_thread(t: u64) -> ! {
    ferros_sys::pin(ferros_sys::CORES_WORKERS);
    let mut seen = 0u64;
    loop {
        let j = HELP_JOB.load(core::sync::atomic::Ordering::Acquire);
        if j == seen {
            ferros_sys::wait(&HELP_JOB, j, 0);
            continue;
        }
        seen = j;
        if HELP_KIND.load(core::sync::atomic::Ordering::Acquire) == 1 {
            let (c, pts) = unsafe { HELP_EXTENT };
            let step = 1 + HELPERS_UP.load(core::sync::atomic::Ordering::Acquire) as usize;
            for i in (t as usize..tapuwae::EXTENT_POINTS).step_by(step) {
                unsafe { (*pts)[i] = tapuwae::extent_point(c, i as u32) };
            }
            HELP_DONE.fetch_add(1, core::sync::atomic::Ordering::Release);
            ferros_sys::wake(&HELP_DONE, 1);
            continue;
        }
        let ((p, fine, g, side), r) = unsafe { (HELP_PASS, FRESH_JOB.1) };
        let buf = unsafe { &mut (&mut *(&raw mut FRESH))[..side * side] };
        let mid = side as f32 * 0.5;
        let moved_on = || fine && FRESH_GEN.load(core::sync::atomic::Ordering::Acquire) != g;
        let step = 1 + HELPERS_UP.load(core::sync::atomic::Ordering::Acquire) as usize;
        if !tapuwae::render_button_pack16(buf, side, mid, mid, r as f32, unsafe { &*p }, &tapuwae::Look::attest(), if fine { 4 } else { 1 }, (t as usize, step), &moved_on) {
            HELP_STOPPED.store(true, core::sync::atomic::Ordering::Release);
        }
        HELP_DONE.fetch_add(1, core::sync::atomic::Ordering::Release);
        ferros_sys::wake(&HELP_DONE, 1);
    }
}

/// One pass for the handle as published at generation `g` (the whole mark when `full`, else the components; coarse or `fine`), with its time on the console (never the handle); then READY. A fine pass stops when the handle has moved on, and returns false. The thread's copy of the handle is wiped when it is done with it.
fn render_fresh_mark(full: bool, fine: bool, g: u64) -> bool {
    let (grants, r, salt) = unsafe { FRESH_JOB };
    let side = 2 * r + 4;
    let mut text = [0u8; 4 * MAX_CHARS];
    let n = with_fresh_text(|t, n| {
        text[..n].copy_from_slice(&t[..n]);
        n
    });
    let t0 = now();
    let buf = unsafe { &mut (&mut *(&raw mut FRESH))[..side * side] };
    let mask = unsafe { &mut (&mut *(&raw mut FRESH_MASK))[..(side * side).div_ceil(64)] };
    let mid = side as f32 * 0.5;
    let coarse = unsafe { &mut *(&raw mut FRESH_COARSE) };
    let map = unsafe { &mut *(&raw mut FRESH_MAP) };
    let moved_on = || fine && FRESH_GEN.load(core::sync::atomic::Ordering::Acquire) != g;
    let typed = core::str::from_utf8(&text[..n]).unwrap_or("");
    // Bound: the attest button, the whole disc at every change (it has no components to redraw alone), in the surface's own pixels (`pack16`, as `render_fresh` writes them: the G2t16 encoding first used here came out nearly white). Two passes, as the fresh mark's, through the same machinery (tapuwae `render_button_pack16`: the ball four samples to a lane call, as the fresh mark shades its components): one sample a pixel at once, then a 4 × 4 grid to clear it up, given up for a newer handle. The adaptive `Look::attest()` (up to 64 samples a pixel, one at a time) took 22 s for the first draw and 55 s a keystroke on the workers (2026-11-04).
    let done = if unsafe { BONDED } {
        let t = now();
        let p = placed(&salt, typed);
        GPU_PARTS_US[0].store(ferros_sys::us_since(t), core::sync::atomic::Ordering::Relaxed);
        // The quick pass on the GPU when its service is up (GPU.md), before any helper is woken: when it is drawn there the helpers have nothing to do this pass (and must not write the rows it fills).
        let gpu_drawn = !fine && gpu_quick(grants, r, &p);
        GPU_DREW.store(gpu_drawn, core::sync::atomic::Ordering::Relaxed);
        // The rows shared with the helpers (HELPERS): theirs first, then this thread's own, then every helper waited for, so `p` and the pass outlive them all.
        let up = if gpu_drawn { 0 } else { HELPERS_UP.load(core::sync::atomic::Ordering::Acquire) };
        if up > 0 {
            HELP_DONE.store(0, core::sync::atomic::Ordering::Relaxed);
            HELP_STOPPED.store(false, core::sync::atomic::Ordering::Relaxed);
            unsafe { HELP_PASS = (&p, fine, g, side) };
            HELP_KIND.store(0, core::sync::atomic::Ordering::Release);
            HELP_JOB.fetch_add(1, core::sync::atomic::Ordering::Release);
            ferros_sys::wake(&HELP_JOB, up);
        }
        let mine = gpu_drawn || tapuwae::render_button_pack16(buf, side, mid, mid, r as f32, &p, &tapuwae::Look::attest(), if fine { 4 } else { 1 }, (0, 1 + up as usize), &moved_on);
        loop {
            let d = HELP_DONE.load(core::sync::atomic::Ordering::Acquire);
            if d >= up {
                break;
            }
            ferros_sys::wait(&HELP_DONE, d, 0);
        }
        mine && !HELP_STOPPED.load(core::sync::atomic::Ordering::Acquire)
    } else {
        tapuwae::render_fresh(buf, side, mid, mid, r as f32, &salt, typed, &tapuwae::Look::fresh(), 4, mask, coarse, map, full, fine, &moved_on)
    };
    // A pass the CPU drew is in FRESH: the screen shows it from here (a GPU pass already moved MARK_FRONT to its output).
    if !GPU_DREW.load(core::sync::atomic::Ordering::Relaxed) {
        MARK_FRONT.store(0, core::sync::atomic::Ordering::Release);
    }
    for b in text.iter_mut() {
        unsafe { core::ptr::write_volatile(b, 0) };
    }
    let mut l = Line::new();
    let what = match (full, fine, done) {
        (true, _, _) => "drawn",
        (_, false, _) => "follows the handle",
        (_, true, true) => "cleared up",
        (_, true, false) => "refine stopped for a newer handle",
    };
    let _ = core::fmt::Write::write_fmt(&mut l, format_args!("ahau: attest mark {what} ({side} px, {}) in {} ms {}{}\n", if fine { "4x4" } else { "1" }, ferros_sys::us_since(t0) / 1000, if GPU_DREW.load(core::sync::atomic::Ordering::Relaxed) { "on the GPU" } else { "on the workers" }, if GPU_DREW.load(core::sync::atomic::Ordering::Relaxed) { { let q = |i: usize| GPU_PARTS_US[i].load(core::sync::atomic::Ordering::Relaxed); alloc::format!(" (params {} us, stage {} us, GPU call {} us: compile {} us, job {} us)", q(0), q(1), q(2), GPU_COMPILE_US.load(core::sync::atomic::Ordering::Relaxed), GPU_JOB_US.load(core::sync::atomic::Ordering::Relaxed)) } } else { alloc::string::String::new() }));
    console(grants, l.as_bytes());
    unsafe { FRESH_SIDE = side };
    FRESH_STATE.store(READY, core::sync::atomic::Ordering::Release);
    done
}

/// The handle as the mark's thread is to draw it, under FRESH_LOCK (held only for a copy of at most 4·MAX_CHARS bytes, so a spin).
fn with_fresh_text<R>(f: impl FnOnce(&mut [u8; 4 * MAX_CHARS], usize) -> R) -> R {
    while FRESH_LOCK.swap(true, core::sync::atomic::Ordering::Acquire) {
        core::hint::spin_loop();
    }
    let r = unsafe {
        let (t, n) = &mut *(&raw mut FRESH_TEXT);
        f(t, *n)
    };
    FRESH_LOCK.store(false, core::sync::atomic::Ordering::Release);
    r
}

/// Hand the mark's thread a handle, when it changed: copied under the lock, the generation moved on, the thread woken. `typed`: this is the handle as typed (the screen will show its frames); otherwise a preview, the handle as a key that is still down would make it (owner, 2026-10-29: the render starts at the touch, the text and its mark appear together at the lift).
fn publish_fresh_text(handle: &[u8], typed: bool) {
    let changed = with_fresh_text(|t, n| {
        if &t[..n] == handle {
            return false;
        }
        t[..handle.len()].copy_from_slice(handle);
        for b in t[handle.len()..].iter_mut() {
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        unsafe { (*(&raw mut FRESH_TEXT)).1 = handle.len() };
        true
    });
    if changed {
        FRESH_GEN.fetch_add(1, core::sync::atomic::Ordering::Release);
        ferros_sys::wake(&FRESH_GEN, 1);
    }
    if typed {
        SHOW_GEN.store(FRESH_GEN.load(core::sync::atomic::Ordering::Acquire), core::sync::atomic::Ordering::Release);
    }
}

/// The mark centred at (cx, cy) on the surface, as it stands: the rendered mark when READY (already the surface's 16-bit light, copied), the ring when RING, nothing while PENDING.
fn draw_mark(s: &mut [u64], w: usize, cx: usize, cy: usize, r: usize) {
    match FRESH_STATE.load(core::sync::atomic::Ordering::Acquire) {
        READY => {}
        RING => {
            mark(s, w, cx, cy, r);
            return;
        }
        _ => return,
    }
    let side = unsafe { FRESH_SIDE };
    let front = MARK_FRONT.load(core::sync::atomic::Ordering::Acquire);
    let fresh = unsafe { &(&*(&raw const FRESH))[..side * side] };
    let (x0, y0) = (cx - side / 2, cy - side / 2);
    for y in 0..side {
        for x in 0..side {
            // A GPU pass's output is read where it lies in the arena, through the handle (`Arena`); the CPU's from FRESH in the arc.
            let d = if front == 0 { fresh[y * side + x] } else { Arena::read64((front + 8 * (y * side + x)) as u64) };
            if d >> 48 == 0 {
                continue;
            }
            // The colour channels as they are (light over black, the surface's own scale); the surface keeps its own alpha.
            s[(y0 + y) * w + x0 + x] = d & ((1 << 48) - 1);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ahau_main(grants: u64, _input: u64, _input_len: u64) -> ! {
    unsafe { ferros_sys::relocate() };
    // The screen's own thread on the X3, beside the display server: the mark's passes hold all four workers (HELPERS) while a handle is typed, and a press or a lift drawn behind them waited for their slices. The mark's threads pin themselves to the workers.
    ferros_sys::pin(ferros_sys::CORES_BIG);
    let (display, touch) = (cap(grants, S_DISPLAY), cap(grants, S_TOUCH));
    let mut r = [0u8; ferros_sys::touch::REPLY];
    if call(display, &[5], &mut r) < 4 {
        console(grants, b"ahau: no display server\n");
        exit(1);
    }
    let (w, h) = (u16::from_le_bytes([r[0], r[1]]) as usize, u16::from_le_bytes([r[2], r[3]]) as usize);
    let base = ferros_sys::dma(cap(grants, S_SURF));
    if base == 0 || base == u64::MAX || w * h * 8 > 32 << 20 {
        console(grants, b"ahau: no surface\n");
        exit(2);
    }
    // Unlocked and bound already (unlock at boot, `device.unlock_at_boot`, AUTH.md: the kernel unlocked the device's own identity from the seed it kept, before init started anything; or this process started again after attest): no attest screen; the identity service (fgtw) loads its own from that space. The process stays all the same, as the device's keyboard (`host_words`, below, once the keyboard is built; until 2026-11-12 it ended here, and a device unlocked at boot had no keyboard for its kists). Unlocked but not bound is a join in progress (this screen restarted mid-way): the screen comes back, and the handle typed again is recognized at once.
    // Only while the identity service holds that person's roots (`ahau_core::attest_screen`): the kernel's kept seed and the service's kept roots are two keeps, and unlocked with the service holding none (the Pro, b970, 2026-11-18) nothing could hand them over and the device sat with no identity, no screen and no way to type the handle.
    // The screen comes up then (AUTH.md "Never stuck").
    let unlocked = ferros_sys::identity_unlocked(cap(grants, S_UNLOCK)) == Some(true);
    let bound_now = ferros_sys::identity_bound(cap(grants, S_UNLOCK)) == Some(true);
    let service = if unlocked && bound_now { service_state(grants) } else { ahau_core::SERVICE_NO_ROOTS };
    let at_boot = !ahau_core::attest_screen(unlocked, bound_now, service);
    if unlocked && bound_now && !at_boot {
        console(grants, b"ahau: unlocked and bound, but the identity service holds no roots: the attest screen, so the handle typed hands them over\n");
    }
    // An approve waiting (attest to approve; ahau_core::approve): the kernel holds the request and started this screen again for it (SYS_UNLOCK op 16). Only on a bound device: anything else is no approve.
    // The person is present while it waits (owner, 2026-12-08: "So back button needs to actually go back, not drop the user at the attest screen if they decide not to approve a change."; until then the ask locked, and this read it only while locked): the screen comes up over what they were doing, with their wallpaper and everything else left as it is, and goes again at Back or a good approve.
    let approve = if bound_now { ferros_sys::approve::pending(cap(grants, S_UNLOCK)).and_then(ahau_core::approve::Request::from_word) } else { None };
    if let Some(r) = approve {
        let mut l = Line::new();
        let _ = core::fmt::Write::write_fmt(&mut l, format_args!("ahau: an approve waits (kind A#{}, A#{}), the person {}: the button says approve\n", r.kind, r.arg, if unlocked { "present, nothing locked" } else { "not present, the device locked" }));
        console(grants, l.as_bytes());
    }
    // An update's approve: the write's bell registered now, before any try, so the kernel knows from the write's first step that this screen draws it (`update_screen`) and writes no line of its own over the glass.
    if approve.is_some_and(|r| r.kind == ahau_core::approve::UPDATE) {
        let heard = ferros_sys::bell(ferros_sys::BELL_UPDATE, &UPDATE_BELL);
        UPDATE_HEARD.store(heard, core::sync::atomic::Ordering::Release);
        console(grants, if heard { b"ahau: the approve is an update's: its write is drawn here, told by the kernel's bell
".as_slice() } else { b"ahau: the approve is an update's; this kernel has no bell for its write (one from before 2026-12-09): the screen goes at the approve as before
" });
    }
    // No screen only with none waiting.
    let at_boot = at_boot && approve.is_none();
    if at_boot {
        console(grants, b"ahau: the identity was unlocked at boot; no attest screen\n");
        // The person's wallpaper from the seed kept when they last typed their handle (`wallpaper`).
        if let Some(ws) = read_secret(grants, ferros_kept::secret::Kind::WallpaperSeed, b"wallpaper") {
            send_wallpaper(cap(grants, S_DISPLAY), &ws);
        }
    }
    let mode = Mode::Fresh;
    let mut kb = Keyboard::new(w, ferros_sys::active_circle(w, h));
    fit_bar(cap(grants, S_DISPLAY), &mut kb);
    // The bar's words in the person's language (the left key clears what is typed); the board cache follows them (`board_key`).
    {
        use ferros_lang::{t, Msg};
        kb.left = t(Msg::KeyClear);
        kb.bar = [t(Msg::KeyClear), t(Msg::KeyShift), honeycomb::BAR_KEYS[honeycomb::B_ALT], t(Msg::KeySpace), t(Msg::KeyDel), t(Msg::KeyEnter)];
    }
    // The device's layout; a value from a newer build than this one falls back to the default.
    let l = ferros_sys::pref(ferros_sys::PREF_LAYOUT) as usize;
    kb.layout = if l < honeycomb::LAYOUTS { l } else { 0 };
    let bound = ferros_sys::identity_bound(cap(grants, S_UNLOCK)) == Some(true);
    unsafe { BONDED = bound };
    // The keyboard's back buffer, when init granted a second surface (an older init does not: the board then redraws in place).
    let back = match ferros_sys::dma(cap(grants, S_BACK)) {
        b if b == 0 || b == u64::MAX || b == base => 0,
        b => b,
    };
    let mut a = Ahau { grants, display, base, w, h, kb, mode, bound, wall: None, roots_pending: false, roots_gen: 0, client_seen: 0, holder_seen: 0, holder: 0, marked: false, handle: [0; TEXT_BYTES], len: 0, chars: 0, caret: 0, scale: core::cell::Cell::new(ferros_sys::ui_scale() as f32), text_to: core::cell::Cell::new(base), status_text: core::cell::Cell::new(([0; 256], 0)), denied: core::cell::Cell::new(false), shredding: false, word_buf: [0; 512], word_len: 0, nets_seen: 0, back, boards: core::cell::Cell::new([None; 2]), shown_board: core::cell::Cell::new(0), wave_top: core::cell::Cell::new(true), blink_next: core::cell::Cell::new(0), blink_rng: core::cell::Cell::new(0xDEAD_BEEF), pan: core::cell::Cell::new(0), grab: core::cell::Cell::new(None), under: Mode::Fresh, stash: ([0; TEXT_BYTES], 0, 0, 0), nets: [0; 1 << 11], nets_len: 0, pick: ([0; 32], 0), filter: ([0; 128], 0, 0), joining: false, pressed: core::cell::Cell::new(None), keys_lit: core::cell::Cell::new(0), keys_due: core::cell::Cell::new(false), keys_sent: core::cell::Cell::new(false), status_lines: core::cell::Cell::new(0), words_shown: core::cell::Cell::new(false), words_scroll: core::cell::Cell::new(0), words_grab: core::cell::Cell::new(None), words_dys: core::cell::Cell::new([0; 3]), words_fling: core::cell::Cell::new(0.), words_fling_res: core::cell::Cell::new(0.), words_max: core::cell::Cell::new(0), words_frame: core::cell::Cell::new(None), dev_name: ([0; 48], 0), words_open: false, confirm_echo: false, approve, remove_keys: None, told: ferros_lang::Msg::RemoveNotStarted };
    console(grants, if back != 0 { b"ahau: the keyboard's back buffer is a second surface\n" } else { b"ahau: no second surface: the keyboard redraws in place\n" });
    // Unlocked at boot (above): straight to the keyboard, the attest screen never shown.
    if at_boot {
        // The proof this process owes a boot slot that is proving itself (kernel proving.rs; docs/BOOT.md "The slot proves itself"): with no attest screen to show, that it is up as the keyboard.
        ferros_sys::proving::proved(ferros_sys::proving::ATTEST);
        a.host_words();
    }
    // The identity service's two threads (`roots_thread`, `client_thread`): both sleep until a handle is typed.
    ferros_sys::thread_spawn(roots_thread, unsafe { &mut *(&raw mut ROOTS_STACK) }, grants);
    ferros_sys::thread_spawn(client_thread, unsafe { &mut *(&raw mut CLIENT_STACK) }, grants);
    // The network page's list (`wlan_thread`): it sleeps until the page opens.
    ferros_sys::thread_spawn(wlan_thread, unsafe { &mut *(&raw mut WLAN_STACK) }, grants);
    // Attest with a tag (`tag_thread`): the NFC driver's TAG held while this screen is up.
    ferros_sys::thread_spawn(tag_thread, unsafe { &mut *(&raw mut TAG_STACK) }, grants);
    // Its doorbell (`probe_thread`): a touch on the empty entry asks the NFC driver to make sure its chip reads.
    ferros_sys::thread_spawn(probe_thread, unsafe { &mut *(&raw mut PROBE_STACK) }, grants);
    start_fresh_mark(grants, w / 3);
    a.retint();
    a.all();
    // The attest screen's first window, and the proof this process owes a boot slot that is proving itself (kernel proving.rs): said once the display has taken the window, never when it refused it.
    if a.show() {
        ferros_sys::proving::proved(ferros_sys::proving::ATTEST);
    } else {
        console(grants, b"ahau: the display refused the attest screen's first window\n");
    }
    // The upper-case board drawn ahead too, so the first shift is a tint and a copy.
    if back != 0 {
        let mut up = a.kb.clone();
        up.shift = honeycomb::Shift::Once;
        a.prepare_board(&up);
    }
    console(grants, b"ahau: no identity in hand; type the handle\n");
    let mut polls = 0u32;
    let mut touches = Touches::new(w);
    // Every key exact: a rolling finger still types where it landed.
    touches.trace_words = false;
    let mut held = [(0u8, 0i64, 0i64); 16];
    // The pinch above the keyboard: (spread at its start, the scale then), and whether the touch now down is one (`rescale`).
    let mut pinch: Option<(f32, f32)> = None;
    // The data link's state last drawn into the status while looking (None outside it).
    let mut link_up: Option<bool> = None;
    let mut pinched = false;
    // A pull (the network page down, or up again) acts once per touch: set when it acts, cleared when every finger lifts.
    let mut pulled = false;
    // A finger on one of the system's places (op 41): which (bit 7 once it moved: no longer a tap), where it landed, whether it acted; whether this touch's landing was asked about yet.
    let mut orb: Option<(u8, i64, i64, bool)> = None;
    let mut orb_asked = false;
    // The helm's Back swiped inward over an approve: its cancel is done at the lift.
    let mut back_at_lift = false;
    // Whether this touch's landing was looked at for the network page's rows and buttons.
    let mut press_asked = false;
    // The key typed at its press (COMMIT_AT_PRESS), whose tap at the lift is then only its letting go.
    let mut pressed: Option<Key> = None;
    // The last frame of the mark put on the glass (FRESH_DONE's count).
    let mut mark_shown = 0u64;
    // `tag_thread`'s copy last taken, and the tag last refused (its UID and length) while its denial stands.
    let mut tag_seen = 0u32;
    let mut tag_refused: Option<([u8; 10], usize)> = None;
    loop {
        // The process watchdog's pet, once a pass (ferros_sys::pet; measuring, `diag pets`).
        ferros_sys::pet();
        let done = FRESH_DONE.load(core::sync::atomic::Ordering::Acquire);
        let typed = FRESH_DONE_GEN.load(core::sync::atomic::Ordering::Acquire) == SHOW_GEN.load(core::sync::atomic::Ordering::Acquire);
        // Not while the network page covers the mark: it is drawn whole when the page closes.
        if done != mark_shown && typed && !a.net_open() {
            let (cx, cy, r) = a.mark_at();
            draw_mark(a.surf(), a.w, cx, cy, r);
            a.present(cy - r - 2, cy + r + 2);
            a.show();
            mark_shown = done;
        }
        // The blinkey's tick, when due: the entry line drawn again with the wave flipped, and only its rows presented.
        if a.blink() {
            a.show_entry();
        }
        // While it looks for the identity, the status follows the network: "Waiting for connectivity." with no data link, the looking words once one is up (and back), redrawn only when that changes.
        if matches!(a.mode, Mode::Looking | Mode::Grey) {
            let up = ferros_sys::data_link_up(&ferros_sys::facts());
            if link_up != Some(up) {
                if link_up.is_some() {
                    a.status(a.prompt().as_str());
                    a.show();
                }
                link_up = Some(up);
            }
        } else {
            link_up = None;
        }
        let n = call(touch, &[1], &mut r) as usize;
        let count = if n >= 1 && n != ferros_sys::ERR as usize { (r[0] as usize).min(16) } else { 0 };
        let mut k = 0;
        while k < count && 1 + (k + 1) * ferros_sys::touch::REC <= n {
            let rec = &r[1 + k * ferros_sys::touch::REC..1 + (k + 1) * ferros_sys::touch::REC];
            held[k] = (rec[0], u16::from_le_bytes([rec[4], rec[5]]) as i64, u16::from_le_bytes([rec[6], rec[7]]) as i64);
            k += 1;
        }
        // Two fingers above the keyboard: a pinch, the scale following their spread, 64ths of an octave by log₂ of how far they opened since they began (as the map's pages), kept as the device's when they lift. Until every finger lifts, the touches above the keyboard are the pinch's, not taps or drags.
        // It starts with both above the keyboard and holds wherever they wander after (owner, 2026-11-09: "the two finger zoom gets cancelled when you touch the keyboard"); one finger lifted, the other is still the pinch's, until both are up.
        if k == 2 && (pinch.is_some() || (held[0].2 < a.kb.top as i64 && held[1].2 < a.kb.top as i64)) {
            let (dx, dy) = (held[0].1 - held[1].1, held[0].2 - held[1].2);
            // WHY the floor of 1: two fingers on one spot have no spread, and log₂ of a ratio over 0 is infinite.
            let d = (((dx * dx + dy * dy) as u64).isqrt() as f32).max(1.);
            let (d0, s0) = *pinch.get_or_insert((d, a.scale.get()));
            // WHY the bounds: the preference's own range, half to twice (the kernel refuses anything past it).
            let s = (s0 + 64. * libm::log2f(d / d0)).clamp(-64., 64.);
            if (s - a.scale.get()).abs() >= 1. {
                a.scale.set(s);
                a.rescale();
            }
            pinched = true;
        }
        // The buttons (and the network page's rows) under a lone finger: lit at its landing, back at rest if it leaves them, acting at the lift while still on them (`net_release`; owner, 2026-11-09: "any movement just ... cancels"). A second finger (a pinch) lets the element go.
        {
            if k == 1 {
                let (x, y) = (held[0].1, held[0].2);
                if !press_asked {
                    press_asked = true;
                    // A landing on the screen with nothing typed yet: the NFC driver's doorbell (`TAG_PROBE`), so a tag held next reads even if its chip had stopped.
                    if a.mode == Mode::Fresh && a.len == 0 {
                        TAG_PROBE.fetch_add(1, core::sync::atomic::Ordering::AcqRel);
                        ferros_sys::wake(&TAG_PROBE, 1);
                    }
                    // Any press after a denial: the screen's own words again, before the press does anything else.
                    if a.denied.take() {
                        a.status(a.prompt().as_str());
                        a.show();
                    }
                    if y < a.kb.top as i64 && a.net_press(x, y) {
                        a.show();
                    }
                } else if a.pressed.get().is_some() {
                    a.net_follow(x, y);
                    if a.pressed.get().is_none() {
                        a.show();
                    }
                }
            } else if k >= 2 {
                if let Some(e) = a.pressed.take() {
                    a.net_redraw(e);
                    a.show();
                }
            }
        }
        if k == 0 {
            if a.pressed.get().is_some() {
                a.net_release();
                a.show();
            }
            press_asked = false;
        }
        // The system's places around the glass, which are the display's, so a finger on one never reaches this screen's own touches: asked of the display where a lone finger lands (op 41), as the map does. The WiFi circle (1) tapped still opens the network page; a radio's circle (0-4) pulled toward the centre switches that radio (owner, 2026-12-30: "Tap opens, pull down toggles on/off"; from 2026-11-07 it was the other way about); the back corner (9) swiped inward, or tapped, steps back. Inward is the finger's travel along the line from where it landed to the screen's centre, past a twelfth of the span (the map's measure, 2wh/(w+h)).
        if k == 1 {
            let (x, y) = (held[0].1, held[0].2);
            match orb {
                // Only where the glass is not this screen's own (`window::mine`) and no button took the press: op 41 calls the whole lower half outside the app's circle the back region, which takes in this screen's buttons and keys, and a press on them is theirs.
                None if !orb_asked && (a.pressed.get().is_some() || window::mine(display, base, x as u16, y as u16)) => orb_asked = true,
                None if !orb_asked => {
                    orb_asked = true;
                    let mut m = [41u8, 0, 0, 0, 0];
                    m[1..3].copy_from_slice(&(x as u16).to_le_bytes());
                    m[3..5].copy_from_slice(&(y as u16).to_le_bytes());
                    let mut q = [0xFFu8; 1];
                    if call(display, &m, &mut q) == 1 && (q[0] < 5 || q[0] == 9) {
                        orb = Some((q[0], x, y, false));
                        // The back button of the helm lit at once (display op 54).
                        if q[0] == 9 {
                            helm_light(display, 9, 0.5);
                        }
                    }
                }
                Some((what, x0, y0, false)) => {
                    let (ux, uy) = ((a.w as i64 / 2 - x0) as f32, (a.h as i64 / 2 - y0) as f32);
                    let inward = ((x - x0) as f32 * ux + (y - y0) as f32 * uy) / libm::sqrtf(ux * ux + uy * uy);
                    let span = (2 * a.w * a.h) as f32 / (a.w + a.h) as f32;
                    // The helm's back button follows the swipe, as the map's does: ½(1 + tanh(inward / threshold)).
                    if what & 0x7F == 9 {
                        helm_light(display, 9, 0.5 * (1.0 + libm::tanhf(inward / (span * (1. / 12.)))));
                    }
                    if inward > span * (1. / 12.) {
                        // Acted: the lift is not a tap as well (a swipe first seen already far from its landing never set the moved bit).
                        orb = Some((what | 0x80, x0, y0, true));
                        if what & 0x7F == 9 {
                            helm_light(display, 9, 1.0);
                        }
                        match what & 0x7F {
                            // A radio's circle pulled toward the centre: that radio off or on (preference 15, as the map does after attest; owner, 2026-12-30: "Tap opens, pull down toggles on/off"). The display redraws the circle from the preference.
                            r if r < 5 => {
                                let off = ferros_sys::pref(ferros_sys::PREF_RADIOS_OFF) ^ (1 << r);
                                ferros_sys::set_pref(cap(grants, S_SETTINGS), ferros_sys::PREF_RADIOS_OFF, off);
                                let mut l = Line::new();
                                let _ = core::fmt::Write::write_fmt(&mut l, format_args!("ahau: status circle {r} pulled: radios off G#{off:02X}\n"));
                                console(grants, l.as_bytes());
                            }
                            // An approve's cancel waits for the lift: the screen may go with it (`go_back`), and a finger still down as it went would land on whatever is under the screen, which reads the same glass (the deck takes it as a press of its own, and Back would step two things back).
                            9 if ahau_core::approve::back_cancels(a.approve, a.mode == Mode::Fresh) => back_at_lift = true,
                            9 if a.can_go_back() => a.go_back(),
                            _ => {}
                        }
                        a.show();
                    } else if (x - x0).abs() + (y - y0).abs() > (a.w / 64) as i64 {
                        // Moved, not yet far: no longer a tap.
                        orb = Some((what | 0x80, x0, y0, false));
                    }
                }
                _ => {}
            }
        }
        // The helm's back button let go: its light out (the display fades it).
        if k == 0 && orb.is_some_and(|o| o.0 & 0x7F == 9) {
            helm_light(display, 9, 0.0);
        }
        if k == 0 {
            match orb {
                // The back corner swiped inward over an approve, now let go: its cancel (above).
                _ if back_at_lift => {
                    back_at_lift = false;
                    if a.can_go_back() {
                        a.go_back();
                        a.show();
                    }
                }
                // The back corner tapped still: back.
                Some((9, _, _, false)) if a.can_go_back() => {
                    a.go_back();
                    a.show();
                }
                // The WiFi circle tapped still: its page, the network page (owner, 2026-12-30: "Tap opens"). The other radios have no page before attest, so a tap on theirs does nothing here.
                Some((1, _, _, false)) => {
                    a.net_pull();
                    a.show();
                }
                _ => {}
            }
            orb = None;
            orb_asked = false;
            pulled = false;
            a.release_words();
        }
        if k == 0 {
            if pinch.take().is_some() {
                ferros_sys::set_pref(cap(grants, S_SETTINGS), ferros_sys::PREF_SCALE, libm::roundf(a.scale.get()) as i8 as u8);
            }
            pinched = false;
        }
        let mut keys = [(0u8, 0i64, 0i64); 16];
        let mut nk = 0;
        for &f in &held[..k] {
            if !pinched {
                keys[nk] = f;
                nk += 1;
            }
        }
        let mut outs = [Touch::Traced; 48];
        let mut no = 0;
        touches.poll(&mut a.kb, &keys[..nk], &mut |x, y| window::mine(display, base, x as u16, y as u16), &mut |t| {
            outs[no] = t;
            no += 1;
        });
        // A key let go without its tap (the finger slid off) is drawn at rest again (a tap redraws the whole board, so a lift does not) and leaves the typed handle as it was: its preview gives way to the typed handle again, decided after the whole poll, since a lift reports the key's Unlight just before its Tap.
        let mut slid = None;
        for &t in &outs[..no] {
            match t {
                Touch::Light(key) => {
                    // The lit key on the glass first: preparing a whole board takes some 50 ms.
                    let t0 = now();
                    a.light(key, true);
                    let mut l = Line::new();
                    let _ = core::fmt::Write::write_fmt(&mut l, format_args!("ahau: key lit in {} us\n", ferros_sys::us_since(t0)));
                    console(a.grants, l.as_bytes());
                    a.prepare(key);
                    if COMMIT_AT_PRESS {
                        // The stroke at the press: the handle, the keys' rainbow and the mark all move now; the lift only lets the key go.
                        let t0 = now();
                        a.tap(key);
                        a.light(key, true);
                        pressed = Some(key);
                        let mut l = Line::new();
                        let _ = core::fmt::Write::write_fmt(&mut l, format_args!("ahau: typed at the press in {} us (retint {}, board {}, tint {}, present {})\n", ferros_sys::us_since(t0), unsafe { LIFT_US[0] }, unsafe { LIFT_US[1] }, unsafe { LIFT_US[2] }, unsafe { LIFT_US[3] }));
                        console(a.grants, l.as_bytes());
                    } else {
                        // The mark previews the key under the finger, shown once the lift makes it the typed handle.
                        a.preview(key);
                    }
                }
                Touch::Unlight(key) => {
                    slid = Some(key);
                }
                // Already typed at its press: the lift lets the key go.
                Touch::Tap(key) if pressed == Some(key) => {
                    pressed = None;
                    a.light(key, false);
                    slid = None;
                }
                Touch::Tap(key) => {
                    let t0 = now();
                    a.tap(key);
                    let mut l = Line::new();
                    let _ = core::fmt::Write::write_fmt(&mut l, format_args!("ahau: lift drawn in {} us (retint {}, board {}, tint {}, present {})\n", ferros_sys::us_since(t0), unsafe { LIFT_US[0] }, unsafe { LIFT_US[1] }, unsafe { LIFT_US[2] }, unsafe { LIFT_US[3] }));
                    console(a.grants, l.as_bytes());
                    slid = None;
                }
                Touch::TapAt(x, y) if !pinched => a.tap_at(x, y),
                Touch::TapAt(..) => {}
                // A pull down from the mark's upper half opens the network page, a pull up on the page closes it (an eighth of the width, once per touch); a drag on the entry line pans it (TEXT.md).
                Touch::Drag(x0, y0, x, y) if !pinched => {
                    let (_, cy, _) = a.mark_at();
                    let reach = (a.w / 8) as i64;
                    if !pulled && !a.net_open() && y0 < cy as i64 && y - y0 > reach {
                        pulled = true;
                        a.net_pull();
                    } else if !pulled && a.mode == Mode::Networks && y0 < a.kb.top as i64 && y0 - y > reach {
                        pulled = true;
                        a.net_close();
                    } else if matches!(a.mode, Mode::Join) && { let (b0, b1) = a.words_band(); (b0 as i64..b1 as i64).contains(&y0) } {
                        a.scroll_words(y0, y);
                    } else {
                        a.drag_text(x0, y0, x);
                    }
                }
                Touch::Drag(..) => {}
                // A handle is exact bytes, typed key by key: no shape writing here.
                Touch::Trail(..) | Touch::Traced => {}
            }
        }
        if let Some(key) = slid {
            if pressed == Some(key) {
                pressed = None;
            }
            a.light(key, false);
            publish_fresh_text(&a.handle[..a.len], true);
        }
        // A tag read (`tag_thread`'s copy, read when it moved): on the entry it attests as a typed handle would (`tag_attest`). The driver reads a tag held to the device every half second, so a tag refused is not tried again while its denial stands; the next press clears both.
        if let Some((seq, (uid, n))) = tag_take(tag_seen) {
            tag_seen = seq;
            let again = a.denied.get() && tag_refused == Some((uid, n));
            // An approve too (owner, 2026-11-24), but for attest at boot on, which only the handle typed turns on (a tag never keeps the seed; the kernel refuses it).
            if a.mode == Mode::Fresh && a.approve.is_none_or(|r| r.kind != ahau_core::approve::ATTEST_AT_BOOT_ON) && !again {
                tag_refused = if a.tag_attest(&uid[..n]) { None } else { Some((uid, n)) };
                a.show();
            }
        }
        // Following the identity service's verdict while the identity is looked up or joined: `client_thread`'s copy, read when it moved (no call here).
        polls += 1;
        let held = !a.net_open() && a.follow_holder();
        let followed = held || (!a.net_open() && (a.follow_client() || a.follow_removal()));
        // The network page: the list each pass (a copy, no call); a join's outcome from the facts about four times a second.
        if a.net_open() && (!a.joining || polls % 64 == 0) && a.net_poll() {
            a.show();
        }
        if a.follow_layout() || no > 0 || followed {
            a.show();
        }
        // The words flinging after a lift: stepped once per frame the panel started since the last step (display op 24 waits for the next and gives its count), as the settings pages are.
        if a.words_fling.get() != 0. {
            let mut fr = [0u8; 4];
            call(display, &[24], &mut fr);
            let f = u32::from_le_bytes(fr);
            let steps = a.words_frame.get().map_or(1, |p| f.wrapping_sub(p));
            a.words_frame.set(Some(f));
            for _ in 0..steps {
                if !a.step_words() {
                    break;
                }
            }
            a.show();
            continue;
        }
        sleep_until(now() + freq() / 240);
    }
}

/// A console line in a fixed buffer.
struct Line {
    b: [u8; 256],
    n: usize,
}

impl Line {
    fn new() -> Line {
        Line { b: [0; 256], n: 0 }
    }
    fn as_bytes(&self) -> &[u8] {
        &self.b[..self.n]
    }
    fn as_str(&self) -> &str {
        core::str::from_utf8(self.as_bytes()).unwrap_or("")
    }
}

impl core::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let mut k = s.len().min(self.b.len() - self.n);
        // WHY: the line is fixed and `s` a translation of any length; a cut inside a character makes the whole line invalid UTF-8, which reads as nothing. PROOF: 0 is always a boundary, so the loop ends.
        while !s.is_char_boundary(k) {
            k -= 1;
        }
        self.b[self.n..self.n + k].copy_from_slice(&s.as_bytes()[..k]);
        self.n += k;
        Ok(())
    }
}

/// A message of the attest screen in the person's language (ferros_lang), as a line.
fn tx(m: ferros_lang::Msg) -> Line {
    let mut l = Line::new();
    let _ = core::fmt::Write::write_str(&mut l, ferros_lang::t(m));
    l
}

/// A message with holes in the person's language, its counts in their base.
fn sx(m: ferros_lang::Say) -> Line {
    let mut l = Line::new();
    let _ = ferros_lang::s(m, &mut l);
    l
}

/// A fleet or identity message (fgtw's, shared with Photon) in the person's language.
fn fl(m: ferros_lang::Fleet) -> Line {
    let mut l = Line::new();
    let _ = ferros_lang::fleet(m, &mut l);
    l
}

/// A signed number in the person's base (a network's signal in dBm).
fn signed(n: i64) -> Line {
    let mut l = Line::new();
    if n < 0 {
        let _ = core::fmt::Write::write_str(&mut l, "-");
    }
    if let Ok(tatau::Out::Nothing) = tatau::count(&mut l, ferros_sys::numbers(tatau::Style::Glyphs), n.unsigned_abs(), 1) {
        let _ = core::fmt::Write::write_str(&mut l, "0");
    }
    l
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    ferros_sys::panic_report(env!("CARGO_BIN_NAME"), info)
}

/// The wallpaper seed to the display server (its op 42, `wallpaper`): it makes the person's wallpaper from it, or shows their own.
fn send_wallpaper(display: u64, ws: &[u8; 32]) {
    let mut m = [0u8; 33];
    m[0] = 42;
    m[1..].copy_from_slice(ws);
    let mut r = [0u8; 16];
    let _ = ferros_sys::call(display, &m, &mut r);
}
/// The keyboard's bar divided over the glass the eye sees (display op 53: the glass's columns on a row), averaged over the bar's top and foot rows (owner, 2026-11-08: "go off center intersect of squircle for divisions"). A display without the op leaves the screen's width.
fn fit_bar(display: u64, kb: &mut honeycomb::Keyboard) {
    let (top, foot) = kb.bar_rows();
    let mut span = [0f32; 2];
    for y in [top, foot] {
        let mut r = [0u8; 8];
        if ferros_sys::call(display, &[53, y as u8, (y >> 8) as u8], &mut r) < 4 {
            return;
        }
        span[0] += u16::from_le_bytes([r[0], r[1]]) as f32 * 0.5;
        span[1] += u16::from_le_bytes([r[2], r[3]]) as f32 * 0.5;
    }
    kb.fit_bar(span[0], span[1]);
}

/// A network's name as the page shows it: printable ASCII kept, anything else a `?` (the driver joins ASCII names only; the bytes of others are not trusted to be text).
/// Whether WiFi is joined: its link's STATE measure 2 (the driver's, facts 41-48), so the page says the network kept is connected, not merely kept (owner, 2026-11-09: "it just says pangolin kept, nothing about connected").
fn wifi_joined() -> bool {
    let f = ferros_sys::facts();
    f.0[33 + 8..41 + 8].iter().filter_map(|&m| ferros_sys::measure_of(m)).any(|m| m.0 == ferros_sys::measure::STATE && m.1 == 2)
}

fn printable(name: &[u8]) -> ([u8; 35], usize) {
    // Three bytes past the longest name: room for the "..." of one cut short (`net_draw`).
    let mut t = [0u8; 35];
    for (o, &c) in t.iter_mut().zip(name) {
        *o = if (0x20..0x7F).contains(&c) { c } else { b'?' };
    }
    (t, name.len())
}

/// Board pixel `i` in the handle's tints: its grey, each channel moved toward the key's tint by the pixel's weight (a label keeps its own grey), as working values, premultiplied (the key's edge already holds only its share).
fn board_px(b: &Board, tint: &[[u16; 3]; 64], i: usize) -> u64 {
    let one = 1i64 << 14;
    let (p, wt, c) = (b.base[i] as i64, b.weight[i] as i64, &tint[b.index[i] as usize]);
    let ch = |c: u16| (p * (one + (wt * (c as i64 - one) >> 14)) >> 14) as u64;
    ch(c[0]) | ch(c[1]) << 16 | ch(c[2]) << 32
}

/// Working pixel `p` over the opaque background `bg`, front to back: a clear pixel (bit 63) is the background, a partly see-through one (its transparency Q14 in bits 49-62) its own premultiplied light plus the background by that transparency, an opaque one itself; bit 48 (no dither) kept, the transparency gone.
/// No limit on the sum: each channel is a weighted mean of the pixel's straight value and the background's, so it stays in 16 bits.
fn solid(p: u64, bg: u64) -> u64 {
    if p >> 63 != 0 {
        return bg;
    }
    let tr = p >> 49 & 0x3FFF;
    let ch = |sh: u32| ((p >> sh & 0xFFFF) + ((bg >> sh & 0xFFFF) * tr >> 14)) << sh;
    (p & 1 << 48) | ch(0) | ch(16) | ch(32)
}

/// A board pixel's see-through part (`Board::clear`, 0 to 255) as the display's working transparency: Q14 in bits 49-62, or bit 63 when clear through.
fn clear_bits(c: u8) -> u64 {
    if c == 255 { 1 << 63 } else { ((c as u64) << 6) << 49 }
}

/// A helm button's light (display op 54): `corner` 8 deck or 9 back, `level` 0 to 1.
fn helm_light(display: u64, corner: u8, level: f32) {
    let q = ((level * 65535.0) as u16).to_le_bytes();
    let mut r = [0u8; 4];
    let _ = call(display, &[54, corner, q[0], q[1]], &mut r);
}
