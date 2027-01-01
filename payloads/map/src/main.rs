//! The map (SHELL.md): the device is a map of your life. Every person, message, photo and app is a circle on one plane; the view is a camera over it, and the camera is the only thing that moves.
//!
//! The circles: one is built in, the system's own: the device's settings, one side only (owner, 2026-11-05: "that should only have one side, it's the OS settings page"). Nothing else is (owner, 2026-11-04: "For the baked in circles, there should be one. System settings, that's it. You want a clock? INSTALL IT YOURSELF!!!"): every other circle is a kist the person stows (docs/GLOSSARY.md: the signed capsule as this device checked, compiled and sealed it), a kist circle, and the map knows nothing about it until then. The placement below (a seeded random fit with generous air) is for when there are more.
//!
//! The gestures (owner, 2026-10-22: "two finger scale/move for edits and back to a normal two finger vs one finger for the back"):
//! - One finger dragged from the air moves the plane; dragged from a circle, it moves that circle.
//! - Two fingers both inside one circle move and size that circle; otherwise they pinch to zoom and twist to turn the plane, about the point between them.
//! - Only circles smaller than three quarters of the screen's width can be taken hold of: zoomed in until a circle fills the view, it is a place, and the fingers move the plane again.
//! - A one-finger tap on a circle arrives at it: the next frame has its page inscribed in the circle an app lives in (ferros_sys::active_circle, the display's hairline; owner 2026-11-05: "each active app has the same theme, circle inscribed"). A tap in the air around an arrived circle leaves it.
//! - Whatever was moved is kept in the vault when the fingers lift (owner, 2026-10-22: arranging is always on, no mode).
//! - Nothing is animated and nothing is timed (owner, 2026-10-22: "no animations ... instant, always, no timers"): a view is simply there on the next frame, and a tap is fingers down and up without moving, however long they rested.
//!
//! All of it integer: the camera centre in world units ×256, the zoom in 16.16, pinches by integer square roots.
//!
//! Positions are deterministic until the person arranges by hand; then each moved circle is kept in the vault, in the one deck document (`map.deck`, ferros_kept::deck) by what the circle is (its thing, `ht`), never its name, and wins over the seeded place from then on.
//!
//! Started by init (payloads/init), only once a person has attested (it reads their space). Grant slots: 0 console, 1 display (use), 2 touch (use), 3 settings, 4 the vault scope `map.`, 5 the identity service (use fgtw: the Fleet page, and the identity space: the arrangement and kists written from the person's fleet are read again when its generation moves, docs/IDENTITY-SPACE.md), 6 the vault scope `kists.`, 7 use launch (init), 8 use kists (the stower, payloads/kists: the Deck page stows, updates and unstows through it, stower.rs), 9 use nfc (attest with a tag: the NFC page adds a tag, AUTH.md), 10 use torch (the kernel's, not init's, the slot after the last: the quick row, quick.rs).

#![no_std]
#![no_main]

extern crate alloc;

mod stower;
mod quick;
/// Notes on the deck (docs/NOTIFY.md): the kernel's list, the glows, the resting view, the Deck button, the live takeover.
mod notes;
mod typed;
// The battery's charge voltage cap (docs/CHARGING.md): its slider's mapping and its words' numbers.
mod charge;
/// The WiFi page's picker (docs/WIFI.md "The picker"): the networks in range and remembered, a pick, the passphrase typed into the view's field with the system keyboard docked under the page, the join, a network forgotten.
mod wifi;
/// The deck's drop targets while an item is dragged: About, Unstow, Stop; and the one Stop path.
mod targets;
/// The camera's geometry (the deck's fit and turn, a flight's spiral), pure so tools/deck-fit tests it on the host.
mod camera;
mod reach;
/// The deck packed into the screen (Back's swipe on the deck), pure so tools/deck-fit tests it on the host.
mod jam;
/// The screenshot's two-finger slide on the helm, pure so tools/chords tests it on the host.
mod pair;
// The Sound page's speaker, microphone and buzz tests (owner, 2026-11-22; on Developer until 2026-11-24).
mod devtest;
// The Sound page's level tree (2026-11-29, docs/AUDIO.md "The level tree"): the classes' levels, rules and sinks, and a dial and a mute a kist.
mod sound;
// The settings' colour by wavelength and their pages as cards (owner, 2026-11-28; COMPOSITOR.md "Cards").
mod look;
mod sheet;
/// The deck's undo (owner, 2026-12-04): Back's tap on the plane reverses the last gesture, Again redoes it, one step kept.
mod undo;
// The undo's steps, with no map in them (the host tests them, tools/deck-fit).
mod steps;
/// Fingers and the content they move (docs/SHELL.md "Fingers and the content"): the reference taken again at every finger landed or lifted, the speed at a lift in shown frames, the deck's fit over every finger; pure, tools/deck-fit tests it on the host.
mod gesture;
// The Device page (owner, 2026-12-09; docs/DEVICE-PAGE.md): the RAM as a picture and who holds it, from the kernel's census.
mod device;
mod keymark;

use alloc::vec::Vec;
use camera::spring_at;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, Ordering};
use ferros_sys::{call, cap, console, freq, now, sleep_until};
use ferros_lang::{Fleet as FleetMsg, Lang, Msg, Say};
use tatau::Style;
use ferros_kept::deck::{self, CircleId, Deck};

/// A message in the person's language (ferros_lang), read at draw time like every preference.
fn tr(m: Msg) -> &'static str {
    ferros_lang::t(m)
}

/// A message with holes in the person's language, its numbers in their base, as a line.
fn say(m: Say) -> Line {
    let mut l = Line::new();
    let _ = ferros_lang::s(m, &mut l);
    l
}

/// A fleet or identity message (fgtw's, shared with Photon) in the person's language, as a line.
fn fleet(m: FleetMsg) -> Line {
    let mut l = Line::new();
    let _ = ferros_lang::fleet(m, &mut l);
    l
}

/// `t` cut to at most `n` bytes at a character's edge: the display reads every text as UTF-8 and drops one cut inside a character (a translation is two bytes a letter in places).
fn fit(t: &str, n: usize) -> &str {
    let mut k = t.len().min(n);
    // WHY: an op's field is fixed and `t` is a translation or a name of any length; cutting inside a character makes the whole text invalid UTF-8, which the display drops. PROOF: index 0 is always a boundary, so the loop ends.
    while !t.is_char_boundary(k) {
        k -= 1;
    }
    &t[..k]
}

const S_DISPLAY: u64 = 1;
const S_TOUCH: u64 = 2;
const S_SETTINGS: u64 = 3;
const S_STORE: u64 = 4;
/// The identity service (payloads/fgtw): the Fleet page asks it the fleet's state and members, and starts this device's departure.
const S_FGTW: u64 = 5;
/// The vault scope `kists.`: the person's kists and their answers (ferros_kist), read for the kist circles and the settings, written with the person's answers.
const S_KIST_LIST: u64 = 6;
/// Init's `launch` endpoint: a kist circle tapped asks init to launch it, and a kist's card stops it (the map holds none of a kist's rights).
const S_LAUNCH: u64 = 7;
/// The stower's `kists` endpoint (payloads/kists): the Deck page stows, updates and unstows through it, and reads the pandok (the directory) and the jobs under way.
const S_STOWER: u64 = 8;
/// The NFC driver (payloads/nfc): its TAG (op 9) held while the NFC page adds a tag (attest with a tag, AUTH.md; owner, 2026-11-11: "ideally something in settings to add a tag").
const S_NFC: u64 = 9;
/// The torch (payloads/torch, docs/TORCH.md): its send right, which the kernel hands whoever it hands Settings, as the slot after the last (init's grants page is full); the quick row's torch circle calls it. An older kernel leaves the slot empty, a call on it fails, and the circle is drawn dimmed. 9 until init granted use nfc before it (2026-11-11), 10 until it granted use wlan before it (2026-11-18, `wifi::S_WLAN`; an init from before leaves 11 empty, and the torch circle is dimmed until init is stored too).
const S_TORCH: u64 = 11;

/// The NFC page's "add a tag", as the main loop sets it: 0 not adding, else which add this is (counted from 1), so a tag answered for an add that has since ended is never kept.
/// `tag_add_thread` holds the NFC driver's TAG while it is set and hands the tag it is answered with to the identity service (fgtw op 42: this device's wrap, SYS_UNLOCK op 7, and the person's list, AUTH.md "A tag is the person's"), then writes the outcome to TAG_DONE: the add's count << 3, then 1 kept, 2 kept already, 3 not kept, 4 kept here with the person's list to follow (before the fleet's first answer).
/// The main loop reads TAG_DONE each pass (a word, no call), as it reads the GPS copy.
static TAG_ADD: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static TAG_DONE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// One row of the NFC page (fgtw op 43): a tag of the person's list (`mine`) or a wrap of this device's own from before the list, its name (the person's: the same on every device; this device's: the start of its id here), when it was kept, and whether this device opens to it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct TagRow {
    mine: bool,
    name: [u8; 8],
    added: i64,
    opens: bool,
}

/// The NFC page's reads and forgets, counted: `tag_list_thread` asks the identity service (fgtw ops 43 and 44) on a thread of its own, so the main loop never waits on it.
static TAG_ASK: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// A forget the page asked for, taken by `tag_list_thread` before it reads the list again: (kind, name) as op 44 takes them.
static TAG_FORGET: ferros_heap::SpinLock<Option<(u8, [u8; 8])>> = ferros_heap::SpinLock::new(None);
/// The rows as `tag_list_thread` last read them: whether the person's list could be read, and the rows.
/// TAG_LISTED moves after each read.
static TAG_ROWS: ferros_heap::SpinLock<(bool, Vec<TagRow>)> = ferros_heap::SpinLock::new((false, Vec::new()));
static TAG_LISTED: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// The page's list read again, after the forget `f` when there is one (`tag_list_thread`).
fn tag_ask(f: Option<(u8, [u8; 8])>) {
    use core::sync::atomic::Ordering;
    if f.is_some() {
        *TAG_FORGET.lock() = f;
    }
    let w = TAG_ASK.fetch_add(1, Ordering::AcqRel) + 1;
    ferros_sys::wake(&TAG_ASK, w);
}

/// The NFC page's list (fgtw op 43, a page of rows at a time until every row is in) and its forgets (op 44), asleep on TAG_ASK between asks.
/// A call fgtw does not answer leaves the rows as they were.
extern "C" fn tag_list_thread(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let svc = cap(grants, S_FGTW);
    let mut done = 0u64;
    let mut r: Vec<u8> = Vec::new();
    r.resize(5 + (18 << 6), 0);
    loop {
        let v = TAG_ASK.load(Ordering::Acquire);
        if v == done {
            ferros_sys::wait_world(&TAG_ASK, v, 0);
            continue;
        }
        done = v;
        let forget = TAG_FORGET.lock().take();
        if let Some((kind, name)) = forget {
            let mut m = [0u8; 10];
            m[0] = 44;
            m[1] = kind;
            m[2..].copy_from_slice(&name);
            let mut a = [0u8; 1];
            if ferros_sys::call_live(svc, &m, &mut a) != 1 || a[0] != 0 {
                let mut l = Line::new();
                let _ = write!(l, "map: a kept tag not forgotten (fgtw op 44: A#{})\n", a[0]);
                console(grants, l.as_str().as_bytes());
            }
        }
        let (mut ready, mut rows) = (false, Vec::new());
        let mut whole = true;
        loop {
            let mut m = [43u8, 0, 0, 0, 0];
            m[1..].copy_from_slice(&(rows.len() as u32).to_le_bytes());
            let n = ferros_sys::call_live(svc, &m, &mut r);
            // WHY the checks: the length is fgtw's word, the rows sliced below by fixed offsets.
            if n == ferros_sys::ERR || n == ferros_sys::NOTHING || n < 5 || n as usize > r.len() {
                whole = false;
                break;
            }
            ready = r[0] != 0;
            let total = u32::from_le_bytes([r[1], r[2], r[3], r[4]]) as usize;
            let before = rows.len();
            for e in r[5..n as usize].chunks_exact(18) {
                let mut name = [0u8; 8];
                name.copy_from_slice(&e[1..9]);
                rows.push(TagRow { mine: e[0] == 0, name, added: i64::from_le_bytes(e[9..17].try_into().unwrap()), opens: e[17] != 0 });
            }
            if rows.len() >= total || rows.len() == before {
                break;
            }
        }
        if whole {
            *TAG_ROWS.lock() = (ready, rows);
            TAG_LISTED.fetch_add(1, Ordering::AcqRel);
        }
    }
}

/// The add's thread (a held call never waits on the main loop's thread): asleep on TAG_ADD while not adding; adding, the NFC driver's TAG held until a tag is read (the person's tap on the page is the consent, AUTH.md "An NFC tap is consent") or the call is let go (op 10: the page went, or the add was cancelled).
extern "C" fn tag_add_thread(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let (nfc, svc) = (cap(grants, S_NFC), cap(grants, S_FGTW));
    let mut absent = freq() >> 6;
    loop {
        let w = TAG_ADD.load(Ordering::Acquire);
        if w == 0 || TAG_DONE.load(Ordering::Acquire) >> 3 == w {
            ferros_sys::wait_world(&TAG_ADD, w, 0);
            continue;
        }
        let mut uid = [0u8; 10];
        match call(nfc, &[9], &mut uid) {
            // WHY the lengths: the reply's length is the driver's word; only an unlock tag's UID (7 or 10 bytes) is one.
            n @ (7 | 10) => {
                absent = freq() >> 6;
                // The add ended while the call was held: this tag is not kept.
                if TAG_ADD.load(Ordering::Acquire) != w {
                    uid.fill(0);
                    continue;
                }
                // Thru the identity service, on this thread (its pass may hold an exchange with fgtw.org: the main loop never waits on it).
                let mut m = [0u8; 11];
                m[0] = 42;
                m[1..1 + n as usize].copy_from_slice(&uid[..n as usize]);
                let mut a = [0u8; 1];
                let r = match (ferros_sys::call_live(svc, &m[..1 + n as usize], &mut a), a[0]) {
                    (1, 0) => 1,
                    (1, 1) => 4,
                    (1, 2) => 2,
                    _ => 3,
                };
                uid.fill(0);
                m.fill(0);
                TAG_DONE.store(w << 3 | r, Ordering::Release);
                // The list read again for the page.
                tag_ask(None);
            }
            // No driver behind the slot (NFC switched off and its driver gone, or an init without the slot): asked again after a doubling wait, as `fgtw_poller` does for a service not up, while the add stands.
            ferros_sys::ERR => {
                sleep_until(now() + absent);
                if absent < freq() {
                    absent <<= 1;
                }
            }
            // Let go (op 10): the loop looks at TAG_ADD again.
            _ => {}
        }
    }
}

/// And an icon handed to the display (`send_icons`): its decoded document (A#262_311 bytes), the section parsed from it and its texels, each about 256 KiB, one icon at a time (the Pro, b1063: with a 1 MiB heap the map panicked on a 256 KiB allocation at its first icon).
/// Since 2026-11-20 not a static in the image (which a flat image carries whole: the map's grew past the 3 MiB a value holds) but the zeroed tail the kernel maps after .bss for an image whose heap grows (`entry!(…, grows HEAP_CEILING)`): its first 4 MiB (the kernel's HEAP_START).
/// Since docs/NO-CEILINGS.md step 1 it grows past them (ferros_heap::ArcHeap, SYS_ARC), and since step 3 up to what the device holds (ferros_sys::HEAP_DEVICE): the 4 MiB the ceiling was until then held the deck to what it fit.
const HEAP_CEILING: usize = ferros_sys::HEAP_DEVICE;
/// The most of the deck document read (ferros_kept::deck): a place is under 200 bytes, so this holds hundreds.
const DECK_MAX: usize = 1 << 16;
/// The most of the stower's icon index read (ferros_kept::icon `INDEX`): an entry is under 100 bytes.
const ICONS_MAX: usize = 1 << 16;
/// Display ops for the icon cache (payloads/display, ferros_kept::icon `Cache`): whether it holds an icon built, by its `hp`; and a piece of an icon's texels.
const OP_ICON_HAVE: u8 = 78;
const OP_ICON_PUT: u8 = 79;
/// Display op 80 `windows as they stood [surface u8][generation u8]` (generation 0: none): said to a display that started again, and at the map's own start (WINDOWS.md "A display started again").
const OP_WINDOWS_STOOD: u8 = 80;
/// The texels in one `OP_ICON_PUT`: a call's message is at most 4 KiB, less the op, the icon and the offset.
const ICON_PIECE: usize = 4032;

/// The stower's icon index (`kists.icons`): each kist's icon by its thing; none when absent or not one this build reads (the circles then show no icon).
fn read_icons(grants: u64) -> Vec<(ferros_thing::Ht, ferros_thing::Hp)> {
    let mut b = alloc::vec![0u8; ICONS_MAX];
    match ferros_sys::store_read_at(cap(grants, S_KIST_LIST), ferros_kept::icon::INDEX, 0, &mut b) {
        ferros_sys::NOTHING | ferros_sys::ERR => Vec::new(),
        n if n as usize > ICONS_MAX => Vec::new(),
        n => ferros_kept::icon::read_index(&b[..n as usize]).unwrap_or_default(),
    }
}

/// A decoded icon from the vault (`kists.` at its `hp`, ferros_kept::icon): its texels, only when the value is that icon; None when absent or not one.
fn read_decoded(grants: u64, icon: &ferros_thing::Hp) -> Option<Vec<u8>> {
    let c = cap(grants, S_KIST_LIST);
    // Its length first (a get answers the whole length, whatever it copies), then the value read straight into one buffer of that size, a transfer at a time: no second buffer beside it.
    let mut probe = [0u8; 1];
    let total = ferros_sys::store_get_addr_at(c, icon.as_bytes(), 0, &mut probe)?;
    // WHY: the length is the vault's word for a value under this name; a decoded icon is A#262_311 bytes, so anything past 1 MiB is not one and is not read.
    if total > 1 << 20 {
        return None;
    }
    let mut doc = alloc::vec![0u8; total];
    let mut at = 0;
    while at < total {
        let end = (at + ferros_sys::STORE_MAX).min(total);
        if ferros_sys::store_get_addr_at(c, icon.as_bytes(), at, &mut doc[at..end])? != total {
            return None;
        }
        at = end;
    }
    ferros_kept::icon::read_decoded(&doc, icon)
}
#[global_allocator]
static ALLOC: ferros_heap::ArcHeap<ferros_heap::Kernel> = ferros_heap::ArcHeap::new(ferros_heap::Kernel);

/// One circle: its label, its weight of ring (0 none, 1 thin, 2 heavy — importance), whether it is lit (changed since last seen), its share of the map's area in thousandths, and its icon in the display server's bundle (tools/app-icons order).
struct Spec<'a> {
    label: &'a str,
    ring: u8,
    lit: u8,
    share: u32,
    icon: u8,
}

/// The one built-in circle: the system's own, the device's settings. It never lights (lit means a person sent you something).
const CIRCLES: [Spec<'static>; 1] = [Spec { label: "settings", ring: 1, lit: 0, share: 250, icon: 7 }];
// The deck holds settings and a kist circle for every kist the person stowed (KISTS.md), as many as there are: no count is fixed (owner, 2026-12-03, founding rule 3; the Pro had 16 kists and the map held 16 circles with settings, so the newest, Cal, had no circle, silently).
/// The display's scene names a circle by a byte, G#FF none (ops 17, 57, 77, 87 and 90; payloads/display `SCENE`, 256 circles): the display's ceiling, not the map's, said on the console when the deck passes it (`send_scene`), and a circle past it is never sent under another's byte.
const SCENE_MOST: usize = (1 << 8) - 1;

/// Circle `i`'s byte in the display's scene ops: G#FF (none) past what a byte names (`SCENE_MOST`), never another circle's.
fn scene_byte(i: usize) -> u8 {
    // WHY: `i as u8` past 254 wraps onto another circle (or G#FF, none), and the display would move, glow or picture that circle instead.
    if i < SCENE_MOST { i as u8 } else { 0xFF }
}

/// A kernel list of whole records of `rec` bytes read whole (ferros_sys::not_started `list` and `live`, each answering how many there are and writing as many whole ones as fit): first with room for `guess`, then again with room for the count answered while it is more.
/// The bytes, cut to the records; None when refused.
fn read_whole(rec: usize, guess: usize, mut read: impl FnMut(&mut [u8]) -> Option<usize>) -> Option<Vec<u8>> {
    let mut buf = alloc::vec![0u8; rec * guess];
    loop {
        let n = read(&mut buf)?;
        // WHY the test: the count is the kernel's, of a list that may be longer than the guess or have grown since the last read; records past the room are not written, so it is read again with room for all of them.
        if n * rec <= buf.len() {
            buf.truncate(n * rec);
            return Some(buf);
        }
        buf = alloc::vec![0u8; rec * n];
    }
}
/// A kist circle's share of the map's area until it is sized by hand (thousandths, as `Spec::share`).
const KIST_SHARE: u32 = 125;

/// The map's total circle area, as four circles of radius 110 world units: each circle gets its share of it, so area is time.
const BASE_RADIUS: i64 = 110;

// Colours, as the display server takes them (G#00RRGGBB): the map's own greys, white for what is current.
// The colours are the theme's (ferros_sys::theme, device preference 5), read as each frame is built.
fn white() -> u32 {
    ferros_sys::theme::current().text
}
fn grey() -> u32 {
    ferros_sys::theme::current().text2
}
fn dim() -> u32 {
    ferros_sys::theme::current().text3
}
fn fill() -> u32 {
    ferros_sys::theme::current().plane
}

/// The controls (owner, 2026-11-08: "add in the fluor elements like sliders (for brightness) and buttons", then "radio buttons and checkboxes ... very against the switch design"): fluor's button and slider, a radio's ring and a checkbox's squircle, drawn by the display (ops 47-50, COMPOSITOR.md "Controls").
/// A button's colours by theme are the device theme's own (ferros_sys::theme `Theme::button`: fill, held, light edge, shadow edge), which fluor's ferros host gives every kist too.
/// The Fleet page's Add on a selected device: VSF RGB primary green (0, 1, 0), its held fill and its edge darker greens, the label black (owner, 2026-11-10: "a distinct green add").
const GREEN: u32 = 0x00FF00;
const GREEN_HELD: u32 = 0x00A000;
const GREEN_EDGE: u32 = 0x006000;
/// The radio's and the checkbox's look, one of three for the owner to pick from (2026-11-08): 0 a pixel's stroke and the fill alike in the theme's mark colour (white in the default theme, owner 2026-11-08: "no amber"); 1 that hairline round a fill of the theme's text colour, the checkbox ticked in the ground's; 2 fluor's stroke (a 32nd of the label's size, plus a pixel) in the secondary text colour, filled with the theme's lit colour and ticked.
const MARK_LOOK: u8 = 0;
/// The development look's orange (G#RRGGBB, VSF RGB codes at gamma 2): full red, green at half its light, no blue; the hairlines' on development builds and the Developer page's "release look" row while it is off.
const DEV_ORANGE: u32 = 0xFF_B4_00;
/// The circles' hairline colour, as the display draws the app circle's (display `hairline`): on release, grey (equal codes) at half the photopic light of the theme's ring (VSF RGB's weights on its codes, squared); on development builds, VSF RGB orange, full red and green at half its light.
fn hairline() -> u32 {
    if DEV_LOOK && LOOK.load(Ordering::Relaxed) {
        return DEV_ORANGE;
    }
    let ring = ferros_sys::theme::current().ring;
    let lin = |sh: u32| {
        let c = (ring >> sh & 0xFF) as f32 * (1. / 255.);
        c * c
    };
    let light = 0.2584 * lin(16) + 0.6346 * lin(8) + 0.1070 * lin(0);
    let code = (libm::sqrtf(light * 0.5) * 255.) as u32;
    code << 16 | code << 8 | code
}
/// A mark's stroke width (Q8 pixels) and colours (stroke, fill, ink unused here, tick) and whether a checked box carries its tick, for the label size `px`, by `MARK_LOOK`; filled with `accent`, the page family's hue (look.rs; owner, 2026-11-28: "straight grey is difficult to read"), never white.
fn mark_look(px: i64, accent: u32) -> (i64, [u32; 4], bool) {
    // The stroke the buttons carry (an em over 32, plus a pixel: fluor's widgets), never under 2 pixels (owner, 2026-11-09: "2px ... min, follow the same button stroke so if they get big we want to have more than 2px"; a pixel's stroke was too thin and its anti-aliasing jittered).
    let sw = (((px >> 5) + 1).max(2)) << 8;
    match MARK_LOOK {
        0 => (sw, [ferros_sys::theme::current().mark, accent, 0, fill()], false),
        1 => (sw, [hairline(), accent, 0, fill()], true),
        _ => (sw, [grey(), accent, 0, fill()], true),
    }
}

/// Movement under this many panel pixels is a finger resting, not a drag: a tap may wobble this much.
const SLOP: i64 = 24;
/// A puck drag's phases on display op 90 (ferros_puck::call's `DRAG_DOWN`, `DRAG_MOVE`, `DRAG_UP`): where the finger landed, where it is each frame it moves, where it lifted.
const PUCK_DRAG_DOWN: u8 = 0;
const PUCK_DRAG_MOVE: u8 = 1;
const PUCK_DRAG_UP: u8 = 2;
/// The touch taken away from the puck with no lift (ferros_puck `call::DRAG_CANCEL`), a finger landed and not yet moved (`DRAG_LANDED`), and the display's answer when the circle's puck hears presses (`HEARS_PRESSES`).
const PUCK_DRAG_CANCEL: u8 = 3;
const PUCK_DRAG_LANDED: u8 = 4;
const PUCK_HEARS_PRESSES: u8 = 2;
/// The helm's swipe inward acts past this fraction of the screen's harmonic span (a sixth: 248 px on the 8a's 1080x2400, 309 on the Pro's 1344x2992), and only mostly inward; a finger that stays within the roll's fraction (a twelfth) and never swiped lifts as a tap (owner, 2026-11-12, on the 8a).
const HELM_SWIPE: f64 = 6.;
const HELM_ROLL: f64 = 12.;
/// One, in the rotation's Q14.
const ONE: i64 = 1 << 14;

/// The rate of every motion after a finger lifts or a tap: the halving's, ln 2 a display frame (owner, 2026-11-05: halve what is left each frame), as a critically damped spring (owner, 2026-11-06: "just needs some ease").
const SPRING: f64 = core::f64::consts::LN_2;

/// The tuned frame in panel frames, 60 over the panel's rate (f64 bits; `frame`): every motion's rate was tuned at 60 shows a second, so at 120 each panel frame is half a tuned frame and the same curve is sampled twice as often (owner, 2026-12-03: stepping the tuned physics every second panel frame drew every frame twice, "I go to settings and I get 60").
static FRAME: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0x3FF0_0000_0000_0000);
/// Since the trail was last said (`Map::trail_say`): the calls telling the display a circle moved (op 17, `send_move_fine`) and the timer ticks they took, the ticks inside `push_apart` (those calls among them), and the ticks inside `draw`.
static MOVE_CALLS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static MOVE_TICKS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static PUSH_TICKS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// Of those calls, the ones that waited a millisecond or more: how many, their time together, and the longest.
static SLOW_CALLS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static SLOW_TICKS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static SLOW_MOST: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static DRAW_TICKS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// A panel frame in the timer's ticks, as bits: what a speed taken from the touch reports' times is turned into pixels a shown frame by (gesture.rs `Speed::get`). Set with `FRAME`, before any touch is read.
static FRAME_TICKS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
fn frame_ticks() -> f64 {
    f64::from_bits(FRAME_TICKS.load(core::sync::atomic::Ordering::Relaxed))
}
/// The tuned frame in panel frames (`FRAME`).
fn frame() -> f64 {
    f64::from_bits(FRAME.load(core::sync::atomic::Ordering::Relaxed))
}

/// A packed circle this little past another or a wall (pixels) touches it: the pack's own sixteenth (`jam`), finer than the eye tells from touching.
const TOUCH: f64 = 1. / ((1 << 4) as f64);

/// A critically damped spring to 0, `t` display frames after it started at offset `x0` with speed `v0` (a frame): its offset and speed then. x(t) = (x₀ + (v₀ + ωx₀)t)·e^(−ωt): it leaves at v₀ (from rest, easing in) and comes to 0 with every derivative going to 0, passing it at most once.
fn spring(x0: f64, v0: f64, t: i32) -> (f64, f64) {
    spring_at(x0, v0, t, SPRING * frame())
}

/// The angle from the turn `to` to the turn `from` (each (cos, sin) in Q14), the short way round, in radians.
fn turn_between(to: deck::Turn, from: deck::Turn) -> f64 {
    let (tc, ts, fc, fs) = (to.c as f64, to.s as f64, from.c as f64, from.s as f64);
    libm::atan2(tc * fs - ts * fc, tc * fc + ts * fs)
}

/// The friction on a fling, the plane's pan and a page's scroll alike: true, the owner's pixel a frame per frame that fades out as the fling stops (f = −v/√(1 + v²): 1 at any real speed, so the same reach, v²/2, and easing to nothing at the stop, the algebraic sigmoid, so the stop has no kink); false, the pixel a frame per frame exactly (owner, 2026-11-05), which stops dead (owner, 2026-11-06: "let's try b, but I'ma think we'll go for a at the end"; tried, b was "too slippery" — its friction fades with the speed, so the last pixels creep on — "let's go with a").
const FRICTION_FADES: bool = false;

/// One display frame of a fling at speed `v` (pixels a frame, signed): how far it goes and its speed after. Fading, the frame integrated in sixteen steps; at rest once under a sixteenth of a pixel a frame, when all it has left to go is under a sixteenth of a pixel.
fn coast(v: f64) -> (f64, f64) {
    if FRICTION_FADES {
        const SUB: i32 = 1 << 4;
        let dt = 1. / SUB as f64;
        let (mut v, mut d) = (v, 0.);
        for _ in 0..SUB {
            d += v * dt;
            v -= dt * v / libm::sqrt(1. + v * v);
        }
        (d, if v.abs() < 1. / 16. { 0. } else { v })
    } else {
        // The tuned friction is a pixel a frame each frame; in panel frames it is a tuned frame squared of that (`frame`), and the fling is at rest once the next frame would turn it round.
        let f = frame() * frame();
        (v, if v.abs() <= f { 0. } else { v - f * v.signum() })
    }
}

/// A camera flight in progress (`Map::fly`): where each part of the camera stood from the target when it began, in the space it looks even in — the world offset (×256) of the point under the spiral's pivot (`camera::Spiral`: the centre is it plus the pivot's term, nought from rest), the zoom's natural logarithm against the target's, the turn's angle from the target's in radians, and the fade between the plane and the open page (COMPOSITOR.md "The flight, prerendered") against where it goes — each part's speed then (a display frame), the spiral's pivot term, the fade's end, and the frames since.
#[derive(Clone, Copy)]
struct Flight {
    off: [f64; 5],
    vel: [f64; 5],
    spiral: camera::Spiral,
    fade_to: f64,
    t: i32,
}

/// A kist's launch flight (COMPOSITOR.md "The flight on the plane"; owner, 2026-11-28: "when I click on Photon, there's almost a 1 second lag until I get any visual indication of anything ... it's like it's skipping the zoom/rotate to place"): the kist launched, the camera flies from the deck as it stood (`from`) to its circle filling the glass (`to`, `Map::launch_cam`) while the kist loads, and its window wins the glass the moment it shows.
/// `back` once it turns round to the deck (the kist did not start or stopped before its window, or Deck was pressed with no window yet); `t` the tap's counter time, for the console's timings.
#[derive(Clone, Copy)]
struct Launching {
    capsule: [u8; 32],
    from: Cam,
    to: Cam,
    back: bool,
    t: u64,
}

/// The deck's circles on their way to a pack into the screen, or back or forward to a step of the deck's undo (`Map::pack_deck`, undo.rs), a shown frame a step (`Map::step_travel`).
/// On the glass each circle rides the settings strip's spring (`spring`: the halving's rate, ln 2 a shown frame, eased from the speed it had) from where it shows to where it lands, while the camera flies to the camera it lands under on the same spring, so its size eases at the same rate; its world place each frame is whatever the camera then shows at its glass place.
/// Should another flight or a pan take the camera, the rest of the way is in the world, from where each stands at the speed it has.
struct Travel {
    /// The circles travelling, the first `n` of the deck (each list below holds `n`).
    n: usize,
    /// Where each lands, world ×256 on whole world units (the display's scene holds whole units), and the camera it lands under.
    land: Vec<(i64, i64)>,
    cam: Cam,
    /// Where each lands on the glass under `cam` (pixels from the panel's centre); its offset from there when the travel began and its speed then (a shown frame), in glass pixels while `glass`, in world ×256 after.
    to: Vec<(f64, f64)>,
    off: Vec<(f64, f64)>,
    vel: Vec<(f64, f64)>,
    t: i32,
    glass: bool,
    /// Each circle's radius (world units) and own turn where it lands; its offset from there when the travel began (the radius in world units, the turn in radians) and its speed then (a shown frame), on the same spring as its place. A pack keeps every radius and turn (offsets nought, so they stand still); an undo brings back a size and a turn too.
    size: Vec<(i64, deck::Turn)>,
    size_off: Vec<(f64, f64)>,
    size_vel: Vec<(f64, f64)>,
    /// Where they go, for the console (development builds): "packed", "back where they stood", "where they went again".
    what: &'static str,
    /// Measuring (development builds, `step_travel`): the most and the sum of how far off its spring's place a circle was shown, as sent and as a whole world unit would have shown it, and how many places were summed.
    trace: [f64; 5],
}

/// The whole number at or under `v`, in one instruction (`fcvtms`: convert, rounding toward minus infinity). `libm::floor` is a call into a software routine, found in the map's machine code on 2026-12-14 (owner: "you don't know how the ASM got affected"), on the path every circle takes every frame of a travel.
/// A value past an i64 comes back as the nearest end, as the instruction gives it; the places, offsets and zooms floored here are far inside.
#[cfg(target_arch = "aarch64")]
#[inline(always)]
fn floor_i64(v: f64) -> i64 {
    // SAFETY: the intrinsic is one scalar instruction of the base floating point set, which this target has (aarch64-unknown-none, hard float, as every payload); it reads `v` and nothing else, no memory.
    unsafe { core::arch::aarch64::vcvtmd_s64_f64(v) }
}

/// The WebAssembly build's twin: `f64.floor` then the saturating convert, two instructions and the same answers (past an i64 the nearest end).
#[cfg(target_arch = "wasm32")]
#[inline(always)]
fn floor_i64(v: f64) -> i64 {
    libm::floor(v) as i64
}

/// A circle's radius in world units: area = share x the map's total, so r = 110 x sqrt(4 x share). Integer square root, no floats.
fn radius_of(share: u32) -> i64 {
    isqrt(BASE_RADIUS * BASE_RADIUS * 4 * share as i64 / 1000)
}

fn isqrt(v: i64) -> i64 {
    if v <= 0 {
        return 0;
    }
    let mut x = v;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + v / x) / 2;
    }
    x
}

/// A small, fixed-seed generator: the same seed places the same circles in the same places on every boot, which is what "nothing ever moves" asks of a layout that is not yet stored.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// Uniform in [-span, span).
    fn signed(&mut self, span: i64) -> i64 {
        ((self.next() >> 33) as i64 % (2 * span.max(1))) - span
    }
}

/// A circle's seeded size and own turn, for one no place is kept for (owner, 2026-12-19: "seed the position, rotation and size of every deck item and do a plus or minus 50% ish so we get a fairly organic deck when we launch"): by what the circle is, so the same thing is the same size at the same turn on every start and on every device.
/// The size as 1024ths of the radius it would have had, from a half to one and a half; the turn within an eighth of a turn either way of upright (half a right angle: a face still reads), (cos, sin) in Q14.
fn seeded(id: &CircleId) -> (i64, deck::Turn) {
    let word = match id {
        CircleId::Settings => 0x7365_7474_696E_6773,
        CircleId::Kist(t) | CircleId::Puck(t) | CircleId::Contact(t) => u64::from_le_bytes(core::array::from_fn(|i| t.as_bytes()[i])),
    };
    // Never zero: the generator stays at zero from zero.
    let mut rng = Rng(word | 1);
    rng.next();
    let size = (1 << 9) + (rng.next() >> 33) as i64 % (1 << 10);
    let a = rng.signed(1 << 16) as f64 * (core::f64::consts::FRAC_PI_4 / (1u64 << 16) as f64);
    (size, deck::Turn { c: libm::round(libm::cos(a) * ONE as f64) as i64, s: libm::round(libm::sin(a) * ONE as f64) as i64 })
}

/// The device at the centre; then the rest one at a time, in table order (biggest first), each at the first random spot that keeps clear of every circle already placed by at least the larger of the two radii again: more air is better, and no two ever overlap.
fn place(rs: &[i64], xs: &mut [i64], ys: &mut [i64]) {
    let mut rng = Rng(0x6D61_7020_6C69_6665);
    for i in 1..rs.len() {
        let mut spread = rs[i] + rs[0];
        loop {
            let (x, y) = (rng.signed(spread), rng.signed(spread * 8 / 5));
            let clear = (0..i).all(|j| {
                let gap = rs[i] + rs[j] + rs[i].max(rs[j]);
                let (dx, dy) = (x - xs[j], y - ys[j]);
                dx * dx + dy * dy >= gap * gap
            });
            if clear {
                xs[i] = x;
                ys[i] = y;
                break;
            }
            // Widen the search slowly, so the circles stay as close as the air allows rather than scattering.
            spread += 4;
        }
    }
}

/// The longest device name the Fleet page keeps: two voca words (fgtw::pair::device_name_default) are at most 36 bytes.
const NAME_BYTES: usize = 1 << 6;

/// One of the person's people as the map shows them: their handle proof, the name the person gave them, and on a kist's card whether the kist has them picked.
#[derive(Clone)]
struct Person {
    hp: [u8; 32],
    name: Vec<u8>,
    picked: bool,
}

/// The person's people as the map knows them (docs/FACETS.md "People"): the People page (fgtw op 36, a page at a time: how the last add ended, then each person's handle proof and the name the person gave them), or one kist's card (op 37: all or chosen, and each person picked or not). Never a handle: the identity service has none.
/// As many as the person has (docs/NO-CEILINGS.md step 7, U3): until then the first 32 (`PEOPLE_MAX`), the rest never shown.
#[derive(Clone)]
struct People {
    /// The People page: how the last add ended (payloads/fgtw facets.rs `add`). A card: whether the kist knows all of them.
    state: u8,
    all: bool,
    rows: Vec<Person>,
    /// The kist a card's copy is of (developer, option); zeros for the People page's.
    kist: [u8; 64],
}

impl People {
    const fn new() -> Self {
        People { state: 0, all: true, rows: Vec::new(), kist: [0; 64] }
    }

    /// Every person, a page at a time: op 36 (`card` None) or op 37 with the kist's developer and option, from where the last page ended until the service has said them all. None when the service did not answer (not running, or a service from before the paged ops; the caller keeps what it had).
    /// WHY the checks: the counts and lengths are another process's words; a row that would run past what the reply holds ends that page, and a page of none ends the reading.
    fn fetch(svc: u64, card: Option<&[u8; 64]>) -> Option<People> {
        let mut p = People::new();
        let mut q = [0u8; 69];
        q[0] = if card.is_some() { 37 } else { 36 };
        let at_skip = if let Some(k) = card {
            q[1..65].copy_from_slice(k);
            p.kist.copy_from_slice(k);
            65
        } else {
            1
        };
        let mut r = [0u8; PEOPLE_PAGE];
        loop {
            q[at_skip..at_skip + 4].copy_from_slice(&(p.rows.len() as u32).to_le_bytes());
            let k = ferros_sys::call_live(svc, &q[..at_skip + 4], &mut r);
            if k == ferros_sys::ERR || (k as usize) < 7 {
                return None;
            }
            let got = (k as usize).min(r.len());
            if card.is_some() {
                p.all = r[0] != 0;
            } else {
                p.state = r[0];
            }
            let total = u32::from_le_bytes([r[1], r[2], r[3], r[4]]) as usize;
            let rows = u16::from_le_bytes([r[5], r[6]]) as usize;
            let head = 32 + card.is_some() as usize;
            let mut at = 7;
            let before = p.rows.len();
            for _ in 0..rows {
                if at + head + 1 > got {
                    break;
                }
                let len = r[at + head] as usize;
                if at + head + 1 + len > got {
                    break;
                }
                let mut hp = [0u8; 32];
                hp.copy_from_slice(&r[at..at + 32]);
                p.rows.push(Person { hp, name: r[at + head + 1..at + head + 1 + len].to_vec(), picked: card.is_some() && r[at + 32] != 0 });
                at += head + 1 + len;
            }
            if p.rows.len() >= total || p.rows.len() == before {
                return Some(p);
            }
        }
    }

    /// How many.
    fn n(&self) -> usize {
        self.rows.len()
    }

    /// Person `i`'s name, or "no name".
    fn shown(&self, i: usize) -> &str {
        match core::str::from_utf8(&self.rows[i].name) {
            Ok(s) if !s.is_empty() => s,
            _ => tr(Msg::NoName),
        }
    }
}

/// A paged People reply's buffer (fgtw facets.rs `PEOPLE_PAGE`): a page, the rest asked for from where it ended.
const PEOPLE_PAGE: usize = 1 << 12;

/// The People page's people as `fgtw_poller` last read them, and a kist's card's as `people_thread` last read them: each behind a lock, taken whole by a clone (lists of any length, where the copies of fixed tables under a sequence count served until docs/NO-CEILINGS.md step 7).
static PEOPLE_NOW: ferros_heap::SpinLock<People> = ferros_heap::SpinLock::new(People::new());
static CARD_PEOPLE: ferros_heap::SpinLock<People> = ferros_heap::SpinLock::new(People::new());

/// The People page's people now.
fn people_now() -> People {
    PEOPLE_NOW.lock().clone()
}

/// One request for the identity service from the People page or a card (ops 15 [2], 26, 28, 29, and 27 to read a card), made on `people_thread` so the main loop never waits on the service: the bytes, and a count the main loop moves on with each new one.
static PEOPLE_ASK: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static mut PEOPLE_REQ: [u8; 128] = [0; 128];
static mut PEOPLE_REQ_N: usize = 0;

/// Hand a request to `people_thread`.
fn people_ask(m: &[u8]) {
    use core::sync::atomic::Ordering;
    unsafe {
        (&mut *(&raw mut PEOPLE_REQ))[..m.len()].copy_from_slice(m);
        PEOPLE_REQ_N = m.len();
    }
    let w = PEOPLE_ASK.fetch_add(1, Ordering::AcqRel) + 1;
    ferros_sys::wake(&PEOPLE_ASK, w);
}

/// The People page's and the cards' requests, on a thread of their own (a call waits as long as the identity service's pass): asleep on PEOPLE_ASK between requests. A request that names a kist (27 to 29) is followed by that kist's people read again (op 27) and published for its card; the People page follows the service's doorbell (`fgtw_poller`).
extern "C" fn people_thread(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let svc = cap(grants, S_FGTW);
    let mut done = 0u64;
    let mut r = [0u8; 4];
    loop {
        let v = PEOPLE_ASK.load(Ordering::Acquire);
        if v == done {
            ferros_sys::wait_world(&PEOPLE_ASK, v, 0);
            continue;
        }
        // The one slot (`PEOPLE_REQ`) holds the newest request only: a count that moved by more than one since this thread last took it means requests were written over before they were sent (this thread was in a call the identity service had not answered).
        // Said, nothing changed: a measurement (2026-12-10, a tap on a WiFi network's Connect and no passphrase screen).
        if v - done > 1 {
            let mut l = Line::new();
            let _ = write!(l, "map: A#{} people request(s) to the identity service written over before being sent\n", v - done - 1);
            console(grants, l.as_str().as_bytes());
        }
        done = v;
        let mut m = [0u8; 128];
        let n = unsafe { PEOPLE_REQ_N };
        m[..n].copy_from_slice(unsafe { &(&*(&raw const PEOPLE_REQ))[..n] });
        if m[0] != 27 {
            let t0 = now();
            let took = ferros_sys::call_live(svc, &m[..n], &mut r);
            let ticks = now() - t0;
            if took == ferros_sys::ERR {
                console(grants, b"map: the identity service did not take a people request\n");
            }
            // A call that waited 2^-3 s or more (the identity service takes its calls between its pass's steps, and a step that waits on fgtw.org holds them all): said with its op and its time, so a healthy device stays quiet.
            if ticks >= freq() >> 3 {
                let mut l = Line::new();
                let _ = write!(l, "map: a people request (op A#{}) waited A#{} ms for the identity service\n", m[0], ticks * 1000 / freq());
                console(grants, l.as_str().as_bytes());
            }
        }
        if (27..=29).contains(&m[0]) && n >= 65 {
            let mut k = [0u8; 64];
            k.copy_from_slice(&m[1..65]);
            let p = People::fetch(svc, Some(&k)).unwrap_or_else(|| {
                let mut p = People::new();
                p.kist = k;
                p
            });
            *CARD_PEOPLE.lock() = p;
        }
    }
}

/// The card's people as `people_thread` last published them.
fn card_people() -> People {
    CARD_PEOPLE.lock().clone()
}

/// The identity service as the map knows it (payloads/fgtw ops 1, 6, 9, 13 and 17), read by `fgtw_poller` each time the service's doorbell (op 21) rings, never on a timer; the main loop takes a copy (`fleet_take`). The page's own state (`confirm`, `leave_result`, `sent`, `left`) is the main loop's and survives each copy.
#[derive(Clone, Copy)]
struct Fleet {
    /// None until the service answered at all (it starts only once a person has attested).
    state: Option<u8>,
    /// The person's identity space (fgtw op 17): this device's deck sync, and whether the first pull from their fleet is done. None until the service answered it.
    deck: Option<(bool, bool)>,
    /// The space's generation (op 17): a new one means the circles are read again.
    space_gen: Option<u32>,
    /// This device's departure asked for and not yet showing as under way (the second tap on remove, before the service says leaving): the page says so at once.
    sent: bool,
    /// A sibling's departure approved here and gone from the service since: its name, said on the page until the next tap.
    left: [u8; NAME_BYTES],
    left_n: usize,
    words: [u8; 64],
    words_n: usize,
    keys: [[u8; 8]; 16],
    me: [bool; 16],
    /// Each member heard on this network (fgtw op 6, flag bit 1).
    heard: [bool; 16],
    /// Each member revoked (fgtw op 6, flag bit 2: the chain has it locked out), and whether this device holds the fleet key (bit 3 on its own row): the Security page's rows (fgtw::security).
    revoked: [bool; 16],
    holds_key: bool,
    /// The Security page's line from the identity service (fgtw op 41, payloads/fgtw security.rs): the phase (0 none, 2 running, 3 done, 4 failed), ahau_core::approve's kind, the device's first 8 bytes.
    sec: (u8, u8, [u8; 8]),
    /// Each member's two-word device name (fgtw op 6's names), `names_n` bytes of it; 0 when the service gave none, and the row shows the key prefix instead.
    names: [[u8; NAME_BYTES]; 16],
    names_n: [u8; 16],
    n: usize,
    /// The remove row's first tap: what goes with the device is shown, and the next tap on it starts the departure.
    confirm: bool,
    /// What the last departure request answered (fgtw `leave`: 0 started, 1 not a member, 2 a bad intent, 3 the request did not build).
    leave_result: Option<u8>,
    /// Adding a device (fgtw op 9, payloads/fgtw addview.rs): the flow's phase (0 closed, 1 open, 2 adding, 3 a device selected and Yes waiting, 4 handing over the key, 5 added, 6 failed or refused), the devices asking to join (the key's first 8 bytes, flags: bit 0 its beacon heard, bit 1 its request heard on this network, bit 2 the one being added, bit 3 offered as a pick now, bit 4 another identity's; its name), the service's note, and the device being added by name.
    add: u8,
    cand_key: [[u8; 8]; 8],
    cand_flags: [u8; 8],
    cand_name: [[u8; NAME_BYTES]; 8],
    cand_name_n: [u8; 8],
    cands: usize,
    add_note: [u8; 64],
    add_note_n: usize,
    /// The device selected (phase 3): its name and its masked words, the same it shows.
    sel_name: [u8; NAME_BYTES],
    sel_name_n: usize,
    sel_words: [u8; 512],
    sel_words_n: usize,
    /// The device being added (phases 2 and 4): its name.
    adding_name: [u8; NAME_BYTES],
    adding_name_n: usize,
    /// A sibling's departure waiting for approval here (fgtw op 13): its intent and how the approval stands (0 waiting, 1 approving, 2 approved, 3 failed), and its name.
    depart: Option<(u8, u8)>,
    depart_name: [u8; NAME_BYTES],
    depart_name_n: usize,
    /// This device's own departure denied (fgtw op 13 [2]): the name of the device that denied it.
    denied_by: [u8; NAME_BYTES],
    denied_by_n: usize,
}

impl Fleet {
    const fn new() -> Self {
        Fleet { state: None, words: [0; 64], words_n: 0, keys: [[0; 8]; 16], me: [false; 16], heard: [false; 16], revoked: [false; 16], holds_key: false, sec: (0, 0, [0; 8]), names: [[0; NAME_BYTES]; 16], names_n: [0; 16], n: 0, confirm: false, leave_result: None, add: 0, cand_key: [[0; 8]; 8], cand_flags: [0; 8], cand_name: [[0; NAME_BYTES]; 8], cand_name_n: [0; 8], cands: 0, add_note: [0; 64], add_note_n: 0, sel_name: [0; NAME_BYTES], sel_name_n: 0, sel_words: [0; 512], sel_words_n: 0, adding_name: [0; NAME_BYTES], adding_name_n: 0, depart: None, depart_name: [0; NAME_BYTES], depart_name_n: 0, denied_by: [0; NAME_BYTES], denied_by_n: 0, deck: None, space_gen: None, sent: false, left: [0; NAME_BYTES], left_n: 0 }
    }

    /// A fresh copy from `fgtw_poller` taken in, the page's own state kept: the remove row's arming, the last request's answer, a departure sent and not yet under way, and a departure approved here that has now gone (said as left).
    fn take(&mut self, s: Fleet) {
        let (confirm, leave_result, sent, mut left, mut left_n) = (self.confirm, self.leave_result, self.sent, self.left, self.left_n);
        // Gone after this device approved it (1 approving, 2 approved): it left. Gone after a deny (4) is no departure.
        if let (Some((_, 1 | 2)), None) = (self.depart, s.depart) {
            left = self.depart_name;
            left_n = self.depart_name_n;
        }
        // A decision made here (1 approving, 4 denying) stands over a copy read before the service took it (still 0, waiting).
        let decided = self.depart.filter(|d| d.1 == 1 || d.1 == 4);
        *self = s;
        if let (Some(d), Some((_, 0))) = (decided, s.depart) {
            self.depart = Some(d);
        }
        self.confirm = confirm;
        self.leave_result = leave_result;
        self.sent = sent && s.state != Some(8);
        self.left = left;
        self.left_n = left_n;
    }

    /// The service's state and words (`[state][siblings heard][words]`), then its members (`[count][count × (8 key bytes, flags)]`). CALL_LIVE: a service that is not running answers at once instead of holding the page.
    fn poll(&mut self, svc: u64) {
        let mut r = [0u8; 80];
        let n = ferros_sys::call_live(svc, &[1], &mut r);
        if n == ferros_sys::ERR || n < 2 {
            self.state = None;
            return;
        }
        self.state = Some(r[0]);
        let w = (n as usize - 2).min(self.words.len());
        self.words[..w].copy_from_slice(&r[2..2 + w]);
        self.words_n = w;

        let mut s = [0u8; 8];
        let ok = ferros_sys::call_live(svc, &[17], &mut s) == 8;
        self.deck = ok.then(|| (s[4] == 1, s[5] == 1));
        self.space_gen = ok.then(|| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
        let mut m = [0u8; 1 + 16 * 9 + 16 * (1 + NAME_BYTES)];
        let k = ferros_sys::call_live(svc, &[6], &mut m);
        if k != ferros_sys::ERR && k >= 1 {
            // WHY: the count is the service's word; the rows read are those that both fit the reply and the table. The length is the reply as the service sent it, counted only as far as the buffer took it.
            let got = (k as usize).min(m.len());
            let cnt = (m[0] as usize).min(16).min((got - 1) / 9);
            for i in 0..cnt {
                self.keys[i].copy_from_slice(&m[1 + i * 9..9 + i * 9]);
                self.me[i] = m[9 + i * 9] & 1 == 1;
                self.heard[i] = m[9 + i * 9] & 2 == 2;
                self.revoked[i] = m[9 + i * 9] & 4 == 4;
                self.names_n[i] = 0;
            }
            // The names after the rows (`[length][UTF-8]` each, in row order). WHY the checks: the lengths are another process's words; a name that would run past what the reply holds or what a slot keeps ends the reading, and the rows from there show their key prefix.
            let mut at = 1 + cnt * 9;
            for i in 0..cnt {
                if at >= got {
                    break;
                }
                let len = m[at] as usize;
                if len > NAME_BYTES || at + 1 + len > got {
                    break;
                }
                self.names[i][..len].copy_from_slice(&m[at + 1..at + 1 + len]);
                self.names_n[i] = len as u8;
                at += 1 + len;
            }
            self.n = cnt;
            self.holds_key = (0..cnt).any(|i| self.me[i] && m[9 + i * 9] & 8 == 8);
        }
        // The Security page's line (op 41).
        let mut q = [0u8; 10];
        self.sec = if ferros_sys::call_live(svc, &[41], &mut q) == 10 { (q[0], q[1], [q[2], q[3], q[4], q[5], q[6], q[7], q[8], q[9]]) } else { (0, 0, [0; 8]) };
        self.poll_add(svc);
        // The person's people (op 36, every page), for the People page.
        if let Some(p) = People::fetch(svc, None) {
            *PEOPLE_NOW.lock() = p;
        }
    }

    /// The add flow and a departure waiting (fgtw ops 9 and 13). WHY the checks: the counts and lengths are another process's words; a row or a name that would run past what the reply holds or a slot keeps ends the reading there.
    fn poll_add(&mut self, svc: u64) {
        let mut a = [0u8; 2 + 8 * (8 + 2 + NAME_BYTES) + 1 + 255 + 1 + NAME_BYTES + 2 + 512 + 1 + NAME_BYTES];
        let k = ferros_sys::call_live(svc, &[9], &mut a);
        self.cands = 0;
        self.add_note_n = 0;
        if k != ferros_sys::ERR && k >= 2 {
            let got = (k as usize).min(a.len());
            self.add = a[0];
            let mut at = 2;
            for i in 0..(a[1] as usize).min(8) {
                if at + 10 > got {
                    break;
                }
                let len = a[at + 9] as usize;
                if len > NAME_BYTES || at + 10 + len > got {
                    break;
                }
                self.cand_key[i].copy_from_slice(&a[at..at + 8]);
                self.cand_flags[i] = a[at + 8];
                self.cand_name[i][..len].copy_from_slice(&a[at + 10..at + 10 + len]);
                self.cand_name_n[i] = len as u8;
                self.cands = i + 1;
                at += 10 + len;
            }
            if at < got {
                let len = (a[at] as usize).min(self.add_note.len());
                if at + 1 + len <= got {
                    self.add_note[..len].copy_from_slice(&a[at + 1..at + 1 + len]);
                    self.add_note_n = len;
                }
                at += 1 + a[at] as usize;
            }
            // The selected device's name and words (fgtw op 9, addview.rs `reply`), as far as the reply and the fields hold them.
            self.sel_name_n = 0;
            self.sel_words_n = 0;
            if at < got {
                let len = a[at] as usize;
                if at + 1 + len <= got && len <= NAME_BYTES {
                    self.sel_name[..len].copy_from_slice(&a[at + 1..at + 1 + len]);
                    self.sel_name_n = len;
                }
                at += 1 + len;
            }
            if at + 2 <= got {
                let len = u16::from_le_bytes([a[at], a[at + 1]]) as usize;
                if at + 2 + len <= got && len <= self.sel_words.len() {
                    self.sel_words[..len].copy_from_slice(&a[at + 2..at + 2 + len]);
                    self.sel_words_n = len;
                }
                at += 2 + len;
            }
            // The device being added (addview.rs `reply`, last), as far as the reply and the field hold it.
            self.adding_name_n = 0;
            if at < got {
                let len = a[at] as usize;
                if at + 1 + len <= got && len <= NAME_BYTES {
                    self.adding_name[..len].copy_from_slice(&a[at + 1..at + 1 + len]);
                    self.adding_name_n = len;
                }
            }
        } else {
            self.add = 0;
        }
        let mut d = [0u8; 4 + NAME_BYTES];
        let k = ferros_sys::call_live(svc, &[13], &mut d);
        self.depart = None;
        self.denied_by_n = 0;
        // WHY the mins: the name's length is the service's word; what is copied is what both the reply and the field hold.
        if k != ferros_sys::ERR && k >= 4 && (d[0] == 1 || d[0] == 2) {
            let len = (d[3] as usize).min(NAME_BYTES).min(k as usize - 4);
            if d[0] == 1 {
                self.depart_name[..len].copy_from_slice(&d[4..4 + len]);
                self.depart_name_n = len;
                self.depart = Some((d[1], d[2]));
            } else {
                self.denied_by[..len].copy_from_slice(&d[4..4 + len]);
                self.denied_by_n = len;
            }
        }
    }

    /// An op to the identity service (8 open or close, 10 pick, 12 confirm, 14 approve or deny, 15 the keyboard for words, 18 deck sync). The page's view comes back by the doorbell.
    fn add_op(&mut self, svc: u64, msg: &[u8]) {
        let mut r = [0u8; 8];
        let _ = ferros_sys::call_live(svc, msg, &mut r);
    }

}

/// A line of text being written, for tatau's formatters.
struct Line {
    b: [u8; 1 << 8],
    n: usize,
}
impl Line {
    fn new() -> Line {
        Line { b: [0; 1 << 8], n: 0 }
    }
    fn s(&mut self, t: &str) -> &mut Line {
        let _ = self.write_str(t);
        self
    }
    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
}
impl Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        // Cut at a character's edge (`fit`): a line cut inside one would read back as nothing at all.
        let b = fit(s, self.b.len() - self.n).as_bytes();
        self.b[self.n..self.n + b.len()].copy_from_slice(b);
        self.n += b.len();
        Ok(())
    }
}

/// The ops of one frame, sent to the display server as one batch (op 15): one call per frame however much is on it.
/// It grows as a frame needs (founding rule 3; until 2026-11-24 it was 4 KiB and an op past that was dropped without a word), and the display takes it at its length (its `Room`s).
struct Batch {
    b: Vec<u8>,
    /// Added to every drawing op's y while a scroll band is open (`scroll_band`): the page's own coordinates, the scroll kept out of the ops so a scrolled page sends the same bytes frame after frame and the display draws only the rows coming into view (2026-12-05, GPU-COMPOSE.md 6.14).
    dy: i64,
    /// A scroll band is open (`scroll_band` to the next `band`).
    scrolled: bool,
}
impl Batch {
    fn new() -> Batch {
        let mut b = Vec::with_capacity(1 << 12);
        b.push(15);
        Batch { b, dy: 0, scrolled: false }
    }
    fn op(&mut self, bytes: &[u8]) {
        // An op's length is the batch's u16 (an op is at most a line of text and its fields, hundreds of bytes).
        self.b.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
        self.b.extend_from_slice(bytes);
    }
    /// Text with its baseline at y; align 0 left, 1 centred on x, 2 right edge at x.
    fn text(&mut self, x: i64, y: i64, px: u16, colour: u32, align: u8, t: &str) {
        let mut m = [0u8; 1 << 8];
        m[0] = 2;
        let y = y + self.dy;
        // Signed, as the display reads them (a page sliding off the left edge has its text at negative x); the clamp is the field's own range.
        m[1..3].copy_from_slice(&(x.clamp(-32768, 32767) as i16).to_le_bytes());
        m[3..5].copy_from_slice(&(y.clamp(-32768, 32767) as i16).to_le_bytes());
        m[5..7].copy_from_slice(&px.to_le_bytes());
        m[7..11].copy_from_slice(&colour.to_le_bytes());
        m[11] = align;
        let t = fit(t, m.len() - 12).as_bytes();
        let k = t.len();
        m[12..12 + k].copy_from_slice(&t[..k]);
        self.op(&m[..12 + k]);
    }
    /// Text centred on (x, y) and turned about that centre by (c, s) in Q14, at opacity `alpha` (255 opaque): op 19, the titles turning in.
    fn turned(&mut self, x: i64, y: i64, px: u16, colour: u32, alpha: u8, c: i16, s: i16, t: &str) {
        let mut m = [0u8; 1 << 8];
        m[0] = 19;
        let y = y + self.dy;
        // Signed, as the display reads them; the clamps are the fields' own ranges (a title riding off the screen can have its centre past the edge).
        m[1..3].copy_from_slice(&(x.clamp(-32768, 32767) as i16).to_le_bytes());
        m[3..5].copy_from_slice(&(y.clamp(-32768, 32767) as i16).to_le_bytes());
        m[5..7].copy_from_slice(&px.to_le_bytes());
        m[7..11].copy_from_slice(&colour.to_le_bytes());
        m[11] = alpha;
        m[12..14].copy_from_slice(&c.to_le_bytes());
        m[14..16].copy_from_slice(&s.to_le_bytes());
        let t = fit(t, m.len() - 16).as_bytes();
        let k = t.len();
        m[16..16 + k].copy_from_slice(&t[..k]);
        self.op(&m[..16 + k]);
    }
    /// The open circle, landed, as an app's region (display op 18, in place of `begin`): its centre, radius and ground; what follows is its page, in front of a clean window the display makes once.
    fn region(&mut self, x: i64, y: i64, r: i64, ground: u32) {
        let mut m = [0u8; 11];
        m[0] = 18;
        // The clamps are the fields' own ranges, as for every op the display reads (the circle is the screen's, well inside them).
        m[1..3].copy_from_slice(&(x.clamp(-32768, 32767) as i16).to_le_bytes());
        m[3..5].copy_from_slice(&(y.clamp(-32768, 32767) as i16).to_le_bytes());
        m[5..7].copy_from_slice(&(r.clamp(0, 65535) as u16).to_le_bytes());
        m[7..11].copy_from_slice(&ground.to_le_bytes());
        self.op(&m);
    }
    /// The rows the page ops after this are drawn in (display op 20): the open page's band under its titles, so the list scrolled up goes under the title band and is never drawn thru it (owner, 2026-11-28).
    fn band(&mut self, y0: i64, y1: i64) {
        self.dy = 0;
        self.scrolled = false;
        let mut m = [0u8; 5];
        m[0] = 20;
        // The clamps are the fields' own ranges, as for every op the display reads.
        m[1..3].copy_from_slice(&(y0.clamp(-32768, 32767) as i16).to_le_bytes());
        m[3..5].copy_from_slice(&(y1.clamp(-32768, 32767) as i16).to_le_bytes());
        self.op(&m);
    }
    /// A scroll band (display op 93, 2026-12-05, GPU-COMPOSE.md 6.14): the rows `y0` to `y1` the ops after it are drawn in, as op 20, and the page's scroll `s` kept out of them: each op after it carries its y plus `s mod 2^14` (`dy`), the display drawing at that less the same, so a page scrolled by a finger sends the same ops frame after frame and the display keeps them drawn, only the rows coming into view drawn anew. Mod 2^14 so a long page's coordinates stay inside the ops' 16-bit fields (a jump of the base redraws the band once). Closed by the next `band`.
    fn scroll_band(&mut self, y0: i64, y1: i64, s: i64) {
        let rel = s.rem_euclid(1 << 14);
        let mut m = [0u8; 9];
        m[0] = 93;
        // The clamps are the fields' own ranges, as for every op the display reads.
        m[1..3].copy_from_slice(&(y0.clamp(-32768, 32767) as i16).to_le_bytes());
        m[3..5].copy_from_slice(&(y1.clamp(-32768, 32767) as i16).to_le_bytes());
        m[5..9].copy_from_slice(&(rel as i32).to_le_bytes());
        self.op(&m);
        self.dy = rel;
        self.scrolled = true;
    }
    /// The ferros logo (display op 91), upright, in a circle of radius `r` at (x, y): the page picker's head (owner, 2026-11-28: "at the top of the settings trunk/root/menu, whatever, just put the ferros logo up top, no words").
    fn logo(&mut self, x: i64, y: i64, r: i64) {
        let mut m = [0u8; 7];
        m[0] = 91;
        let y = y + self.dy;
        m[1..3].copy_from_slice(&(x.clamp(-32768, 32767) as i16).to_le_bytes());
        m[3..5].copy_from_slice(&(y.clamp(-32768, 32767) as i16).to_le_bytes());
        m[5..7].copy_from_slice(&(r.clamp(0, 65535) as u16).to_le_bytes());
        self.op(&m);
    }
    /// A face as a ferros_puck list (display op 92, 2026-11-29): the Sound page's kist dials (ferros_faces::rotary, the pucks' gauge), in a circle of radius `r` at (x, y).
    fn dial(&mut self, x: i64, y: i64, r: i64, list: &[u8]) {
        let mut m = Vec::with_capacity(7 + list.len());
        m.push(92);
        let y = y + self.dy;
        // The clamps are the fields' own ranges, as for every op the display reads.
        m.extend_from_slice(&(x.clamp(-32768, 32767) as i16).to_le_bytes());
        m.extend_from_slice(&(y.clamp(-32768, 32767) as i16).to_le_bytes());
        m.extend_from_slice(&(r.clamp(0, 65535) as u16).to_le_bytes());
        m.extend_from_slice(list);
        self.op(&m);
    }
    /// A picture the display holds under `name` (display op 98, device.rs): `cols` by `rows` texels with its top left at (x, y), one texel a panel pixel.
    fn picture(&mut self, x: i64, y: i64, cols: u32, rows: u32, name: &[u8; 32]) {
        let mut m = [0u8; 45];
        m[0] = device::OP_PICTURE;
        let y = y + self.dy;
        // The clamps are the fields' own ranges, as for every op the display reads (a page sliding off an edge has its picture's corner past it).
        m[1..3].copy_from_slice(&(x.clamp(-32768, 32767) as i16).to_le_bytes());
        m[3..5].copy_from_slice(&(y.clamp(-32768, 32767) as i16).to_le_bytes());
        m[5..9].copy_from_slice(&cols.to_le_bytes());
        m[9..13].copy_from_slice(&rows.to_le_bytes());
        m[13..45].copy_from_slice(name);
        self.op(&m);
    }
    /// An orb the display holds a square of under `token` (display op 106, keymark.rs): a circle `d` pixels across centred (cx, cy), composed by the GPU from the square where it lies.
    fn orb(&mut self, cx: i64, cy: i64, d: u32, token: u32) {
        let mut m = [0u8; 11];
        m[0] = 106;
        let cy = cy + self.dy;
        // The clamps are the fields' own ranges, as for every op the display reads.
        m[1..3].copy_from_slice(&(cx.clamp(-32768, 32767) as i16).to_le_bytes());
        m[3..5].copy_from_slice(&(cy.clamp(-32768, 32767) as i16).to_le_bytes());
        m[5..7].copy_from_slice(&(d.min(65535) as u16).to_le_bytes());
        m[7..11].copy_from_slice(&token.to_le_bytes());
        self.op(&m);
    }
    fn disc(&mut self, x: i64, y: i64, r: i64, colour: u32) {
        let mut m = [0u8; 11];
        m[0] = 16;
        let y = y + self.dy;
        m[1..3].copy_from_slice(&(x.clamp(-32768, 32767) as i16).to_le_bytes());
        m[3..5].copy_from_slice(&(y.clamp(-32768, 32767) as i16).to_le_bytes());
        m[5..7].copy_from_slice(&(r.clamp(0, 65535) as u16).to_le_bytes());
        m[7..11].copy_from_slice(&colour.to_le_bytes());
        self.op(&m);
    }
    /// fluor's button (display op 47): its label at `px` in `ink` centred on (cx, cy), in front of a pill `w` wide (wider for a long label) and `h` high, filled `fill` inside its two-tone edge (`tl` on the top-left side of the anti-diagonal, `br` on the other).
    #[allow(clippy::too_many_arguments)]
    fn button(&mut self, cx: i64, cy: i64, w: i64, h: i64, px: i64, look: [u32; 4], t: &str) {
        let mut m = [0u8; 1 << 8];
        m[0] = 47;
        let cy = cy + self.dy;
        // The clamps are the fields' own ranges, as for every op the display reads (a page sliding off an edge has its buttons past it).
        m[1..3].copy_from_slice(&(cx.clamp(-32768, 32767) as i16).to_le_bytes());
        m[3..5].copy_from_slice(&(cy.clamp(-32768, 32767) as i16).to_le_bytes());
        m[5..7].copy_from_slice(&(w.clamp(0, 65535) as u16).to_le_bytes());
        m[7..9].copy_from_slice(&(h.clamp(0, 65535) as u16).to_le_bytes());
        m[9..11].copy_from_slice(&(px.clamp(0, 65535) as u16).to_le_bytes());
        for (k, c) in look.iter().enumerate() {
            m[11 + 4 * k..15 + 4 * k].copy_from_slice(&c.to_le_bytes());
        }
        let t = fit(t, m.len() - 27).as_bytes();
        let k = t.len();
        m[27..27 + k].copy_from_slice(&t[..k]);
        self.op(&m[..27 + k]);
    }
    /// fluor's slider (display op 48): the track from x0 to x1 at y, `tr` its half-thickness and `kr` the knob's radius (Q8 pixels), the knob at `t` of the way (0 to 1), `left` up to it, `right` past it.
    #[allow(clippy::too_many_arguments)]
    fn slider(&mut self, x0: i64, x1: i64, y: i64, tr: i64, kr: i64, t: f64, left: u32, right: u32, knob: u32) {
        let mut m = [0u8; 25];
        m[0] = 48;
        let y = y + self.dy;
        for (k, &v) in [x0, x1, y].iter().enumerate() {
            m[1 + 2 * k..3 + 2 * k].copy_from_slice(&(v.clamp(-32768, 32767) as i16).to_le_bytes());
        }
        m[7..9].copy_from_slice(&(tr.clamp(0, 65535) as u16).to_le_bytes());
        m[9..11].copy_from_slice(&(kr.clamp(0, 65535) as u16).to_le_bytes());
        // The knob's place in 65535ths; the slider keeps t within 0 to 1, and the cast saturates.
        m[11..13].copy_from_slice(&(libm::round(t * 65535.) as u16).to_le_bytes());
        for (k, c) in [left, right, knob].iter().enumerate() {
            m[13 + 4 * k..17 + 4 * k].copy_from_slice(&c.to_le_bytes());
        }
        self.op(&m);
    }
    /// A radio button (display op 49) or a checkbox (op 50) and its label, centred together on (cx, cy): the mark `mark` pixels across, its stroke `sw` wide (Q8 pixels), `state` bit 0 chosen or checked (bit 1 with it: the checkbox's tick); colours stroke, fill, the label's ink, the tick.
    #[allow(clippy::too_many_arguments)]
    fn mark(&mut self, op: u8, cx: i64, cy: i64, px: i64, mark: i64, sw: i64, state: u8, colours: [u32; 4], t: &str) {
        let mut m = [0u8; 1 << 8];
        m[0] = op;
        let cy = cy + self.dy;
        m[1..3].copy_from_slice(&(cx.clamp(-32768, 32767) as i16).to_le_bytes());
        m[3..5].copy_from_slice(&(cy.clamp(-32768, 32767) as i16).to_le_bytes());
        m[5..7].copy_from_slice(&(px.clamp(0, 65535) as u16).to_le_bytes());
        m[7..9].copy_from_slice(&(mark.clamp(0, 65535) as u16).to_le_bytes());
        m[9..11].copy_from_slice(&(sw.clamp(0, 65535) as u16).to_le_bytes());
        m[11] = state;
        for (k, c) in colours.iter().enumerate() {
            m[12 + 4 * k..16 + 4 * k].copy_from_slice(&c.to_le_bytes());
        }
        let t = fit(t, m.len() - 28).as_bytes();
        let k = t.len();
        m[28..28 + k].copy_from_slice(&t[..k]);
        self.op(&m[..28 + k]);
    }
    fn send(&self, display: u64) {
        let mut r = [0u8; 4];
        call(display, &self.b, &mut r);
    }
}

/// What a row of the permission card does when tapped (`Card`).
#[derive(Clone, Copy, PartialEq)]
enum CardRow {
    /// The switch of the kist's want at this index of its list.
    Want(u8),
    /// "May ask me again".
    Again,
    Ok,
}

/// A kist's question on the glass (docs/KISTS.md "Asking at use": "The question is the kist's own permission card"; docs/WINDOWS.md "The card"): the kist's permission card drawn over its window in the display's card layer, the right asked now first.
struct Card {
    /// The kist: its capsule as it asked, and its identity, by which it is found again in the list.
    capsule: [u8; 32],
    developer: [u8; 32],
    option: [u8; 32],
    /// The right asked now.
    right: u8,
    /// The window it is over, as the display names one.
    surface: u8,
    generation: u8,
    /// Its number to the display, which says it back when the card is on the glass or taken down.
    serial: u32,
    /// The switches as they stand on the card, a bit a want of the kist's list: on where the person granted it before, off otherwise, then as they turn them.
    on: u64,
    again: bool,
    /// The card's disc on the glass, and its rows (top, bottom, what) as last drawn.
    cx: i64,
    cy: i64,
    r: i64,
    rows: Vec<(i64, i64, CardRow)>,
    /// On the glass (the display's `EV_CARD_SHOWN`).
    shown: bool,
    /// A touch may act on it: false until it is on the glass and every finger that was down then has lifted, so a touch begun before the card showed does nothing on it.
    armed: bool,
}

/// An open page's frames while something moves (`Map::draw`): [frames, build ticks, call ticks, worst build, worst call].
static mut PAGE_FRAMES: [u64; 5] = [0; 5];

/// FERROS_MAP_START=crowd's extra circles (`Map::crowd`): x, y, r in world units, and how many.
static mut CROWD: ([i64; 256], [i64; 256], [i64; 256], usize) = ([0; 256], [0; 256], [0; 256], 0);

/// The camera: the centre in world units ×256, the zoom in panel pixels per world unit, 16.16, and the turn as a unit vector (cos, sin) in Q14 — world to screen is that rotation, then the zoom. A vector rather than an angle: a twist composes by one complex multiply and nothing needs a sine.
#[derive(Clone, Copy, PartialEq)]
struct Cam {
    x: i64,
    y: i64,
    z: i64,
    c: i64,
    s: i64,
}
/// What the open settings were when the fingers' reference was taken (gesture.rs `Hold`): the centroid's travel so far this touch, the strip's offset, the content row under the centroid and the centroid's own row on the glass, and the UI scale (64ths of an octave).
#[derive(Clone, Copy)]
struct Grip {
    drift: (f64, f64),
    dx: i64,
    row: f64,
    y: f64,
    scale: f32,
}

/// The open settings as what the fingers move (gesture.rs `Content`; docs/SHELL.md "Fingers and the content").
/// One finger: the strip or the scroll by its travel, a pixel a pixel, or a slider's knob under it.
/// Two or more: the same by their centroid's travel, and the UI scale by their spread (owner, 2026-11-05: "makes it so you can easily scale any app any time"), the row under the centroid kept under it as the page grows.
impl gesture::Content for Map {
    fn anchor(&mut self, at: &gesture::Pose) {
        let (_, top, _) = self.bands();
        self.grip = Grip { drift: self.drift, dx: self.page_dx, row: gesture::row_under(self.vscroll() as f64, top as f64, at.y), y: at.y, scale: self.scale_live.unwrap_or(ferros_sys::ui_scale() as f32) };
    }
    fn follow(&mut self, m: &gesture::Move) -> bool {
        self.drift = (self.grip.drift.0 + m.dx, self.grip.drift.1 + m.dy);
        // Inside the slop nothing follows, and the reference goes with the fingers: the page starts from where they are when one leaves the slop, with no step of the slop's width (until 2026-12-12 the page was set from the landing, 24 pixels at once as the finger crossed).
        if !self.dragging {
            return true;
        }
        if self.swipe == 0 {
            // Locked across or up and down by the centroid's first travel past the slop since the touch began: one finger's own travel from its landing, as before; a pinch whose centroid stays put locks neither.
            let (dx, dy) = self.drift;
            if dx * dx + dy * dy > (SLOP * SLOP) as f64 {
                self.swipe = if dx.abs() >= dy.abs() { 1 } else { 2 };
                // Across, from a slider: the drag is the slider's (3), not the strip's; up and down still scrolls the page.
                if self.swipe == 1 && m.n == 1 && matches!(self.row_at(self.land.0, self.land.1), Some(Choice::Scale | Choice::Typed(_) | Choice::TestLevel | Choice::BuzzWave | Choice::ChargeCap | Choice::ClassLevel(_) | Choice::KistLevel(_))) {
                    self.swipe = 3;
                }
                return true;
            }
        }
        if self.swipe == 3 {
            // The slider held since the lock (a scale change lays the page out again, and its row may move from under where the finger landed): its knob under the one finger; more fingers leave it where it is.
            if m.n == 1 {
                if let Some(what) = self.slide.map(|s| s.0).or(self.row_at(self.land.0, self.land.1)) {
                    self.slide_to(what, libm::round(m.x) as i64);
                }
            }
            return false;
        }
        let mut short = false;
        if m.n >= 2 {
            // The UI scale follows the spread, 64ths of an octave by log₂ of how far the fingers have opened since the reference, shown live and kept when they lift.
            let want = self.grip.scale + 64. * libm::log2f(m.ratio as f32);
            // WHY the bounds: the preference's own range, half to twice (the kernel refuses anything past it; SCALE_REACH).
            let s = want.clamp(-64., 64.);
            short |= s != want;
            self.scale_live = Some(s);
        }
        if self.swipe == 1 {
            self.page_dx = self.grip.dx + libm::round(m.dx) as i64;
            while self.page_dx > self.w / 2 {
                self.page = self.wrap(self.page as isize - 1);
                self.page_dx -= self.w;
                self.grip.dx -= self.w;
                self.scroll = 0;
            }
            while self.page_dx < -self.w / 2 {
                self.page = self.wrap(self.page as isize + 1);
                self.page_dx += self.w;
                self.grip.dx += self.w;
                self.scroll = 0;
            }
        } else if self.swipe == 2 || m.n >= 2 {
            // Up and down: the content row that was under the centroid at the reference is under it now, grown by the scale's change since (none with one finger: the scroll is the finger's travel exactly).
            // A pinch that has locked no way keeps that row where the centroid was.
            let (_, top, _) = self.bands();
            let grown = libm::exp2(((self.scale_live.unwrap_or(ferros_sys::ui_scale() as f32) - self.grip.scale) / 64.) as f64);
            let y = if self.swipe == 2 { m.y } else { self.grip.y };
            let want = libm::round(gesture::scroll_for(self.grip.row, grown, top as f64, y)) as i64;
            // WHY the bounds: a page scrolls only as far as it is longer than its band; past either end there is nothing to show.
            let v = want.clamp(0, self.vscroll_max());
            // Stopped at an end, the reference is taken again there, so a turn back moves the page at once (until 2026-12-12 the finger first had to come back all the way it had gone past the end).
            short |= v != want;
            self.set_vscroll(v);
        }
        short
    }
}

/// The zoom's one fixed point: on release the world is rescaled so the camera's zoom is exactly this (one world unit = one pixel) and every position and radius absorbs the factor — the integers never walk toward an extreme (owner, 2026-10-23: "rescale upon release so we never accidentally hit infinities"). The limits are all relative (`Map::zoom_limits`, `Map::radius_limits`).
const Z_ONE: i64 = 1 << 16;
/// The circles together may not shrink below this fraction of the screen's area (1/256), nor the smallest circle grow past the screen; the largest and smallest circle may not differ by more than this in area (256×: 16× in radius).
const AREA_FRACTION: i64 = 256;
const RADIUS_RATIO: i64 = 16;

impl Cam {
    /// A panel offset from the centre, in pixels, to world units ×256: the rotation undone, then the zoom.
    fn delta(&self, dx: i64, dy: i64) -> (i64, i64) {
        (((self.c * dx + self.s * dy) << 10) / self.z, ((self.c * dy - self.s * dx) << 10) / self.z)
    }
    /// A panel pixel to world units ×256.
    fn world(&self, w: i64, h: i64, sx: i64, sy: i64) -> (i64, i64) {
        let (dx, dy) = self.delta(sx - w / 2, sy - h / 2);
        (self.x + dx, self.y + dy)
    }
    /// A world point (×256) to its panel pixel: `world` undone.
    fn screen(&self, w: i64, h: i64, wx: i64, wy: i64) -> (i64, i64) {
        let (dx, dy) = (wx - self.x, wy - self.y);
        (w / 2 + (((self.c * dx - self.s * dy) / ONE * self.z) >> 24), h / 2 + (((self.s * dx + self.c * dy) / ONE * self.z) >> 24))
    }
    /// A world vector (×256) on the glass: pixels, the turn and the zoom alone (`screen`'s linear part, unrounded).
    fn glass_dir(&self, dx: f64, dy: f64) -> (f64, f64) {
        let k = self.z as f64 / ((1u64 << 24) as f64 * ONE as f64);
        let (c, s) = (self.c as f64, self.s as f64);
        ((c * dx - s * dy) * k, (s * dx + c * dy) * k)
    }
    /// A world point (×256, any sub-unit bits) on the glass: pixels from the panel's centre, unrounded (`screen` in f64).
    fn glass(&self, wx: f64, wy: f64) -> (f64, f64) {
        self.glass_dir(wx - self.x as f64, wy - self.y as f64)
    }
    /// `glass_dir` undone: the world vector (×256) a glass vector shows.
    fn unglass_dir(&self, gx: f64, gy: f64) -> (f64, f64) {
        let (c, s) = (self.c as f64, self.s as f64);
        let k = (1u64 << 24) as f64 * ONE as f64 / (self.z as f64 * (c * c + s * s));
        ((c * gx + s * gy) * k, (c * gy - s * gx) * k)
    }
    /// `glass` undone: the world point (×256) under a glass offset from the panel's centre.
    fn unglass(&self, gx: f64, gy: f64) -> (f64, f64) {
        let (dx, dy) = self.unglass_dir(gx, gy);
        (self.x as f64 + dx, self.y as f64 + dy)
    }
    fn op(&self, keep: bool) -> [u8; 18] {
        let mut m = [0u8; 18];
        m[0] = 14;
        m[1..5].copy_from_slice(&(self.x as i32).to_le_bytes());
        m[5..9].copy_from_slice(&(self.y as i32).to_le_bytes());
        m[9..13].copy_from_slice(&(self.z as u32).to_le_bytes());
        m[13] = keep as u8;
        m[14..16].copy_from_slice(&(self.c as i16).to_le_bytes());
        m[16..18].copy_from_slice(&(self.s as i16).to_le_bytes());
        m
    }
}

/// What the screen is showing: the plane, or one circle arrived at, its page open.
#[derive(Clone, Copy, PartialEq)]
enum View {
    Map,
    Open(usize),
}

/// The unstow sheet (docs/KISTS.md "The unstow sheet"; owner, 2026-11-12: "upon kist removal, I suspect it may be good to ask if the user wants to clear data? and if so, what categories?", then "Please." to the design): each kind of thing a kist leaves, kept or cleared, and where it goes from. Its defaults are the design's: what it kept for itself cleared (useless without it, and the bulk), what it made for you kept (yours), your answers kept (a stow again asks nothing), its notes always cleared, from all your devices.
#[derive(Clone, Copy)]
struct Sheet {
    capsule: [u8; 32],
    keep_data: bool,
    keep_made: bool,
    keep_answers: bool,
    here_only: bool,
}

/// The sheet's rows a tap turns over (`Choice::UnstowKeep`).
const SHEET_DATA: u8 = 0;
const SHEET_MADE: u8 = 1;
const SHEET_ANSWERS: u8 = 2;

/// What a kist made for the person: its items in the hold (docs/STORE.md). The hold is not built yet, so nothing is; the sheet shows its row only when this says there is something, kept by default (they are the person's; a stow again, or another kist, finds them).
fn hold_items(_developer: &[u8; 32], _option: &[u8; 32]) -> u64 {
    0
}

/// What a tap on the settings does: each row's own, kept with its rectangle as the last frame laid it out.
#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Base(u8),
    /// The units page: "follow my identity" for the number base turned over (kernel base.rs, as the language's).
    BaseFollow,
    /// A page's "follow my identity" row for the settings of its group that follow the person (`follow_group`; kernel follow.rs).
    FollowIdentity,
    Dither,
    /// The circles' edges, smooth or linear (PREF_EDGES).
    Edges,
    /// The circles' filter, linear or nearest (PREF_FILTER).
    Filter,
    /// The display's hit map in every fourth frame (Developer; display op 58).
    HitMap,
    /// The display's fade view (Developer; display op 101).
    FadeView,
    /// The display's frame counter in the console's USB circle (Developer; display op 72).
    FrameCounter,
    /// One of the panel's channels on or off (Developer; display op 63): 0 red, 1 green, 2 blue.
    Channel(u8),
    /// The release look until a reboot (Developer; display op 64).
    ReleaseLook,
    /// The Sound page's tests (devtest.rs): the speaker's buttons, held to play on their channels (ferros_sys audio LEFT | RIGHT); the level slider the speaker and the recording's playback share; the buzz's waveform slider and its button; the microphones' listen checkbox, the microphone a recording takes, and the record-then-play-back button.
    SpeakerHold(u8),
    TestLevel,
    BuzzWave,
    Buzz,
    MicListen,
    MicPick(u8),
    RecordPlay,
    /// The Sound page's level tree (sound.rs, 2026-11-29): a class's level under the volume (its slider, audio's class code); whether a class plays in silent or in do not disturb (the knob's slot, `control::SOUND_SILENT` or `SOUND_SLEEP`, and the class); the alert that follows the music; a kist's dial and its mute (by its place in `sound_nodes`).
    ClassLevel(u8),
    SoundRule(u8, u8),
    SoundFollow,
    KistLevel(u8),
    KistMute(u8),
    /// A sound row on the permissions page: the Sound page opened at that kist's dial (its place in the person's list).
    SoundAt(u8),
    /// One of the theme swatches.
    Theme(u8),
    /// The UI scale slider (preference 14), half to twice: the scale decided by x.
    Scale,
    /// A typed setting's slider (typed.rs, its index in `typed::ALL`; brightness one since 2026-11-12): its kept byte decided by x, live while the finger is on it and kept at the lift.
    Typed(u8),
    /// The battery's charge voltage cap (charge.rs): its mV decided by x, shown while the finger is on it and set (applied and kept by the kernel) at the lift or the tap.
    ChargeCap,
    /// The torch page's on and off: the torch lit at its level (and strobe, and timeout) or dark (the quick circle's tap until 2026-11-12; its tap opens this page now).
    TorchOn,
    /// A link's value knob set to one of its choices (its radio group): link, slot, value.
    KnobSet(u8, u8, u8),
    /// The light scope's channel (preference 7) set to one of its radio group, 0 off to 6.
    ScopeSet(u8),
    /// How coarse the place a puck keeps is (preference 10, ferros_sys `place`): the depth chosen, the GPS page's radio group.
    PlaceDepth(u8),
    /// The keyboard's layout (honeycomb::LAYOUTS: 0 Dvorak, 1 QWERTY).
    Layout(u8),
    /// The display's white (preference 11, ferros_sys `PREF_WHITE`): 0 absolute, 1 the room's white point, 2 its white point and brightness.
    White(u8),
    /// A helm choice (the Deck and Back page): the bit of PREF_HELM and whether it is set (ferros_sys `helm`).
    Helm(u8, bool),
    UnlockAtBoot,
    ProxWake,
    /// A setting's "require attest" guard (ahau_core::approve::guard; owner, 2026-11-24): on in one tap, off by an approve on the attest screen.
    Guard(u8),
    /// The Android page (docs/BOOT.md "Android only by the identity's choice"): start Android now, this once (two taps), Android off, and Android on (on again for a person who accepted before, or the disclaimer's agreement), an approve on the attest screen.
    #[cfg(not(ferros_production))]
    AndroidNow,
    #[cfg(not(ferros_production))]
    AndroidOff,
    #[cfg(not(ferros_production))]
    AndroidOn,
    #[cfg(not(ferros_production))]
    AndroidAgree,
    /// Android's recovery request on the Android page (docs/BOOT.md "Recovery requests from Android"): allow once (two taps; SYS_UNLOCK op 13 request 7), and no (request 8).
    #[cfg(not(ferros_production))]
    RecoveryAllow,
    #[cfg(not(ferros_production))]
    RecoveryRefuse,
    /// About's version line: twelve taps in a row and Developer is a page.
    Version,
    /// A neighbour page's title: one page that way.
    Page(i8),
    /// The People page (docs/FACETS.md "People"): the add-a-person sheet (the keyboard asks for their handle, then a name; fgtw op 15 [2]), and a person's remove in two taps (its row; op 26).
    PersonAdd,
    PersonRemove(u32),
    /// A kist's card, once it holds people: all of them (true) or the chosen (op 28), and a person picked or not (op 29); the kist by its place in the person's list.
    PeopleAll(u8, bool),
    PersonPick(u8, u32),
    /// The Fleet page's "unbind this device" (until 2026-11-24 "remove this device"): an approve on the attest screen, then the departure and the erase.
    FleetRemove,
    /// The Security page's rows (fgtw::security, shared with Photon): lock (no approve), revoke and reinstate a member by its row in the fleet list, shred and unbind (each an approve on the attest screen).
    SecLock,
    SecRevoke(u8),
    SecReinstate(u8),
    SecShred,
    SecUnbind,
    /// The Security page's "Allow unlocking" (docs/FLASHER.md "Updating while locked" (b)): the value asked for, an approve on the attest screen either way (ahau_core::approve::ALLOW_UNLOCK).
    AllowUnlocking(bool),
    /// The About page's system update (docs/FLASHER.md "Updating while locked" (a)): fetch the release (the stower's op 9), install the checked image (an approve on the attest screen, ahau_core::approve::UPDATE with its number), restart into the written one (SYS_UNLOCK op 28).
    UpdateFetch,
    UpdateInstall(u64),
    UpdateRestart,
    /// The Fleet page's add flow (fgtw::sponsor through payloads/fgtw ops 8-15): open it, pick a device heard nearby (its row), type the newcomer's words (on the attest screen's keyboard, ahau), confirm a nearby pick turned green, close it.
    FleetAdd,
    FleetPick(u8),
    FleetWords,
    FleetConfirm,
    FleetClose,
    /// A sibling's departure waiting here: Approve (fgtw op 14 [1]) or Deny ([0]).
    FleetApprove,
    FleetDeny,
    /// The Fleet page's "this device's deck": follows the person's fleet, or keeps its own (payloads/fgtw op 18; docs/IDENTITY-SPACE.md).
    DeckSync,
    /// The Security page's device remote control checkbox (the Fleet page's until 2026-12-29) (docs/FLEET-SESSION.md "Device remote control, the switch"): the value it would have after the tap. Either way is an approve on the attest screen.
    RemoteControl(bool),
    /// The Fleet page's "admit none" under the computers admitted to stow with no tap (docs/KISTS.md "A signed offer"): an approve on the attest screen (ahau_core::approve::HOST_OFF), which forgets them all.
    HostOff,
    /// A link on Connections: its own page (LINKS order).
    Link(u8),
    /// A radio's page: its switch, as its console circle's tap (preference 15).
    Switch(u8),
    /// A link's knob (docs/RADIO-CONTROLS.md): its link and slot in the control blocks (ferros_sys::control); a value knob goes round its choices, an action counts up.
    Knob(u8, u8),
    /// The clock's fixed offset (no zone), a quarter hour west (-1) or east (1).
    Zone(i8),
    /// The clock's zone (kernel zone.rs, docs/TIME.md): "follow my identity" turned over; the ruling choice automatic (true) or by hand; the picker opened, or one level back; a region in it (its index in the picker's regions); a zone (its index in the zones list); no zone, a fixed offset.
    ZoneFollow,
    ZoneAuto(bool),
    ZonePicker,
    ZoneBack,
    ZoneRegion(u16),
    ZoneCity(u16),
    ZoneNone,
    /// The language page (SETTINGS.md): "follow my identity" turned over; a language picked, by its index (fgtw::text::Lang::index).
    LangFollow,
    Lang(u8),
    /// The title: the page picker up or away.
    Picker,
    /// A page's title in the picker: that page.
    Pick(u8),
    /// A kist's want on its card or the Permissions page: (the kist in the person's list, the want), its answer turned over.
    Answer(u8, u8),
    /// A kist's or a puck's card: its "may ask me again" switch turned over (the kist by its place in the person's list; docs/KISTS.md "Asking again").
    AskAgain(u8),
    /// The Deck page: a thing's unstow (its place in the person's list: a kist's opens its unstow sheet, a puck's unstow is two taps), and the pandok's stow or update (its row in the directory).
    Unstow(u8),
    /// A row's Unstow on the Deck page (the deck's Unstow target's path, never at once): its card with its unstow asked (targets.rs `unstow_ask`).
    UnstowAsk(u8),
    StowListed(u8),
    /// The unstow sheet (docs/KISTS.md "The unstow sheet"): a kind of thing kept or not (`SHEET_*`), where it goes from (true: this device only), and the sheet's Unstow or Cancel.
    UnstowKeep(u8),
    UnstowFrom(bool),
    UnstowGo,
    UnstowCancel,
    /// The Deck page: a row's card opened (its place in the person's list), and back to the list.
    Card(u8),
    CardBack,
    /// The Deck page: the pandok opened as a page of its own under the Deck, and back to the deck's list.
    PandokOpen,
    PandokBack,
    /// A kist's card: its running process stopped (init's `OP_STOP`).
    Stop(u8),
    /// A kist's or a puck's card: what it kept for itself cleared, the kist left stowed (the kist by its place in the person's list); the first tap arms it, the second does it.
    Clear(u8),
    /// A kist's card, in Developer mode: its "follow development builds" switch turned over (the kist by its place in the person's list).
    Follow(u8),
    /// A kist offered over USB, on the Deck page: Stow (true) or Cancel (false), the person's answer to the stower (docs/KISTS.md "Stowing").
    Stow(bool),
    /// A right's default for new kists (Permissions).
    Default(u8),
    /// The first-launch question: a want's switch (its index in the kist's wants).
    AskWant(u8),
    /// The first-launch question answered: the answers kept and the kist launched.
    AskGo,
    /// The NFC page's "add a tag" (or its cancel while it waits), and a kept tag's remove (its place in the list), attest with a tag (AUTH.md).
    TagAdd,
    TagRemove(u8),
    /// The WiFi page's picker (wifi.rs): a network's row, its buttons.
    Wifi(wifi::Act),
    /// The Device page's taps (device.rs).
    Device(device::Act),
    /// A live note's page (notes.rs `live_page`, docs/NOTIFY.md "The live takeover"): Answer opens its kist at the note, Decline lets it go.
    LiveAnswer,
    LiveDecline,
}

/// The ring's keys, written once: `$android` is the Android page's, there only when the Android paths are compiled in.
macro_rules! pages {
    ($($android:literal)?) => {
        ["appearance", "units", "keyboard", "security", $($android,)? "deck", "helm", "permissions", "fleet", "people", "power", "connections", "cellular", "WiFi", "Bluetooth", "NFC", "GPS", "USB", "battery", "sound", "torch", "clock", "language", "about", "device", "log", "developer"]
    };
}
/// The settings pages, the ring a swipe goes round (Photon's split, photon docs/settings-panel.md; owner, 2026-11-05: "I like the page scopes and your organization"); a page for each link after Connections (owner, 2026-11-07: a radio's numbers and config, reached from its console circle by a drag toward the centre, or from Connections). Developer is a page only on development builds, or once the twelve taps made it one. The torch after the battery (owner, 2026-11-11: its brightness, strobe, lit share and timeout; QUICK.md "Quick pages"), opened by a tap on its quick circle as well (a drag down from it, since 2026-11-12, is its level), as Appearance, the look's one page, is by a tap on the brightness ring. The clock after them (docs/RADIO-CONTROLS.md): its time, zone and sources. The language after the clock, as the zone's twin (SETTINGS.md). The Deck, first named Items (owner, 2026-11-12: "make sure it says items in settings, not kists"): everything on the deck as a circle, by kind, each row opening its card. These are the pages' keys (the code finds a page by them); what a person reads is `page_title`.
/// A production build (FERROS_PRODUCTION, cfg ferros_production from build.rs as the kernel's) has no Android page: its kernel compiles out the Android launch and the recovery yes (docs/BOOT.md "Production: pure ferros, no Android"), so the page's controls would ask for what it no longer does.
#[cfg(not(ferros_production))]
const PAGES: [&str; 27] = pages!("Android");
/// The same ring on a production build, without the Android page.
#[cfg(ferros_production)]
const PAGES: [&str; 26] = pages!();
/// Whether this is a development build (the display's own test, `FERROS_PRODUCTION` unset): Developer is always a page there.
const DEV: bool = option_env!("FERROS_PRODUCTION").is_none();
/// Whether it starts looking like one (the orange hairlines, as the display's): FERROS_RELEASE_LOOK set gives a development build the release look for screen captures (owner, 2026-11-10), its tools kept.
const DEV_LOOK: bool = DEV && option_env!("FERROS_RELEASE_LOOK").is_none();
/// The development look as it stands, the display's (its op 64): off for good once the Developer page's "release look" is tapped, until a reboot (owner, 2026-11-11: "upon tap in UI it goes black and stays until a reboot"); a map started again asks the display.
static LOOK: AtomicBool = AtomicBool::new(DEV_LOOK);
/// Taps in a row on About's version line that make Developer a page (owner, 2026-11-05: "twelve"), and the tap from which the hint shows and counts down ("don't show a toast hint until four taps"). No time window: any other tap starts the count again.
const DEV_TAPS: u8 = 12;
const DEV_HINT: u8 = 4;
/// The radios and USB in the kernel's facts order (facts 33 + 8 · link, ferros_sys::measure), as the Connections page names them.
const LINKS: [&str; 6] = ["cellular", "WiFi", "Bluetooth", "NFC", "GPS", "USB"];

/// A console circle's page by its zone's id (the display's dash zones, op 41): the radios and USB their link pages, 13 the clock, 14 the battery.
fn dash_page(id: u8) -> &'static str {
    match id {
        13 => "clock",
        14 => "battery",
        // 0-5 by the facts' order; the display gives no other id here.
        _ => LINKS[id as usize % LINKS.len()],
    }
}

/// A page's title in the person's language, by its key in `PAGES` (a link's own name is a name, and stays; cellular is a word, and is translated).
fn page_title(key: &'static str) -> &'static str {
    tr(match key {
        "appearance" => Msg::PageAppearance,
        "units" => Msg::PageUnits,
        "keyboard" => Msg::PageKeyboard,
        "security" => Msg::PageSecurity,
        "deck" => Msg::PageDeck,
        "helm" => Msg::PageHelm,
        "permissions" => Msg::PagePermissions,
        "fleet" => Msg::PageFleet,
        "people" => Msg::PagePeople,
        "power" => Msg::PagePower,
        "connections" => Msg::PageConnections,
        "cellular" => Msg::PageCellular,
        "clock" => Msg::PageClock,
        "language" => Msg::PageLanguage,
        "about" => Msg::PageAbout,
        "device" => Msg::PageDevice,
        "log" => Msg::PageLog,
        "battery" => Msg::Battery,
        "sound" => Msg::PageSound,
        "torch" => Msg::Torch,
        "developer" => Msg::PageDeveloper,
        _ => return key,
    })
}

/// A link's state in words: switched off by its circle (preference 15; USB, the sixth, has no switch) before anything its driver last said, which outlives it.
fn link_state(k: usize, state: Option<i64>) -> &'static str {
    if k < 5 && ferros_sys::pref(ferros_sys::PREF_RADIOS_OFF) >> k & 1 == 1 {
        return tr(Msg::SwitchedOff);
    }
    // GPS links to nothing (owner, 2026-11-10, of its state row "on, no link": "for GPS say searching until a fix"): its driver's 1 is no fix yet and 2 a fix (payloads/gps `now_shown`).
    match (k, state) {
        (_, Some(0)) => tr(Msg::Off),
        (4, Some(1)) => tr(Msg::Searching),
        (4, Some(2)) => tr(Msg::HasFix),
        (_, Some(1)) => tr(Msg::OnNoLink),
        (_, Some(2)) => tr(Msg::Connected),
        _ => "-",
    }
}

/// What a right is, in the person's words and language, by its place in ferros_kist::RIGHTS (whose MEANS are the English).
/// `t` wrapped at spaces to `width` at size `px`, by the face's average advance (five eighths of the size) as a page's `row` judges it: its lines, each a slice of `t`, at least one (owner, 2026-11-26: "Can we get the deck screen messages and warnings and such to linewrap?").
fn wrap_lines(t: &str, width: i64, px: i64) -> alloc::vec::Vec<&str> {
    let fits = (width * 8 / (px * 5)) as usize;
    let mut out = alloc::vec::Vec::new();
    let mut rest = t;
    loop {
        let cut = if rest.len() <= fits {
            rest.len()
        } else {
            let mut k = fits;
            while !rest.is_char_boundary(k) {
                k -= 1;
            }
            rest[..k].rfind(' ').map_or(k, |c| c + 1)
        };
        // WHY: a line that takes nothing (a column narrower than a glyph) would never end the loop; it takes its first character.
        let cut = if cut == 0 { rest.chars().next().map_or(rest.len(), char::len_utf8) } else { cut };
        out.push(rest[..cut].trim_end());
        rest = rest[cut..].trim_start();
        if rest.is_empty() {
            break;
        }
    }
    out
}

fn right_name(r: usize) -> &'static str {
    // The puck right (12) is never shown to a person (it is never asked): it reads as its English meaning if anything ever names it.
    const NAMES: [Msg; 12] = [Msg::RightDisplay, Msg::RightTouch, Msg::RightSurface, Msg::RightIra, Msg::RightDomain, Msg::RightEntropy, Msg::RightGps, Msg::RightUdp, Msg::RightAudio, Msg::RightCamera, Msg::RightBeYou, Msg::RightPeople];
    // Bluetooth (14) and the microphones (15) have their own words; the hold's items (13) reads as its English meaning, as the puck does.
    if r == ferros_kist::BLUETOOTH as usize {
        return tr(Msg::RightBluetooth);
    }
    if r == ferros_kist::MIC as usize {
        return tr(Msg::RightMic);
    }
    // The sound classes past media (2026-11-29): alert sounds, alarms, a call's voice.
    match r as u8 {
        ferros_kist::ALERT => return tr(Msg::RightAlert),
        ferros_kist::ALARM => return tr(Msg::RightAlarm),
        ferros_kist::VOICE => return tr(Msg::RightVoice),
        _ => {}
    }
    NAMES.get(r).map_or(ferros_kist::MEANS[r], |m| tr(*m))
}

/// A theme's name in the person's language, by its place in ferros_sys::theme::THEMES (whose `name`s are the English).
fn theme_name(i: usize) -> &'static str {
    const NAMES: [Msg; ferros_sys::theme::THEMES.len()] = [Msg::ThemeGrey, Msg::ThemeSlate, Msg::ThemeEmber, Msg::ThemeNight];
    tr(NAMES[i])
}

/// The languages the language page offers, in Photon's picker order: those the display's face can draw (ferros_lang::renders; the others wait for a face).
fn languages() -> impl Iterator<Item = Lang> {
    Lang::ALL.into_iter().filter(|&l| ferros_lang::renders(l))
}

/// A measure (ferros_sys::measure) for a link's page: its name returned, its value written into `l` in its unit and the device's base (tatau). Milli units shown whole: a link's numbers to the unit are all a person reads.
fn measure_words(l: &mut Line, f: tatau::Fmt, kind: u16, v: i64) -> &'static str {
    use ferros_sys::measure as m;
    let num = |l: &mut Line, n: i64, unit: &str| {
        if n < 0 {
            l.s("-");
        }
        if let Ok(tatau::Out::Nothing) = tatau::count(l, f, n.unsigned_abs(), 1) {
            l.s("0");
        }
        l.s(unit);
    };
    match kind {
        m::TECH => {
            l.s(match v {
                1 => "WiFi 4",
                2 => "WiFi 5",
                3 => "WiFi 6",
                4 => "WiFi 7",
                14 => "LTE",
                20 => "NR",
                32 => "Bluetooth",
                33 => "NFC",
                34 => "GPS",
                35 => "USB",
                _ => "-",
            });
            tr(Msg::Technology)
        }
        m::RSSI => { num(l, v / 1000, " dBm"); tr(Msg::Signal) }
        m::NOISE => { num(l, v / 1000, " dBm"); tr(Msg::NoiseFloor) }
        m::SNR => { num(l, v / 1000, " dB"); tr(Msg::SignalToNoise) }
        m::RSRP => { num(l, v / 1000, " dBm"); tr(Msg::ReferencePower) }
        m::RSRQ => { num(l, v / 1000, " dB"); tr(Msg::ReferenceQuality) }
        m::SINR => { num(l, v / 1000, " dB"); tr(Msg::SignalToInterference) }
        m::VSWR => { num(l, v / 1000, ":1"); tr(Msg::AntennaMatch) }
        m::TX_POWER => { num(l, v / 1000, " dBm"); tr(Msg::TransmitPower) }
        m::FREQ if v >= 100_000 => { num(l, v / 1000, " MHz"); tr(Msg::Frequency) }
        m::FREQ => { num(l, v, " kHz"); tr(Msg::Frequency) }
        m::BANDWIDTH => { num(l, v / 1000, " MHz"); tr(Msg::ChannelWidth) }
        m::CHANNEL => { num(l, v, ""); tr(Msg::Channel) }
        m::RATE_DOWN | m::RATE_UP => {
            let _ = tatau::size_bits(l, f, v.unsigned_abs(), 1);
            l.s("/s");
            if kind == m::RATE_DOWN { tr(Msg::RateDown) } else { tr(Msg::RateUp) }
        }
        m::LATENCY => { let _ = tatau::duration_ns(l, f, v.unsigned_abs(), 1); tr(Msg::RoundTrip) }
        m::LOSS => { let _ = tatau::share(l, f, v.unsigned_abs(), 1_000_000, 2); tr(Msg::Loss) }
        m::MCS => { num(l, v, ""); "MCS" }
        m::STREAMS => { num(l, v, ""); tr(Msg::Streams) }
        m::SATS_SEEN => { num(l, v, ""); tr(Msg::SatellitesSeen) }
        m::SATS_USED => { num(l, v, ""); tr(Msg::SatellitesInFix) }
        m::CN0 => { num(l, v / 1000, " dB-Hz"); tr(Msg::BestCarrierToNoise) }
        m::ACCURACY => { num(l, v / 1000, " m"); tr(Msg::Accuracy) }
        m::REGISTRATION => {
            l.s(tr(match v {
                0 => Msg::NotRegistered,
                1 => Msg::RegHome,
                2 => Msg::Searching,
                3 => Msg::Denied,
                5 => Msg::Roaming,
                20 => Msg::EmergencyOnly,
                _ => Msg::Unknown,
            }));
            tr(Msg::Registration)
        }
        m::MTU => { let _ = tatau::size_bits(l, f, v.unsigned_abs() * 8, 1); tr(Msg::LargestPacket) }
        m::PACKETS_DOWN => { num(l, v, ""); tr(Msg::PacketsIn) }
        m::PACKETS_UP => { num(l, v, ""); tr(Msg::PacketsOut) }
        m::ERRORS_DOWN => { num(l, v, ""); tr(Msg::BadPacketsIn) }
        m::ERRORS_UP => { num(l, v, ""); tr(Msg::FailedPacketsOut) }
        m::DROPPED_DOWN => { num(l, v, ""); tr(Msg::DroppedIn) }
        m::DROPPED_UP => { num(l, v, ""); tr(Msg::RefusedOut) }
        m::SUSPENDS => { num(l, v, ""); tr(Msg::LinkNaps) }
        m::POWER_SAVE => {
            l.s(match v {
                0 => tr(Msg::Off),
                1 => tr(Msg::On),
                2 => tr(Msg::Fast),
                _ => "-",
            });
            tr(Msg::PowerSave)
        }
        m::LINK_POWER => {
            l.s(match v {
                0 => tr(Msg::Working),
                1 => tr(Msg::LightSleep),
                2 => tr(Msg::Sleep),
                3 => tr(Msg::Suspended),
                _ => "-",
            });
            tr(Msg::LinkPower)
        }
        m::ALTITUDE => { num(l, v / 1000, " m"); tr(Msg::Altitude) }
        m::SPEED => { num(l, v / 1000, " m/s"); tr(Msg::Speed) }
        m::HEADING => { num(l, v / 1000, "°"); tr(Msg::Heading) }
        _ => { num(l, v, ""); tr(Msg::Measure) }
    }
}

/// The groups a link's page shows its measures in (docs/RADIO-CONTROLS.md), in order: each kind's group.
const GROUPS: [Msg; 5] = [Msg::Signal, Msg::Channel, Msg::GroupLink, Msg::GroupCounters, Msg::GroupMotion];
fn group_of(kind: u16) -> usize {
    use ferros_sys::measure as m;
    match kind {
        m::FREQ | m::BANDWIDTH | m::CHANNEL => 1,
        m::RATE_DOWN | m::RATE_UP | m::LATENCY | m::LOSS | m::MCS | m::STREAMS | m::MTU | m::POWER_SAVE | m::LINK_POWER | m::REGISTRATION | m::TECH => 2,
        m::PACKETS_DOWN | m::PACKETS_UP | m::ERRORS_DOWN | m::ERRORS_UP | m::DROPPED_DOWN | m::DROPPED_UP | m::SUSPENDS => 3,
        m::ALTITUDE | m::SPEED | m::HEADING => 4,
        _ => 0,
    }
}

/// The display's first puck icon (display puck.rs `PUCK0`): the j-th puck of the person's list is drawn for icon `PUCK0 + j`, from the square its kist draws (docs/PUCKS.md).
const PUCK0: u8 = 0x90;
/// How many pucks the display draws (puck.rs `N`); a puck past them is a plain circle.
const PUCKS: usize = 1 << 4;

/// The scene icon of the kist at `ki` in the person's list when it is a puck: a capsule that declares `puck` (ferros_kist `PUCK`; never its name: until 2026-11-18 a kist named Clock got the display's own clock face), the j-th such, `PUCK0 + j`; else None.
fn puck_icon(ks: &[ferros_kist::Kist], ki: usize) -> Option<u8> {
    let k = &ks[ki];
    if !k.is_puck() {
        return None;
    }
    let j = ks[..ki].iter().filter(|k| k.is_puck()).count();
    (j < PUCKS).then(|| PUCK0 + j as u8)
}

/// Why a kist did not start, or stopped after it started (ferros_kist::launch::why), in the person's words: under its open circle (`ask_page`) and on its card.
fn why_words(why: u8) -> Msg {
    use ferros_kist::launch::why as w;
    match why {
        w::ROOM => Msg::NotEnoughMemory,
        w::NOT_HERE => Msg::NotStowedHere,
        w::CHECKS => Msg::FailedItsChecks,
        w::READ => Msg::CouldNotBeRead,
        // Started, then stopped (a fault or a panic: the kind is on the console; a kill from outside).
        w::FAULT | w::PANIC => Msg::ItCrashed,
        w::KILLED => Msg::ClosedFromOutside,
        _ => Msg::SomethingWentWrong,
    }
}

/// A key's first four bytes, as a card shortens a developer's key or a kist's option.
fn short_key(l: &mut Line, k: &[u8; 32]) {
    let _ = write!(l, "G#{:02X}{:02X}{:02X}{:02X}", k[0], k[1], k[2], k[3]);
}

/// The identity service as `fgtw_poller` last read it, under a sequence count (odd while it is written; it moves only when the service rang).
static FLEET_SEQ: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static mut FLEET_SNAP: Fleet = Fleet::new();

/// The identity service's doorbell, held on a thread of its own (owner, 2026-11-10: "No polling! No timers unless PROVEN necessary! It should be push or doorbell"). It calls fgtw's op 21 with the change count it last saw; fgtw answers when anything the map reads has changed (a departure asking, the fleet, the add flow, the space), and only then is the service read (ops 1, 6, 9, 13, 17) and the copy published. Until 2026-11-10 the map asked ops 13 and 17 every second from its main loop, each answer 2 s behind fgtw's work, and gestures and the Fleet page froze with it.
extern "C" fn fgtw_poller(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let svc = cap(grants, S_FGTW);
    let mut snap = Fleet::new();
    // u32::MAX is never a count fgtw has given, so the first call is answered at once.
    let mut count = u32::MAX;
    // Only while fgtw is not serving: it starts once a person has attested and may restart, and no doorbell exists for a server coming up, so it is asked again after a wait that doubles from a sixty-fourth of a second to a second (the one timer here, and why).
    let mut absent = freq() >> 6;
    loop {
        let mut m = [21u8, 0, 0, 0, 0];
        m[1..].copy_from_slice(&count.to_le_bytes());
        let mut r = [0u8; 4];
        // An fgtw without the doorbell answers op 21 as its state (a byte or two), never four bytes: treated as absent.
        if ferros_sys::call_live(svc, &m, &mut r) != 4 {
            sleep_until(now() + absent);
            if absent < freq() {
                absent <<= 1;
            }
            continue;
        }
        absent = freq() >> 6;
        count = u32::from_le_bytes(r);
        snap.poll(svc);
        FLEET_SEQ.fetch_add(1, Ordering::AcqRel);
        unsafe { *(&raw mut FLEET_SNAP) = snap };
        FLEET_SEQ.fetch_add(1, Ordering::AcqRel);
    }
}


/// A choice on a settings page that the person's identity rules (the zone, the language, the number base: fgtw ops 22, 23 and 35), counted: `choice_thread` sends it, so the main loop never waits on fgtw.
/// WHY: the call waits as long as fgtw's pass, and fgtw's pass can hold HTTP exchanges with fgtw.org (16 s each at most) and an SLH-DSA signature; the owner's production Pro, 2026-12-06, "switching my unit of choice freezes the UI": the page made the call from the main loop, and nothing on the deck moved until fgtw answered.
static CHOICE_ASK: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// The choices' requests as `choice_ask` left them, the oldest first: as many as wait. A newer choice of the same thing takes the older one's place (the newest wins, as the page shows only the newest); choices of different things all go (until 2026-12-11 one request was held, and a second setting chosen while fgtw answered the first was dropped).
static CHOICE_REQ: ferros_heap::SpinLock<Vec<Vec<u8>>> = ferros_heap::SpinLock::new(Vec::new());
/// How many of a request's first bytes say which thing it chooses: the op alone, a followed setting's op and number (op 45), a kist's sound's op and thing (op 46).
fn choice_names(m: &[u8]) -> usize {
    match m.first() {
        Some(45) => 2,
        Some(46) => 33,
        _ => 1,
    }
}
/// The answer to the newest choice sent: its count above bit 16, its op in bits 8-15, the outcome below (0 taken, 1 fgtw did not answer, 2 before its first pull, 3 refused); 0 none yet. The main loop takes it into the page's note (`choice_note`).
static CHOICE_DONE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Hand a choice to `choice_thread`.
fn choice_ask(m: &[u8]) {
    use core::sync::atomic::Ordering;
    {
        let mut r = CHOICE_REQ.lock();
        // WHY the length checks: a request shorter than its naming bytes names nothing and only ever matches itself.
        let k = choice_names(m);
        match r.iter_mut().find(|q| q.len() >= k && m.len() >= k && q[..k] == m[..k]) {
            Some(q) => {
                q.clear();
                q.extend_from_slice(m);
            }
            None => r.push(m.to_vec()),
        }
    }
    let w = CHOICE_ASK.fetch_add(1, Ordering::AcqRel) + 1;
    ferros_sys::wake(&CHOICE_ASK, w);
}

/// A setting that follows the person (ahau_core::follow) was chosen on this device, and set here already: while the device follows the identity's, the choice goes to the identity service too (payloads/fgtw op 45: into the person's space, then to every device of theirs that follows it). A device that keeps its own tells nobody.
/// Only ever from a person's choice on a settings page, the quick row or a pinch: nothing reads the device's settings into the identity.
fn follow_tell(setting: u8, value: u64) {
    if ferros_sys::follow::state(setting).is_some_and(|s| s.follows) {
        let mut m = [0u8; 10];
        m[0] = 45;
        m[1] = setting;
        m[2..].copy_from_slice(&value.to_le_bytes());
        choice_ask(&m);
    }
}

/// `follow_tell` for a preference just set, when it is one that follows the person.
fn follow_tell_pref(pref: u64, value: u8) {
    if let Some(s) = ahau_core::follow::of_pref(pref) {
        follow_tell(s, value as u64);
    }
}

/// `follow_tell` for a kist's sound level and mute (payloads/fgtw op 46).
fn follow_tell_kist(n: &ferros_sys::Node) {
    if ferros_sys::follow::state(ahau_core::follow::KIST_SOUND).is_some_and(|s| s.follows) {
        let mut m = [0u8; 35];
        m[0] = 46;
        m[1..33].copy_from_slice(&n.thing);
        m[33] = n.down;
        m[34] = n.muted as u8;
        choice_ask(&m);
    }
}

/// The guards the person asked to turn off by an approve (a bit each): when the kernel's word shows one off, the approve was given and the identity service is told (`follow_tell`). A guard turned off any other way is never told.
static GUARD_OFF_ASKED: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// The settings one page's "follow my identity" row turns over together (ahau_core::follow's numbers), by the page.
fn follow_group(page: &str) -> &'static [u8] {
    use ahau_core::follow::*;
    match page {
        "appearance" => &[WHITE, THEME, SCALE, DITHER, SCOPE],
        "GPS" => &[PLACE],
        "helm" => &[HELM],
        "keyboard" => &[LAYOUT],
        "power" => &[PROX_WAKE],
        "sound" => &[SOUND_MODE, SOUND_DOWN, SOUND_DOWN + 1, SOUND_DOWN + 2, SOUND_DOWN + 3, SOUND_SILENT, SOUND_SLEEP, SOUND_ALERT_MUSIC, KIST_SOUND],
        "torch" => &[TORCH_LEVEL, TORCH_STROBE, TORCH_DUTY, TORCH_TIMEOUT],
        _ => &[],
    }
}

/// Whether every setting of a page's group follows the identity; None on a kernel from before 2026-12-11, or a page with no group.
fn follow_group_on(page: &str) -> Option<bool> {
    let g = follow_group(page);
    let mut all = !g.is_empty();
    for &s in g {
        all &= ferros_sys::follow::state(s)?.follows;
    }
    (!g.is_empty()).then_some(all)
}

/// The page's note for an answer `choice_thread` published (`CHOICE_DONE`).
fn choice_note(done: u64) -> Option<Msg> {
    match (done >> 8 & 0xFF, done & 0xFF) {
        (_, 0) => None,
        (_, 1) => Some(Msg::ServiceDidNotAnswer),
        (_, 2) => Some(Msg::FleetNotAnsweredYet),
        (22, _) => Some(Msg::NotAZone),
        (23, _) => Some(Msg::NotALanguage),
        _ => Some(Msg::KernelDidNotTake),
    }
}

/// The settings choices fgtw takes (`CHOICE_ASK`), on a thread of their own: asleep on the count between them; each answer published with its time to the console, so a device log shows how long the page would have waited.
extern "C" fn choice_thread(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let svc = cap(grants, S_FGTW);
    let mut done = 0u64;
    loop {
        let v = CHOICE_ASK.load(Ordering::Acquire);
        // The oldest request waiting; none, asleep on the count until one is left.
        let m = {
            let mut r = CHOICE_REQ.lock();
            if r.is_empty() { None } else { Some(r.remove(0)) }
        };
        let Some(m) = m else {
            if v == done {
                ferros_sys::wait_world(&CHOICE_ASK, v, 0);
            }
            done = v;
            continue;
        };
        let Some(&op) = m.first() else { continue };
        let mut r = [0u8; 8];
        let t0 = now();
        let n = ferros_sys::call_live(svc, &m, &mut r);
        let ms = (now() - t0) * 1000 / freq();
        let outcome = match (n, r[0]) {
            (ferros_sys::ERR | ferros_sys::NOTHING | 0, _) => 1,
            (_, 0) => 0,
            (_, 1) => 2,
            _ => 3,
        };
        let mut l = Line::new();
        let _ = write!(l, "map: settings choice, fgtw op A#{op}: outcome A#{outcome} in A#{ms} ms\n");
        console(grants, l.as_str().as_bytes());
        // A followed setting's answer (ops 45 and 46) has no note: the page has set it on this device already, and it stands here whatever fgtw said (the console line above is its record).
        if op != 45 && op != 46 {
            CHOICE_DONE.store(v << 16 | (op as u64) << 8 | outcome, Ordering::Release);
        }
    }
}

/// The person's copy written here (the deck, the view, the person's list), counted: `copy_bell_thread` tells the identity service (fgtw op 34), which joins the copy to the person's space then and only then (it read the copy every 4 s until 2026-11-22; owner, 2026-11-10: "No polling!").
static COPY_BELL: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// A write to the person's copy made: the identity service is told, from its own thread (`copy_bell_thread`), so the main loop never waits on it.
fn ring_copy() {
    COPY_BELL.fetch_add(1, core::sync::atomic::Ordering::AcqRel);
    ferros_sys::wake(&COPY_BELL, 1);
}

/// fgtw op 34 once for every run of writes to the person's copy (`COPY_BELL`), asleep on the word between them. A call fgtw refuses (not serving yet) is made again after the doubling wait `fgtw_poller` uses; one it takes stands for every write counted before it.
extern "C" fn copy_bell_thread(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let svc = cap(grants, S_FGTW);
    let mut done = 0u64;
    let mut absent = freq() >> 6;
    loop {
        let v = COPY_BELL.load(Ordering::Acquire);
        if v == done {
            ferros_sys::wait_world(&COPY_BELL, v, 0);
            continue;
        }
        let mut r = [0u8; 4];
        if ferros_sys::call_live(svc, &[34], &mut r) == ferros_sys::ERR {
            sleep_until(now() + absent);
            if absent < freq() {
                absent <<= 1;
            }
            continue;
        }
        absent = freq() >> 6;
        done = v;
    }
}

/// What of the Fleet page is on the glass, as the main loop last saw it (bits 0-1: 0 nothing, 1 the add flow, 2 a departure asked about here alone), counted in the bits above so each change is a new word: `fleet_page_thread` tells fgtw (op 8), whose add flow and its radios are open only while it is 1 (owner, 2026-11-10: adding a device, by a touch on its row or by NFC, needs "the fleet page open"; the security review of 2026-11-22: only while the person chose the page and it is on the glass), and whose NFC reader reads for a leaving device's tap only while it is 2.
static FLEET_PAGE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// The add flow following the Fleet page (fgtw op 8 [state], `FLEET_PAGE`), on a thread of its own: a call waits as long as fgtw's pass, and the main loop never waits on fgtw (`fgtw_poller`). Asleep on FLEET_PAGE between changes; a refused call (fgtw not serving yet) is made again after the doubling wait `fgtw_poller` uses.
/// Its first call tells fgtw the state at this map's start (0 until the main loop's first pass says otherwise): a map started again while fgtw's flow was open (the last map died on the Fleet page) closes it, as a fgtw started again starts closed.
extern "C" fn fleet_page_thread(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let svc = cap(grants, S_FGTW);
    // No word FLEET_PAGE ever holds (its count starts at 0 and moves one a change), so the state at the start is told.
    let mut done = u64::MAX;
    let mut absent = freq() >> 6;
    loop {
        let v = FLEET_PAGE.load(Ordering::Acquire);
        if v == done {
            ferros_sys::wait_world(&FLEET_PAGE, v, 0);
            continue;
        }
        let mut r = [0u8; 4];
        if ferros_sys::call_live(svc, &[8, (v & 3) as u8], &mut r) == ferros_sys::ERR {
            sleep_until(now() + absent);
            if absent < freq() {
                absent <<= 1;
            }
            continue;
        }
        absent = freq() >> 6;
        done = v;
    }
}
/// The copy `fgtw_poller` last published and its sequence count, read whole (again if it was being written); None when it has not moved from `seen`.
fn fleet_take(seen: u32) -> Option<(u32, Fleet)> {
    use core::sync::atomic::Ordering;
    loop {
        let s0 = FLEET_SEQ.load(Ordering::Acquire);
        if s0 == seen {
            return None;
        }
        let v = unsafe { *(&raw const FLEET_SNAP) };
        if s0 & 1 == 0 && FLEET_SEQ.load(Ordering::Acquire) == s0 {
            return Some((s0, v));
        }
    }
}

/// A detail field's name for the page (ferros_detail's schemas).
fn detail_label(field: &str) -> &'static str {
    tr(match field {
        "carrier" => Msg::Carrier,
        "apn" => Msg::DataApn,
        "attach_apn" => Msg::AttachApn,
        "ipv4" => Msg::Address,
        "ipv6" => Msg::AddressIpv6,
        "dns4" | "dns" => return "DNS",
        "dns6" => Msg::DnsIpv6,
        // "network": the cellular detail's, the network the data line is registered on, beside the line's own carrier (owner, 2026-12-31, of komodo's cellular page: "just says hologram and no carrier info").
        "ssid" | "network" => Msg::Network,
        "bssid" => Msg::AccessPoint,
        "mac" => Msg::ThisDeviceOnIt,
        "router" => Msg::Router,
        "lease" => Msg::Lease,
        _ => Msg::Detail,
    })
}

/// A detail value written for the page: names as they are; addresses, being identifiers and not quantities, in hexadecimal grouped as their standards group them (no base's magnitude reading makes sense of them); a lease as a duration in the device's base.
fn detail_words(l: &mut Line, f: tatau::Fmt, v: &ferros_detail::vsf::VsfType) {
    use ferros_detail::vsf::VsfType;
    let hex = |l: &mut Line, bytes: &[u8], group: usize, sep: &str| {
        for (i, c) in bytes.chunks(group).enumerate() {
            if i > 0 {
                l.s(sep);
            }
            for b in c {
                let _ = write!(l, "{b:02X}");
            }
        }
    };
    match v {
        VsfType::a(s) => {
            l.s(s);
        }
        // A network's name: its octets as UTF-8 text when they are, else as hex (an SSID is octets, and the hex is the honest form of one that is not text).
        VsfType::nw(s) => match core::str::from_utf8(s.as_bytes()) {
            Ok(t) if !t.chars().any(char::is_control) => {
                l.s(t);
            }
            _ => hex(l, s.as_bytes(), 1, ""),
        },
        // IPv4 in the standard dotted decimal (owner, 2026-11-09: "Standard convention for units is fine for now"); IPv6 and hardware addresses keep their standard hex.
        VsfType::ni(a) => {
            for (k, b) in a.iter().enumerate() {
                if k > 0 {
                    l.s(".");
                }
                let _ = write!(l, "{b}");
            }
        }
        VsfType::nj(a) => hex(l, a, 2, ":"),
        VsfType::nm(a) => hex(l, a, 1, ":"),
        other => match other.as_u64() {
            Some(s) => {
                let _ = tatau::duration_ns(l, f, s * 1_000_000_000, 1);
            }
            None => {
                l.s("-");
            }
        },
    }
}

/// A satellite system's name (ferros_sys::Sat).
fn system_name(s: u8) -> &'static str {
    match s {
        0 => "GPS",
        1 => "GLONASS",
        2 => "Galileo",
        3 => "BeiDou",
        4 => "QZSS",
        5 => "NavIC",
        _ => tr(Msg::OtherSystem),
    }
}

/// The three bases in the order the chooser shows them: the house base first (DLS, the dozenal linear base, went 2026-12-16; owner: "that should go so we then have DMS, Arabic and hex").
const BASES: [u8; 3] = [12, 10, 16];

fn base_name(code: u8) -> &'static str {
    tr(match code {
        10 => Msg::BaseArabic,
        16 => Msg::BaseHex,
        _ => Msg::BaseDms,
    })
}

struct Map {
    grants: u64,
    display: u64,
    w: i64,
    h: i64,
    /// The circles (ferros_kept::deck, owner 2026-11-20): settings, then a kist circle for each kist in the person's list (as many as it holds), each its thing, its place in world units ×256, its radius in world units, its own turn (its icon; two fingers in a circle twist it), its icon by content, and whether it was moved by hand since arranging began.
    deck: Deck,
    /// The places kept by hand, as the deck document (`map.deck`) holds them, each by its circle's thing: written whole at every change.
    kept: deck::Kept,
    /// Each kist's icon by its thing, as the stower's index (`kists.icons`) said when the person's list was last read.
    icons: Vec<(ferros_thing::Ht, ferros_thing::Hp)>,
    /// The icons the display holds built, each with its slot (the scene's icon byte), as it last answered.
    icon_slots: Vec<(ferros_thing::Hp, u8)>,
    cam: Cam,
    view: View,
    /// The settings' tappable places, as laid out by the last frame: (left, right, top, bottom, what); as many as the frame lays out (64 until 2026-11-24, when a long Deck page lost its last buttons' taps), the first that holds a point winning.
    rows: Vec<(i64, i64, i64, i64, Choice)>,
    /// The settings page on show; the strip's offset from it in pixels (positive: dragged right, the page before it coming in), kept within half a screen by moving `page` as it passes; how far the page is scrolled up; and the fling still carrying it (pixels a frame, under `coast`'s friction), with the fraction of a pixel it has gone past its last whole one.
    page: usize,
    page_dx: i64,
    scroll: i64,
    fling: f64,
    fling_res: f64,
    /// The plane under the fingers: whether this touch moved it, and its fling once the last finger lifts: (direction x, direction y, speed in pixels a frame, the sub-pixel left over x, y), at the speed the plane had under them (`speed`).
    panned: bool,
    /// How fast the content went under the fingers over the loop's last passes, in pixels a shown frame (gesture.rs `Speed`): the plane's travel on the deck, the fingers' centroid's on the open settings.
    /// Until 2026-12-12 the largest of the last three passes' movements, taken as pixels a frame: a pass that took several frames to draw flung the content that many times faster than the finger had gone (owner: "Should always track the release, not jump when you raise a finger.").
    speed: gesture::Speed,
    /// The fingers that lifted from the plane and go on (gesture.rs `Ghost`), by the contact slot each held: the plane follows them with the fingers still down (the loop's plane branches), and alone once none is (`step`).
    ghosts: [Option<gesture::Ghost>; gesture::SLOTS],
    /// Circles thrown (owner, 2026-12-22: "when you drag and release a deck item... should we do the same? then it becomes billards"; "Go with the throwing of deck items"; 2026-12-23: "we either make proper momentum transfer with sizes or we don't do it"): every circle's own speed, world units ×256 a shown frame, empty with none thrown. The circle one finger was dragging when it lifted starts at that finger's speed; each loses the fling's friction to rest, and two that meet trade momentum by their sizes (gesture.rs `knock`), until all are at rest (`step`).
    thrown: Vec<(f64, f64)>,
    /// The circles whose places are owed to the display while the loop steps the frames a pass missed (`step` more than once, then one draw): each circle and its radius's 256ths, told once after the last step (`tell_owed`), none while `None`.
    /// Measured on komodo, 2026-12-23, a pack of 19 circles: 13 steps told the display 280 places and the deck drew 6 frames, so more than half the calls were places nobody was shown, and 11 of them waited 87 ms behind the display's own frame.
    owed: core::cell::RefCell<Option<Vec<(usize, u8)>>>,
    /// Where every circle stood on the glass at each frame drawn while fingers were down or the deck was moving after them, development builds only (owner, 2026-12-22: "there's jerks here and there so not sure if there's an easy way to log each deck item position for each frame"): each frame's time (`trail_at`, timer ticks) and each circle's centre in panel pixels (`trail_xy`, `trail_n` a frame), said whole on the console once the deck rests (`trail_say`) and never while it moves, so the saying is in no frame it measures.
    trail_at: alloc::vec::Vec<u64>,
    trail_xy: alloc::vec::Vec<(f32, f32)>,
    trail_n: usize,
    /// Each page's content height as last laid out, for how far it scrolls.
    page_h: [i64; PAGES.len()],
    /// The console's text the Log page holds: the kernel's ring as it keeps it, read since `LOG_AT` (`log_take`).
    log: Vec<u8>,
    /// Whether the Log page follows the console's end: opened at it; a scroll that leaves the end stops the following, one back to the end starts it again.
    log_follow: bool,
    /// The drag on the settings: which way it is locked (0 not yet, 1 across, 2 up and down, 3 a slider's), decided once the fingers' centroid has gone past the slop since the touch began.
    swipe: u8,
    /// The fingers on the open settings (gesture.rs; docs/SHELL.md "Fingers and the content"): the reference the page is measured against, taken again whenever a finger lands or lifts, and what the page was when it was taken (`Grip`).
    hold: gesture::Hold,
    grip: Grip,
    /// How far the fingers' centroid has gone since the touch began, a finger's landing or lift adding nothing: what the lock is decided by, and what the speed at the lift is taken from.
    drift: (f64, f64),
    /// Whether a finger of this touch has gone past the slop (the loop's `moved`): until then the page follows nothing.
    dragging: bool,
    /// Where the touch's first finger landed: the slider a drag across began on.
    land: (i64, i64),
    /// Across: the strip's spring to its page once the finger lifts: (offset at the start, speed at the start in pixels a frame in `page_dx`'s sense, frames gone); None at rest or under a finger.
    spring: Option<(f64, f64, i32, f64)>,
    /// Moving after the finger lifted, and the display's frame count the motion last stepped to (None: the first step is one frame).
    settling: bool,
    frame_seen: Option<u32>,
    /// A flight's trace (development builds): each step's zoom and turn left, as per mille of where they began, `|` between the frames drawn; said on the console as it lands.
    flight_trace: alloc::string::String,
    /// The camera last said on the console at rest (development builds, `draw`): the deck coming to rest somewhere new says where, so a deck that lands wrong is measured.
    cam_said: Option<Cam>,
    /// Taps in a row on About's version line.
    taps: u8,
    /// Developer made a page by the twelve taps (the vault, `map.dev`).
    dev: bool,
    /// The kists whose development builds this device follows (the vault, `map.follow`, ferros_kept::map `follow`; docs/KISTS.md "The development channel"): each kist's switch on its card, shown while Developer mode is on.
    follow: Vec<ferros_thing::Ht>,
    /// Whether the display shows its hit map in every fourth frame (display op 58): the Developer page's switch alone switches it (since 2026-11-18; the two-finger slide on the helm is the screenshot), and the display's answer is kept here.
    hit_view: bool,
    /// Whether the display darkens each phase at its showing (display op 101), as the display last answered; the Developer page's switch.
    fade_view: bool,
    /// The permissions page's "since you last looked", as the kernel's log stood when the page opened (SYS_CLAIM op 6), kept for the visit: opening the page tells the kernel the person looked (op 7), which clears its log, so the page shows what it found. None while the page is not open.
    perm_snap: Option<alloc::vec::Vec<[u8; ferros_sys::claim::LOG_REC]>>,
    /// Whether the display's frame counter is on (display op 72; owner, 2026-11-13: "can we get a fps counter?"): the Developer page's checkbox switches it, and the display's answer is kept here.
    /// Off at every start, never stored, as the hit map's view.
    frames_on: bool,
    /// The panel's channels as the display has them (display op 63; development builds): bit 0 red, 1 green, 2 blue, set = on; the Developer page's three checkboxes.
    channels: u8,
    /// The Fleet page as the identity service last answered: its state (payloads/fgtw: 0 no identity, 1 joining, 2 bound waiting for the key, 3 a member with the key, 4-7 looking up, 8 leaving), the approval words while leaving, the members (their device names, or key prefixes where there is none; which one is this device), and the remove row armed by its first tap.
    fleet: Fleet,
    /// Where the camera is flying (`fly`), and whether the flight leaves the open circle for the plane (the page drawn, shrinking with the circle, until it lands).
    target: Option<Cam>,
    flight: Option<Flight>,
    /// The view a circle was opened from, flown back to when it closes (owner, 2026-11-06: "it should revert to the last view when exiting").
    back: Option<Cam>,
    leaving: bool,
    /// The deck's view before a tap centred a puck (`centred`; owner, 2026-11-28: "a tap to center and rotate in frame so it's tangent left/right ... the deck button in the helm restores the previous deck view"), flown back to by the helm's Deck.
    /// Its own field, not `back`: a circle opened from the centred view keeps `back` for its close, and this one waits under it.
    /// Kept across taps on other pucks, so Deck goes back to where the person started; dropped once the camera is taken elsewhere (a pan or pinch of the plane, Deck's swipe, Back's zoom out, a pack, the view read again).
    puck_view: Option<Cam>,
    /// The camera the deck's own pack last flew to (`refresh_circles`): while the camera is there or on its way there, the person has not moved the deck since, and a circle that comes is packed in with the rest.
    seeded: Option<Cam>,
    /// The fade from the plane (0) to the open page (1), on the flight's spring; and whether the display flies this flight from its two prerendered images (op 45 took it), and the page image's camera (the open circle landed).
    /// On the plane, a flight between two scenes (`prerender_scenes`) fades from where it starts (0) to where it lands (1), and `fast_scenes` says the display took it in that form.
    fade: f64,
    fast: bool,
    fast_scenes: bool,
    /// The camera of the last whole plane frame sent (`draw`), which the display's canvas then holds: a flight between two scenes starts from it, and a flight's frames leave it as it was (op 46 draws nothing into the canvas).
    plane_drawn: Option<Cam>,
    /// A kist's launch flight under way or landed and waiting for its window (`launch_flight`).
    launching: Option<Launching>,
    page_cam: Option<Cam>,
    /// A finger is down (the touch session), for the camera op's moving flag.
    touching: bool,
    /// The page picker is up (a tap on the title), and how far its list is scrolled, pixels.
    picker: bool,
    pick_scroll: i64,
    /// The add flow held closed on this visit to the Fleet page: closed by default (owner, 2026-11-24: "the fleet page does nothing unique until you press 'bind new device' or similar, then it does the scan/tap enable, all that"), cleared only once "bind device" has been approved on the attest screen and the identity service holds the identity again (`fleet_bind_asked`), set again by Close, Done or Back on the page and as the visit ends (the page or the circle left). Until 2026-11-24 the flow opened whenever the page showed.
    fleet_hold: bool,
    /// "bind device" asked for (an approve on the attest screen, ahau_core::approve::FLEET_ADD): the flow opens once the kernel holds the approval and the identity service is a member again; dropped when it was declined or failed, or the page left.
    fleet_bind_asked: bool,
    /// The page's Add tapped: what of the page is on the glass told to fgtw again even when it is what was told last (fgtw may have closed the flow itself: started again, or refused it for want of the fleet key).
    fleet_retell: bool,
    /// A pinch on the open page: the scale it is at now, shown live and kept as the preference when the fingers lift (64ths of an octave); the scale and the spread it is measured from are the reference's (`grip`).
    scale_live: Option<f32>,
    /// The controls under a finger (COMPOSITOR.md "Controls"): the row a finger is down on, which a button shows held until the finger lifts or moves; a slider dragged and the knob's place on it now (0 to 1); and a slider's knob let go off its value's place (a brightness between stops, a scale between 64ths), on a spring to it: (the slider, the offset in pixels and the speed it started at, frames gone).
    pressed: Option<Choice>,
    slide: Option<(Choice, f64)>,
    knob: Option<(Choice, f64, f64, i32)>,
    /// An app is in front (a kist, or one the map did not start: a bridge spawn), and it has the touches.
    app_front: bool,
    /// Whether a window was in front when the finger now down landed: a tap on the helm's Back belongs to what was in front then (ahau_core `back::goes`).
    landed_front: bool,
    /// The kists brought to the front, most recent first, by capsule (owner, 2026-11-11: back's swipe "flip to the previous kist"): a kist launched or raised goes to the head; each once.
    recent: alloc::vec::Vec<[u8; 32]>,
    /// The kist this map brought to the front last, while it is still in front (None once the map has the glass again).
    front_kist: Option<[u8; 32]>,
    /// The display's frame count as op 5 last gave it (`display_seen`): a smaller one means the display started again.
    display_frames: u32,
    /// The deck's undo (undo.rs; owner, 2026-12-04): the step before the last gesture, for Back's tap, and the step Back undid, for Again. Until 2026-12-04 a pack kept its scatter here for Back alone (owner, 2026-11-18: "tapping on back reverses back to whatever scatter they were in"); that scatter is the pack's step now.
    undo: undo::Undo,
    /// The display's count of unused Escapes when Back last sent one to the app in front (`escapes_unused`), for PREF_HELM `BACK_OUT`.
    escape_sent: Option<u8>,
    /// The circles on their way (`pack_deck`, the undo's `go_to`).
    travel: Option<Travel>,
    /// The pucks launched since the person attested, by capsule (docs/PUCKS.md: a puck lives while a person is present, launched once, never by a tap).
    pucks_up: alloc::vec::Vec<[u8; 32]>,
    /// The person's kists and their answers (`kists.list`, ferros_kist), as last read: kist circle i is `kists.kists[i - 1]`.
    kists: ferros_kist::Kists,
    /// The first-launch question on an open kist circle: each unanswered want's switch as the person has it now, a bit per want (started from their defaults).
    ask: u64,
    /// The clock page's zone picker while it is open (`ZonePick`), and the last word on a choice that did not take (the clock's or the language's), shown until the next tap on the page, in the language in effect when it draws.
    zone_pick: Option<ZonePick>,
    zone_note: Option<Msg>,
    /// The stower as last read (stower.rs): the directory's kists and each job under way.
    stower: stower::Stower,
    /// The People page's remove, armed by a first tap on that person's row.
    person_armed: Option<u32>,
    /// The Android page's "start Android now", its first tap taken (the second restarts into Android).
    #[cfg(not(ferros_production))]
    android_armed: bool,
    /// Developer mode asked for under its guard (an approve on the attest screen): taken from the kernel once approved, at the main loop's passes, and dropped when declined or failed.
    dev_asked: bool,
    /// The Android page's "allow once" for Android's recovery request, its first tap taken (the second answers yes).
    #[cfg(not(ferros_production))]
    recovery_armed: bool,
    /// The Deck page's card open, by the capsule of the kist or puck it is for (owner, 2026-11-12: a row opens its card, the one way to see a kist's info); None on the list. Gone with it when that thing is unstowed.
    card: Option<[u8; 32]>,
    /// The Deck page's pandok open as a page of its own (owner, 2026-12-29: "the pandok needs to be a sub page so it doesn't spew every available puck when I go to deck"); the deck's list shows one row that opens it.
    pandok_open: bool,
    /// The pandok's icons the display holds (`pandok_icons`): a card names its icon in its picture op only once it is here.
    pandok_held: Vec<ferros_thing::Hp>,
    /// The unstow sheet open on a kist's card, in the card's place (docs/KISTS.md "The unstow sheet"): what is kept and from where, as the person has it so far. Gone with the card.
    sheet: Option<Sheet>,
    /// The card's clear, armed by its first tap: the kist's capsule.
    clear_armed: Option<[u8; 32]>,
    /// What the sheet's kist kept for itself, as the stower last told it (stower.rs `size_take`): its capsule, and its bytes and values, None when the vault did not say.
    sheet_size: Option<([u8; 32], Option<(u64, u64)>)>,
    /// The GPS page's claim (owner, 2026-11-10: "open the GPS screen (which should turn it on whilist GPS screen is open)"; ferros_sys::claim): held while the page shows, the screen is on and GPS is switched on.
    gps_claimed: bool,
    /// The driver as `gps_watch` last read it while the page holds its claim, at each ring of its doorbell: None not answering yet (starting, its session replaying), Some(None) no fix yet, Some(Some(fix)) the fix. On the page only, never logged, dropped as the page goes.
    gps_fix: Option<Option<GpsFix>>,
    /// Attest with a tag (the NFC page, AUTH.md "A tag is the person's"): the rows as the identity service last listed them (fgtw op 43, read as the page comes and after each change; never a UID), whether the person's list could be read, and what the last add said (0 nothing, else `TAG_DONE`'s outcome).
    tag_rows: Vec<TagRow>,
    tag_ready: bool,
    tag_said: u64,
    /// The WiFi page's picker (wifi.rs).
    wifi: wifi::Picker,
    /// The Sound page's tests (devtest.rs), never stored.
    tests: devtest::Tests,
    /// The Sound page's kists (sound.rs), as the kernel listed them when the page was last drawn: a dial's `Choice::KistLevel` and a mute's `Choice::KistMute` carry their place here. Empty on a kernel that keeps none.
    sound_nodes: Vec<ferros_sys::Node>,
    /// The kist whose dial the Sound page opens scrolled to (a sound row tapped on the permissions page; owner, 2026-11-28: the sound bead's tap "opens that kist's dial"), until the page has been drawn with it in view.
    sound_focus: Option<[u8; 32]>,
    /// The page drawn again at the main loop's next pass (the Sound page scrolled to a dial while it was being drawn).
    again: bool,
    /// How many adds this map has started (`TAG_ADD`'s values).
    tag_adds: u64,
    /// The kist this map last asked init to launch and was told "started" (ferros_kist::launch::STARTED), with the kists' bell count as it stood then (KISTS_WORD): a launch the kernel did not start after all comes back with a later count (ferros_sys::not_started), and only that one is said. Dropped once it is said.
    asked: Option<([u8; 32], u64)>,
    /// Why that kist did not start, or stopped after it started (ferros_kist::launch::why), for its circle (owner, 2026-11-11: Mahere tapped, "nothing opened", it looked stuck; then Mahere faulting at once, "no toast or anything"): the capsule, the reason, and whether its circle is open on it yet. Not yet: it waits for the plane at rest with nothing held (`show_fault`); then shown on the open circle until the circle closes.
    fault: Option<([u8; 32], u8, bool)>,
    /// Kists that started and then stopped abnormally (ferros_kist::launch::why::stopped: a fault, a panic, a kill from outside) while not the one asked last (owner, 2026-11-11: Mahere faulted at once, "no toast or anything"): each said once, as its circle is next tapped, before any launch (`tap_inner`). Dropped when the kernel no longer keeps it (that kist started again since).
    stopped: alloc::vec::Vec<([u8; 32], u8)>,
    /// The deck's drop targets and the drag they serve (targets.rs).
    drop: targets::Drop,
    /// Pucks the person stopped (targets.rs `stop`): never launched again by the map until the person taps their circle; each shows its name alone meanwhile.
    pucks_held: alloc::vec::Vec<[u8; 32]>,
    /// Kists whose last launch did not start because their capsule is not in this device's vault (the kernel's record, why `NOT_HERE`: a list restored from the fleet before its capsules came back). Never launched again by the map until the stower says a job for that capsule finished (a restore landed, a stow), never on a timer or a pass (owner's no-polling rule; the Pro, 2026-11-23: four pucks relaunched every 37 ms, each failure's bell the next launch's cause). Said once a kist as it comes. A tap is the person's own ask and still launches.
    absent: alloc::vec::Vec<[u8; 32]>,
    /// The puck launched last and answered "started", with the kists' bell as it stood before the ask, until its outcome comes (it is alive, or the kernel's record of it is newer than the ask): no other puck is launched meanwhile (`send_pucks`), and it is not taken for ended while it starts. So attest launches each puck once, one after another (the Pro, 2026-11-23: four pucks launched 10 times in 180 ms, each bell for one of them taking the others, still starting and not yet alive, for ended).
    puck_pending: Option<([u8; 32], u64)>,
    /// The kists' bell registered and the records the kernel kept before this map started counted (`kists_read`): no puck is launched before, since a launch's outcome is told apart from those older records by the bell's count (the Pro, 2026-11-23, measured: the map's first pass launched Tide with the bell still 0, an older record of Tide settled it at once, and Tide was launched again).
    kists_ready: bool,
    /// The kists' bell count of the newest record already taken (`kists_rang`): a record at or under it was said or passed over before.
    kists_read: u64,
    /// The one-shot ticket of the person's last gesture in a kist or on a puck (ferros_kist::ask; docs/KISTS.md "Asking at use"), with that kist's capsule: handed when a finger lands on the window of the app in front or on a puck, spent by the one question it lets thru. A gesture in another kist replaces it.
    ticket: Option<([u8; 32], ferros_kist::ask::Ticket)>,
    /// Where the gesture that handed the ticket landed: no control of the card it raises lies under it.
    ticket_at: (i64, i64),
    /// The question on the glass, if any (`Card`), the number its next one takes, and the row a finger pressed on it this session.
    qcard: Option<Card>,
    qcard_serial: u32,
    qcard_press: Option<CardRow>,
    /// The display's card events taken so far (wifi.rs `CARDS_N`).
    qcards_seen: u64,
    /// The kists alive as the kernel last said (ferros_sys::not_started::live, at each ring of the kists' bell), by capsule; None until it has (a kernel without op 2), when kist circles show no state.
    live: Option<alloc::vec::Vec<[u8; 32]>>,
    /// The kists the kernel keeps a record for (ferros_sys::not_started::list: a start that did not happen, or a stop by a fault, a panic or a kill from outside), by capsule: stopped on their circles until they start again, each with its reason (ferros_kist::launch::why) for its card on the Deck.
    ended: alloc::vec::Vec<([u8; 32], u8)>,
    /// Things waiting on the person, by kist capsule, with how many: a for-you glow, its reach growing with the count. Nothing adds to it yet: ferros has no notifications (owner, 2026-11-11: for you is "anything waiting on the person"), and whatever brings them sets the count here and calls `send_states`.
    waiting: alloc::vec::Vec<([u8; 32], u16)>,
    /// Each circle's state as last sent to the display (op 57: the glow's byte and the count), so a ring of the kists' bell sends only what changed; as long as the deck at the last send.
    sent: Vec<(u8, u16)>,
    /// Each circle's loading pie as last sent to the display (op 87, `send_pies`), so a ring of the stower's bell sends only what moved; as long as the deck at the last send.
    sent_pie: Vec<ferros_glow::pie::Shares>,
    /// The notes waiting on the person as the kernel last listed them (notes.rs, docs/NOTIFY.md), the newest one taken (its bell count: `notes_rang` acts on each once), and when the earliest deadline among them passes (counter ticks; the main loop's rest ends there and the list is read again).
    notes: Vec<notes::Rec>,
    notes_read: u64,
    notes_due: Option<u64>,
    /// The deck's resting view (owner, 2026-11-12: the reach is the view): the camera as the person last settled the deck; a circle whose disc meets it can notify, out of it is silent. A pan that does not settle changes nothing, and an open kist leaves it as it was.
    rest: Cam,
    /// The kists that tapped the motor since the person last looked at them: one tap a kist until then.
    tapped: Vec<[u8; 32]>,
    /// The Deck button's note as last sent (display op 66): the icon, the count in view (or the questions waiting), and its glow (ferros_glow: for you, or a question).
    helm_sent: (u8, u16, u8),
    /// The system's questions waiting on the person, oldest first, each with its note's number when the kernel took it (notes.rs `questions_sync`, docs/NOTIFY.md "System questions").
    questions: Vec<(notes::Question, Option<u8>)>,
    /// A live note on the screen (its source and number) and its words; the note a tap opens its kist at (`notes_front`), and one waiting for its kist's window to show.
    live_note: Option<([u8; 32], u8)>,
    /// The kist the live note came from, by its identity (developer, option): its circle is the one the live page is on, through an update that stows a new capsule for it while the note's source stays the capsule that posted it (`notes::live_circle`).
    live_kist: Option<([u8; 32], [u8; 32])>,
    live_words: Option<alloc::string::String>,
    /// The restart notes last seen on the about page, their words (notes.rs `notices_take`; docs/KERNEL.md "Restarts"): listed there until the next are seen or the map starts again.
    notices_shown: Vec<alloc::string::String>,
    opening: Option<u8>,
    open_pending: Option<([u8; 32], u8)>,
}

/// A fix as the GPS driver gives it (payloads/gps op 0 FIX): latitude and longitude in 2^-23 degrees. Its error estimate is the page's accuracy measure already (the driver's slot 1).
#[derive(Clone, Copy)]
struct GpsFix {
    lat: i32,
    lon: i32,
}

/// The radix of the device's base as the coordinates write it (`degrees_linear`, `degrees_dms`): ten, sixteen or twelve (a coordinate is a place, so DMS writes it linear too).
fn coord_radix(f: tatau::Fmt) -> u64 {
    match f.base {
        tatau::Base::Arabic => 10,
        tatau::Base::Hex => 1 << 4,
        tatau::Base::Dms => 12,
    }
}

/// `v` in the device's base at `width` digits or more: arabic and hex as Rust writes them, dozenal digit by digit in the style's glyphs or words (tatau's: words a space apart, none across the radix point, which the caller writes).
fn coord_digits(l: &mut Line, f: tatau::Fmt, v: u64, width: usize) {
    match f.base {
        tatau::Base::Arabic => {
            let _ = write!(l, "{v:0width$}");
        }
        tatau::Base::Hex => {
            let _ = write!(l, "{v:0width$X}");
        }
        tatau::Base::Dms => {
            // Least significant first. Twenty-four places hold any u64 in base twelve (eighteen digits) and every width asked here (two at most).
            let mut d = [0u8; 24];
            let (mut n, mut x) = (0, v);
            loop {
                d[n] = (x % 12) as u8;
                n += 1;
                x /= 12;
                if x == 0 && n >= width {
                    break;
                }
            }
            for i in (0..n).rev() {
                match f.style {
                    tatau::Style::Glyphs => {
                        let _ = l.write_char(char::from_u32(tatau::GLYPH_ZERO + d[i] as u32).unwrap_or('?'));
                    }
                    tatau::Style::Words => {
                        if i + 1 != n {
                            l.s(" ");
                        }
                        l.s(tatau::NAMES[d[i] as usize]);
                    }
                }
            }
        }
    }
}

/// The radix point in the device's base: a full stop in arabic and hex, tatau's `·` in dozenal.
fn coord_point(l: &mut Line, f: tatau::Fmt) {
    let _ = l.write_char(if f.base.dozenal() { tatau::POINT } else { '.' });
}

/// One of a fix's coordinates in degrees and a fraction of one (owner, 2026-11-10: "the dymaxion words, lat/lon decimal and dms all for display", and of the digits: "follow the base, yes"), in the device's base: arabic six places, hex five (16^5 near 10^6), dozenal six (12^6 near 3·10^6), each about a tenth of a metre or finer (the fix is in 2^-23 degrees, about a centimetre). The sign a minus in arabic and hex, tatau's arrows in dozenal (always shown, as DLS shows them).
fn degrees_linear(l: &mut Line, f: tatau::Fmt, v: i32) {
    let a = v.unsigned_abs() as u64;
    let radix = coord_radix(f);
    let places = if radix == 1 << 4 { 5 } else { 6 };
    let scale = radix.pow(places as u32);
    // The fraction's last digit, rounded at the half: 2^-23 degrees times the scale, plus half of 2^23, over 2^23. A coordinate is at most 180 degrees (below 2^31 in 2^-23 degrees) and the scale below 2^22, so the product stays below 2^53.
    let r = (a * scale + (1 << 22)) >> 23;
    if f.base.dozenal() {
        let _ = l.write_char(if v < 0 { tatau::DOWN } else { tatau::UP });
    } else if v < 0 {
        l.s("-");
    }
    coord_digits(l, f, r / scale, 1);
    coord_point(l, f);
    coord_digits(l, f, r % scale, places);
}

/// One of a fix's coordinates in degrees, minutes and seconds with its hemisphere (N S for a latitude, E W for a longitude), each number in the device's base (the sixty and sixty stay: they are the unit), seconds to one digit after the point (a tenth, a sixteenth or a twelfth of a second of arc: three metres or less).
fn degrees_dms(l: &mut Line, f: tatau::Fmt, v: i32, pos: char, neg: char) {
    let a = v.unsigned_abs() as u64;
    let radix = coord_radix(f);
    // Seconds of arc in units of one digit after the point, rounded: 2^-23 degrees times 3600 times the radix, plus half of 2^23, over 2^23 (below 2^31 · 2^16, no overflow).
    let t = (a * 3600 * radix + (1 << 22)) >> 23;
    coord_digits(l, f, t / (3600 * radix), 1);
    l.s("\u{b0} ");
    coord_digits(l, f, t / (60 * radix) % 60, 2);
    l.s("\u{2032} ");
    coord_digits(l, f, t / radix % 60, 2);
    coord_point(l, f);
    coord_digits(l, f, t % radix, 1);
    let _ = write!(l, "\u{2033} {}", if v < 0 { neg } else { pos });
}

impl Map {
    /// The kept tags read again (`tag_list_thread`, fgtw op 43): as the NFC page comes, and after an add or a remove.
    /// The page shows the rows when they come.
    fn tags_read(&mut self) {
        tag_ask(None);
    }

    /// An add that is waiting ended (cancelled, or its page gone): the NFC driver lets the held call go (op 10; a call to it from this thread is answered on the driver's next pass, a millisecond apart).
    fn tag_stop(&mut self) {
        TAG_ADD.store(0, core::sync::atomic::Ordering::Release);
        ferros_sys::wake(&TAG_ADD, 1);
        ferros_sys::nfc::tag_let_go(cap(self.grants, S_NFC));
    }

    /// Who is using right `right` now (ferros_sys::claim::users; owner, 2026-11-10: "we need to be able to see what kists are using each permission"): each claim's kist capsule, None for a system process (this page's own). At most sixteen: more than the page lists. Read at each draw of the pages that show it, one call; the kernel keeps nothing for the map to ask about later.
    fn users(&self, right: u64) -> Vec<Option<[u8; 32]>> {
        use ferros_sys::claim::REC;
        let mut buf = [0u8; REC << 4];
        let n = ferros_sys::claim::users(cap(self.grants, S_SETTINGS), right, &mut buf).unwrap_or(0);
        // WHY the min: the count is every claim, the buffer holds sixteen records.
        buf.chunks_exact(REC).take(n.min(1 << 4)).map(|r| (r[0] == 1).then(|| r[1..REC].try_into().unwrap())).collect()
    }

    /// A claimant as a person reads it: a kist by its name in their list, a system process as "settings" (the only one that claims today), a kist the list no longer names (a capsule updated while it ran) by its address's first bytes.
    fn user_name(&self, u: &Option<[u8; 32]>, l: &mut Line) {
        match u {
            None => {
                l.s(tr(Msg::Settings));
            }
            Some(c) => match self.kists.kists.iter().find(|k| &k.capsule == c) {
                Some(k) => {
                    l.s(&k.name);
                }
                None => {
                    let _ = write!(l, "G#{:02X}{:02X}{:02X}{:02X}", c[0], c[1], c[2], c[3]);
                }
            },
        }
    }

    /// A kist's want as its switch's label on the permissions and GPS pages: its name, "not asked yet" while unanswered; and whether it holds a claim on the right now (`users`), which the row shows as the for-you bead's 400 nm mark (owner, 2026-11-28: in place of the words "using now").
    fn want_label(&self, k: &ferros_kist::Kist, j: usize, using: &[Option<[u8; 32]>]) -> (Line, bool) {
        let used = k.wants[j].answer.is_some() && using.iter().any(|u| u.as_ref() == Some(&k.capsule));
        if k.wants[j].answer.is_none() {
            (say(Say::NotAskedYet(&k.name)), used)
        } else {
            let mut l = Line::new();
            l.s(&k.name);
            (l, used)
        }
    }

}

/// Whether the GPS page holds its claim, as the main loop last saw it (bit 0), counted in the bits above so each change is a new word (as `FLEET_PAGE`): `gps_watch` follows it.
static GPS_PAGE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// What `gps_watch` last read from the driver (`Map::gps_fix`'s meaning), under a sequence count (odd while it is written; it moves only when the driver's doorbell rang).
static GPS_SEQ: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static mut GPS_SNAP: Option<Option<GpsFix>> = None;
/// What the chip has sent, as `gps_watch` last read it with the fix (payloads/gps FIX bytes 33-37): its frames << 8 | their kinds; 0 before a driver answered, or from one that does not say. Written before the sequence moves, read as the page draws.
static GPS_HEARD: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// GPS's claims as the kernel writes them here at every change (SYS_CLAIM op 4, ferros_sys::claim::doorbell; fact 85's word): the permissions and GPS pages draw "using now" again when it moves, nothing asked on a timer.
static CLAIMS_WORD: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// The kists' bell as the kernel writes it here (SYS_NOT_STARTED op 1, ferros_sys::not_started::doorbell): its count moves when a kist launch init answered "started" did not start after all, or a kist that had not starts; the main loop then looks for the launch it asked (`kists_rang`), nothing asked on a timer.
static KISTS_WORD: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// The questions' bell's word (ferros_sys::claim::asks_doorbell): a count, one more each time a kist puts a question (docs/KISTS.md "Asking at use").
static ASKS_WORD: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// The kernel's bells (ferros_sys::bell, SYS_BELL): each link's change count in LINKS' order (its measures, tracks and detail), then the facts' (`ferros_sys::BELL_FACTS`: the battery, the processes, the vault's keys, the chip's heat), written here by the kernel at every change. The main loop draws the page that shows one again when it moves, nothing asked on a timer (owner, 2026-11-10: "1s poll can desync too").
static BELLS: [core::sync::atomic::AtomicU64; ferros_sys::BELL_FACTS as usize + 1] = [const { core::sync::atomic::AtomicU64::new(0) }; ferros_sys::BELL_FACTS as usize + 1];
/// The console's bell (`ferros_sys::BELL_CONSOLE`): the kernel writes the console's write position into it at every change, so the Log page draws again as lines come.
static CONSOLE_BELL: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// The Log page's place in the console: the position its text runs to, moved by the kernel at each read (`ferros_sys::console_since`).
static LOG_AT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// `gps_watch`'s copy published under `GPS_SEQ`.
fn gps_publish(v: Option<Option<GpsFix>>) {
    use core::sync::atomic::Ordering;
    GPS_SEQ.fetch_add(1, Ordering::AcqRel);
    unsafe { *(&raw mut GPS_SNAP) = v };
    GPS_SEQ.fetch_add(1, Ordering::AcqRel);
}

/// The GPS page's doorbell on a thread of its own (owner, 2026-11-10: "Needs a doorbell on the driver's fix counter, for sure. 1s poll can desync too"): while the page holds its claim, the driver's WATCH (thru the kernel, ferros_sys::claim::gps_watch) is held until its fixes or fix messages move, then its fix is read (FIX) and published. A driver still replaying, or not started yet, takes the watch when it first receives, so "starting" turns into the fix with nothing asked again. Refused, or the driver gone while it held the watch (it is not started again while the claim stands), the page shows "starting" and the thread sleeps until the page changes. Until then the main loop asked the fix once a second.
extern "C" fn gps_watch(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let settings = cap(grants, S_SETTINGS);
    // The driver's change count last seen; u32::MAX at each new claim, so the first watch is answered as soon as a driver receives it.
    let mut count = u32::MAX;
    loop {
        let v = GPS_PAGE.load(Ordering::Acquire);
        if v & 1 == 0 {
            count = u32::MAX;
            ferros_sys::wait_world(&GPS_PAGE, v, 0);
            continue;
        }
        match ferros_sys::claim::gps_watch(settings, count) {
            Some(c) => {
                count = c;
                // The fix, then the chip's frames and their kinds (38 bytes; a driver older than 2026-11-11 sends the 33 of the fix alone).
                let mut r = [0u8; 38];
                let n = ferros_sys::claim::gps_ask(settings, 0, &mut r);
                let at = |k: usize| i32::from_le_bytes([r[k], r[k + 1], r[k + 2], r[k + 3]]);
                GPS_HEARD.store(if n != ferros_sys::ERR && n >= 38 { (at(33) as u32 as u64) << 8 | r[37] as u64 } else { 0 }, Ordering::Release);
                gps_publish(if n == ferros_sys::ERR || n < 33 {
                    None
                } else if r[0] == 0 {
                    Some(None)
                } else {
                    Some(Some(GpsFix { lat: at(9), lon: at(13) }))
                });
            }
            None => {
                gps_publish(None);
                count = u32::MAX;
                ferros_sys::wait_world(&GPS_PAGE, v, 0);
            }
        }
    }
}

/// The copy `gps_watch` last published and its sequence count, read whole (again if it was being written); None when it has not moved from `seen`.
fn gps_take(seen: u32) -> Option<(u32, Option<Option<GpsFix>>)> {
    use core::sync::atomic::Ordering;
    loop {
        let s0 = GPS_SEQ.load(Ordering::Acquire);
        if s0 == seen {
            return None;
        }
        let v = unsafe { *(&raw const GPS_SNAP) };
        if s0 & 1 == 0 && GPS_SEQ.load(Ordering::Acquire) == s0 {
            return Some((s0, v));
        }
    }
}

/// The clock page's zone picker (owner, 2026-11-10: "auto/manual zone, picker, all that"): every zone's id as the kernel lists them (SYS_ZONE op 6, the zones document's order), browsed by region (the IANA id's first part: America, Europe, …) then by place. No typing: the map has no keyboard of its own (the attest screen hosts the one there is), so a list it is.
struct ZonePick {
    /// The list as the kernel gave it: each id its length, a byte, then its bytes.
    raw: Vec<u8>,
    /// Each id's place in `raw`: (start, length), in the list's order.
    ids: Vec<(usize, usize)>,
    /// The regions, in alphabetical order, each once.
    regions: Vec<(usize, usize)>,
    /// The region open, an index into `regions`; None: the regions are shown.
    region: Option<usize>,
}

impl ZonePick {
    /// The picker from the kernel's list; None when there is none (the zones document not on this device, or not read yet).
    fn load() -> Option<ZonePick> {
        let mut raw = alloc::vec![0u8; 1 << 13];
        let mut n = ferros_sys::zone::list(&mut raw);
        if n > raw.len() {
            raw = alloc::vec![0u8; n];
            n = ferros_sys::zone::list(&mut raw);
        }
        // WHY the second bound: the kernel answers the list's whole length, which can pass the buffer; read whole or not at all (a list cut short would end inside an id).
        if n == 0 || n > raw.len() {
            return None;
        }
        raw.truncate(n);
        let mut ids = Vec::new();
        let mut at = 0;
        while at < raw.len() {
            let len = raw[at] as usize;
            ids.push((at + 1, len));
            at += 1 + len;
        }
        let mut p = ZonePick { raw, ids, regions: Vec::new(), region: None };
        let mut regions: Vec<(usize, usize)> = Vec::new();
        for k in 0..p.ids.len() {
            let r = p.region_of(k);
            if !regions.iter().any(|&(s, l)| &p.raw[s..s + l] == r.as_bytes()) {
                let (s, _) = p.ids[k];
                regions.push((s, r.len()));
            }
        }
        regions.sort_by(|a, b| p.raw[a.0..a.0 + a.1].cmp(&p.raw[b.0..b.0 + b.1]));
        p.regions = regions;
        Some(p)
    }

    fn id(&self, k: usize) -> &str {
        let (s, l) = self.ids[k];
        core::str::from_utf8(&self.raw[s..s + l]).unwrap_or("")
    }

    /// An id's region: its part before the first `/` (the whole id when it has none).
    fn region_of(&self, k: usize) -> &str {
        let id = self.id(k);
        id.split('/').next().unwrap_or(id)
    }

    fn region(&self, r: usize) -> &str {
        let (s, l) = self.regions[r];
        core::str::from_utf8(&self.raw[s..s + l]).unwrap_or("")
    }

    /// The zones of region `r`, in alphabetical order of their places.
    fn places(&self, r: usize) -> Vec<usize> {
        let name = self.region(r);
        let mut v: Vec<usize> = (0..self.ids.len()).filter(|&k| self.region_of(k) == name).collect();
        v.sort_by(|&a, &b| self.id(a).cmp(self.id(b)));
        v
    }
}

/// A zone's id as a person reads it: the place without its region, its parts joined by commas and its underscores spaces ("America/Argentina/Buenos_Aires" → "Argentina, Buenos Aires"). The page's lines are short: written into a Line.
fn zone_words(l: &mut Line, id: &str, with_region: bool) {
    let mut parts = id.split('/');
    if !with_region && id.contains('/') {
        parts.next();
    }
    for (k, part) in parts.enumerate() {
        if k > 0 {
            l.s(", ");
        }
        for (j, piece) in part.split('_').enumerate() {
            if j > 0 {
                l.s(" ");
            }
            l.s(piece);
        }
    }
}

impl Map {
    /// Circle `i` as the scene draws it: settings first (the ferros mark), then each stowed kist, its name its label and its icon the one its capsule carries, by the slot the display holds it in (`send_icons`), or none while the display does not hold it.
    fn spec(&self, i: usize) -> Spec<'_> {
        if i == 0 {
            let c = &CIRCLES[0];
            return Spec { label: c.label, ring: c.ring, lit: c.lit, share: c.share, icon: c.icon };
        }
        let name = self.kists.kists[i - 1].name.as_str();
        let icon = match puck_icon(&self.kists.kists, i - 1) {
            Some(w) => w,
            None => self.deck.circles.get(i).and_then(|c| c.icon).and_then(|h| self.icon_slots.iter().find(|s| s.0 == h)).map_or(0, |s| s.1),
        };
        Spec { label: name, ring: 1, lit: 0, share: KIST_SHARE, icon }
    }

    /// The deck's circles for `n` circles of the person's list as it is now, each at the origin at its share's radius, upright: settings, then each kist as its thing (a puck's kind when it is one), with its icon from the stower's index.
    fn fresh_deck(&self, n: usize) -> Deck {
        let mut d = Deck { circles: Vec::with_capacity(n) };
        d.circles.push(deck::Circle::new(CircleId::Settings, radius_of(CIRCLES[0].share)));
        for k in self.kists.kists.iter().take(n - 1) {
            let t = k.thing();
            let mut c = deck::Circle::new(if k.is_puck() { CircleId::Puck(t) } else { CircleId::Kist(t) }, radius_of(KIST_SHARE));
            c.icon = self.icons.iter().find(|(x, _)| *x == t).map(|(_, h)| *h);
            d.circles.push(c);
        }
        d
    }

    fn label(&self, i: usize) -> &str {
        self.spec(i).label
    }

    /// The kist behind circle `i` (none for settings).
    fn kist(&self, i: usize) -> Option<&ferros_kist::Kist> {
        i.checked_sub(1).and_then(|k| self.kists.kists.get(k))
    }

    /// The person's list read again (another device of theirs may have answered, or a stow added a kist), less what this device leaves off its deck (an unstow "this device only", `ferros_kist::Hidden`); false when it could not be read (nobody present), the copy kept as it was.
    /// Called only by `refresh_circles` and `reload_arrangement`, which make the circles match the list it read: kist circle i is `kists.kists[i - 1]` (`spec`), so a list read alone, shorter than the deck, leaves a circle for a kist gone (the Pro, 2026-11-21: the map panicked in `spec`, the list 9 kists and the deck more circles, after the owner unstowed four pucks).
    fn reload_kists(&mut self) -> bool {
        match ferros_kist::store::read_here(cap(self.grants, S_KIST_LIST)) {
            Some(k) => {
                // Why a kist stopped (`fault`) is kept by its capsule, and an update stows a new capsule for the same kist (its developer and option): the reason moves to the new one, so an open circle goes on saying why that kist stopped.
                // Until 2026-11-22 it stayed on the old capsule: Lumis's circle, open on why the stored 0.2.53 stopped, matched no fault once 0.2.55 was stowed under it and fell thru to the first-start question with nothing to ask ("asks for, once; change it later in settings" and start, no switch), which read as its answers lost.
                if let Some(f) = self.fault.as_mut() {
                    let who = self.kists.kists.iter().find(|x| x.capsule == f.0).map(|x| (x.developer, x.option));
                    if let Some(now) = who.and_then(|(d, o)| k.kists.iter().find(|x| x.developer == d && x.option == o)) {
                        f.0 = now.capsule;
                    }
                }
                // An update (the same kist, its developer and option, under a new capsule), stowed here or come from the person's other devices: its running copy killed and the new one launched, no warning (owner, 2026-11-27: "No warning, kill it, then launch it again. The entire design needs to be killswitch ready, kists and pucks included"). Init's OP_RELAUNCH with the new capsule: the kernel kills the live process of its name and launches the list's entry, and does nothing for a kist not running.
                let updated: Vec<[u8; 32]> = k.kists.iter().filter(|n| self.kists.kists.iter().any(|o| o.developer == n.developer && o.option == n.option && o.capsule != n.capsule)).map(|n| n.capsule).collect();
                self.kists = k;
                self.icons = read_icons(self.grants);
                for c in updated {
                    let mut m = [0u8; 33];
                    m[0] = ferros_kist::launch::OP_RELAUNCH;
                    m[1..].copy_from_slice(&c);
                    let mut r = [0u8; 1];
                    call(cap(self.grants, S_LAUNCH), &m, &mut r);
                    console(self.grants, b"map: a kist updated: init asked to relaunch it on the new capsule (nothing when it was not running)\n");
                }
                true
            }
            None => false,
        }
    }

    /// The person's list read again, and the kist circles made to match it when a kist came or went (a stow over the bridge, one on another of their devices): placed afresh by the seeded fit, each kept place winning, then the scene sent again.
    fn refresh_circles(&mut self) {
        let was = self.placed();
        // Each circle's icon and name as the display has them: a kist stowed over itself (the clock's version 1, a puck, over its version 0, a plain kist) keeps the count and changes the icon.
        let looks: Vec<(u8, alloc::string::String)> = (0..self.deck.n()).map(|i| { let s = self.spec(i); (s.icon, alloc::string::String::from(s.label)) }).collect();
        if !self.reload_kists() {
            return;
        }
        // Settings, then a circle for every kist in the list.
        let n = 1 + self.kists.kists.len();
        let fresh = self.fresh_deck(n);
        // The same circles (each the same thing, of the same kind, showing the same icon): placed where they stand.
        if n == self.deck.n() && fresh.circles.iter().zip(&self.deck.circles).all(|(a, b)| a.id == b.id && a.icon == b.icon) {
            self.send_icons();
            // As many circles, the same things: the scene again when any circle looks different (its icon's slot or its name; 2026-11-18 on the 8a, the clock puck stowed over the clock kist stayed a plain circle and never drew), else its state alone, drawn with the next frame.
            if (0..n).any(|i| { let s = self.spec(i); looks[i].0 != s.icon || looks[i].1 != s.label }) {
                self.send_scene();
                self.draw();
            } else if self.send_states(false) && !self.app_front {
                // A frame after the glows, as wherever else they are sent: the display draws nothing again from its last frame once states have come (op 57 empties it, display `LAST_FRAME`), so without one a puck's squares never reached the glass until the next touch (the 8a, 2026-11-18).
                self.draw();
            }
            // A puck may hold another place in the list now: the bindings sent again, a new one launched.
            self.send_pucks();
            return;
        }
        // A deck the person has not moved, its camera still the fit of the circles it had (`deck_fit`, as a start with no view kept leaves it), is fitted to the circles it has now: a circle that comes is on the glass.
        // Until 2026-12-18 the camera stayed, and on a deck of the settings circle alone, which fills the glass, every kist stowed landed off it (the demo build's page, whose kists are stowed after its map starts).
        // Since 2026-12-19 such a deck is packed into the screen (`pack_deck`; owner: "and do pack to fit"), and one still where the last such pack put it is packed again.
        let own = self.view == View::Map && (self.cam == self.deck_fit() || self.seeded.is_some_and(|p| self.target.unwrap_or(self.cam) == p));
        self.place_circles(n, &was);
        if own && !self.app_front {
            self.pack_deck();
            self.seeded = self.target;
            // The deck's own pack and no gesture of the person's: Back's tap has no step for it.
            self.undo.gesture = false;
            self.undo.pack = false;
            self.undo_forget_rest();
        } else if own {
            self.cam = self.deck_fit();
            self.rest = self.cam;
        }
        // A frame after the scene, as wherever else one is sent: the display draws nothing again from a frame older than its scene (its ops 12 and 13 empty the last deck frame, 2026-12-13), so without one the circle that came would wait for the next touch and the pucks' squares with it.
        if !self.app_front {
            self.draw();
        }
    }

    /// The person's kists and arrangement read again after the identity service wrote them from their fleet (payloads/fgtw space.rs: a reset device getting its deck back, a move made on another of their devices): every circle placed afresh, each kept place winning, the view as kept, then the scene sent again.
    fn reload_arrangement(&mut self) {
        let was = self.placed();
        if !self.reload_kists() {
            return;
        }
        // Settings, then a circle for every kist in the list.
        let n = 1 + self.kists.kists.len();
        self.place_circles(n, &was);
        let viewed = self.load_view();
        if viewed {
            // The camera is the kept view now: a view saved before a puck was centred is gone with the one it was saved from.
            self.puck_view = None;
            self.send_scene();
        }
        // The camera to the display too: until 2026-11-22 only the scene went, and the display went on showing the old camera over the new places (and hit-tested taps the map read under the new one) until something else drew.
        if !self.app_front {
            self.draw();
        }
        if DEV {
            ferros_sys::console_flash(self.grants, alloc::format!("map: the arrangement read again from the identity space: A#{n} circles, the view {}", if viewed { "kept" } else { "none" }).as_bytes());
        }
    }

    /// Each circle on the deck now, by what it is, and its place: taken before the person's list is read again, which may change which kist each index is.
    fn placed(&self) -> Vec<(CircleId, deck::Place)> {
        self.deck.circles.iter().map(|c| (c.id, c.place())).collect()
    }

    /// `n` circles placed by the seeded fit, a circle already on the deck (`was`, by what it is) where it stands, each kept place winning (`load_places_near`), pushed apart, and the scene sent. Until 2026-11-12 every circle went back to its seed first, so one the vault kept no place for jumped (owner, on the 8a: "sometimes that ferros logo just BOOP!": the settings circle, its place taken out of the vault by the fleet's sync, sent off the deck at its last size whenever the fleet wrote).
    fn place_circles(&mut self, n: usize, was: &[(CircleId, deck::Place)]) {
        self.deck = self.fresh_deck(n);
        // Each circle at its seeded size and turn (`seeded`); a place kept for it, below, has its own of both.
        for c in self.deck.circles.iter_mut() {
            let (size, turn) = seeded(&c.id);
            c.r = (c.r * size) >> 10;
            c.turn = turn;
        }
        // WHY: a circle open when the deck shrank (its kist unstowed on another device) is no circle now; the deck shows instead of an index past the circles.
        if matches!(self.view, View::Open(i) if i >= n) {
            self.view = View::Map;
        }
        let rs: Vec<i64> = self.deck.circles.iter().map(|c| c.r).collect();
        let (mut xs, mut ys) = (alloc::vec![0i64; n], alloc::vec![0i64; n]);
        place(&rs, &mut xs, &mut ys);
        for (c, (x, y)) in self.deck.circles.iter_mut().zip(xs.iter().zip(&ys)) {
            c.at = deck::At { x: x << 8, y: y << 8 };
        }
        // The vault's places win; a circle it keeps none for that is already on the deck stays where it stands; a new one (a kist just stowed) goes with the settings circle, about which the seeds are laid.
        let mut held = self.load_places();
        for i in 0..n {
            if !held[i] {
                if let Some((_, p)) = was.iter().find(|(id, _)| id.same(&self.deck.circles[i].id)) {
                    self.deck.circles[i].set_place(p);
                    held[i] = true;
                }
            }
        }
        self.size_unkept(&held);
        self.with_settings(&held);
        self.push_apart(None);
        self.send_scene();
        // Placed afresh: the undo's next step starts from the deck as the next touch finds it, not from before this (undo.rs).
        self.undo_forget_rest();
    }

    /// Every circle not in `held` (one a circle, true where its place was kept) sized as the median of the kept ones, and a kept one smaller than that by more than the ratio grown to it.
    fn size_unkept(&mut self, held: &[bool]) {
        let n = self.deck.n();
        let mut rs: Vec<i64> = (0..n).filter(|&i| held[i]).map(|i| self.deck.circles[i].r).collect();
        if rs.is_empty() {
            return;
        }
        rs.sort_unstable();
        let m = rs[rs.len() / 2];
        for i in 0..n {
            if !held[i] {
                // Its seeded share of the median (`seeded`), as a deck with nothing kept has its seeded share of the radius every circle starts at.
                self.deck.circles[i].r = (m * seeded(&self.deck.circles[i].id).0) >> 10;
            } else if self.deck.circles[i].r * RADIUS_RATIO < m {
                self.deck.circles[i].r = m;
            }
        }
    }

    /// The places kept by hand (`load_places`), then every circle still at its seeded place moved with the settings circle: the seeded fit is about the settings circle at the origin, and a kist circle stowed after the person moved settings would otherwise land far from it, off the view they keep.
    fn load_places_near(&mut self) -> usize {
        let kept = self.load_places();
        self.size_unkept(&kept);
        self.with_settings(&kept);
        kept.iter().filter(|&&k| k).count()
    }

    /// Every circle not in `held` (one a circle) still at its seed, which is laid about the settings circle at the origin: moved by where settings stands now.
    fn with_settings(&mut self, held: &[bool]) {
        let (dx, dy) = (self.deck.circles[0].at.x, self.deck.circles[0].at.y);
        for i in 1..self.deck.n() {
            if !held[i] {
                self.deck.circles[i].at.x += dx;
                self.deck.circles[i].at.y += dy;
            }
        }
    }

    /// The person's list written whole, after a change of theirs (an answer, a default); the console says when the vault did not take it. The map's copy lacks what this device leaves off its deck, so the change goes into the list as the vault holds it: the defaults, and each answer of every kist the map shows; a kist left off here keeps its own.
    fn save_kists(&self) -> bool {
        let c = cap(self.grants, S_KIST_LIST);
        let ok = match ferros_kist::store::read(c) {
            Some(mut whole) => {
                whole.defaults = self.kists.defaults;
                for k in &self.kists.kists {
                    if let Some(w) = whole.kists.iter_mut().find(|w| w.developer == k.developer && w.option == k.option) {
                        w.wants = k.wants.clone();
                    }
                }
                ferros_kist::store::write(c, &whole, ferros_detail::eagle_now())
            }
            None => false,
        };
        if !ok {
            console(self.grants, b"map: the vault did not take the person's kists\n");
        } else {
            ring_copy();
        }
        ok
    }

    /// A kist's "may ask me again" as the person just chose it, into their list (docs/KISTS.md "Asking again"): the list read whole from the vault, that kist's alone set, and written, so nothing else the map holds of the list is written with it. True when the vault took it; the identity service is rung to carry it to the person's space.
    fn save_again(&self, developer: &[u8; 32], option: &[u8; 32], again: (bool, i64)) -> bool {
        let c = cap(self.grants, S_KIST_LIST);
        let ok = ferros_kist::store::read(c).is_some_and(|mut whole| match whole.kists.iter_mut().find(|w| w.developer == *developer && w.option == *option) {
            Some(w) => {
                w.again = Some(again);
                ferros_kist::store::write(c, &whole, ferros_detail::eagle_now())
            }
            None => false,
        });
        if !ok {
            console(self.grants, b"map: the vault did not take the person's kists\n");
        } else {
            ring_copy();
        }
        ok
    }

    /// Ask init to launch kist circle `i`'s kist (KISTS.md): the map holds none of its rights. Init's answer (ferros_kist::launch). A puck is launched like any kist and is never brought to the front (docs/PUCKS.md). Answered "started", the kist is remembered with the kists' bell as it stands (`asked`): the kernel may yet not start it, and then its circle says why.
    fn launch(&mut self, i: usize) -> u8 {
        let Some(k) = self.kist(i) else { return ferros_kist::launch::NOT_STOWED };
        let puck = k.is_puck();
        let mut m = [0u8; 33];
        m[0] = ferros_kist::launch::OP_LAUNCH;
        m[1..].copy_from_slice(&k.capsule);
        let mut r = [ferros_kist::launch::REFUSED, 0, 0, 0];
        // The bell as it stands before the ask: the kernel's job may fail before init's answer is back here.
        let bell = KISTS_WORD.load(core::sync::atomic::Ordering::Acquire);
        let n = call(cap(self.grants, S_LAUNCH), &m, &mut r);
        // Running on a surface (init's RUNNING with the surface and its generation): its window to the front instead of a second copy (owner, 2026-11-11: a running kist's circle tapped "brings it to the front").
        let raised = r[0] == ferros_kist::launch::RUNNING && n == 3 && ferros_sys::window::front(self.display, r[1], r[2]);
        let mut l = Line::new();
        let _ = write!(l, "map: launch {}: {}{}", k.name, match r[0] { 0 => "starting", 1 if raised => "running, brought to the front", 1 => "running", 2 => "asking first", 3 => "not stowed", 5 => "the list is not readable", _ => "refused" }, if r[0] == 1 && !raised && !puck { alloc::format!(" (surface A#{} generation A#{}, answer A#{n} bytes; the display did not bring it to the front)", r[1], r[2]) } else { alloc::string::String::new() });
        // In the flash log: a launch is a tap, and the console ring is mostly the display's own lines (2026-11-20, finding why a re-attached app did not come back).
        ferros_sys::console_flash(self.grants, l.as_str().as_bytes());
        let capsule = k.capsule;
        // A puck is never in front and never opened (docs/PUCKS.md): it is up or not, nothing more; a puck that did not start is said on its card as a kist's is.
        if puck {
            if r[0] == ferros_kist::launch::STARTED || r[0] == ferros_kist::launch::RUNNING {
                if !self.pucks_up.contains(&capsule) {
                    self.pucks_up.push(capsule);
                }
            }
            if r[0] == ferros_kist::launch::STARTED {
                // WHY the max: a record the map has read already is no outcome of this ask, whatever the bell said before it.
                self.puck_pending = Some((capsule, bell.max(self.kists_read)));
            }
            return r[0];
        }
        if r[0] == ferros_kist::launch::STARTED {
            self.asked = Some((capsule, bell));
            self.fault = None;
        }
        // Started or running, it is the kist in front (or about to be, once its window shows): the head of the recent kists.
        if r[0] == ferros_kist::launch::STARTED || r[0] == ferros_kist::launch::RUNNING {
            self.recent.retain(|c| *c != capsule);
            self.recent.insert(0, capsule);
            self.front_kist = Some(capsule);
        }
        if raised {
            self.app_front = true;
        }
        // In front, the person is looking at it: its notes cleared, and told which one a tap opened it at (notes.rs `notes_front`; owner, 2026-11-12: "when tapping on Photon it clears it and resumes regular 500nm").
        if r[0] == ferros_kist::launch::STARTED || raised {
            self.notes_front(capsule, raised);
        } else {
            self.opening = None;
        }
        r[0]
    }

    /// The kist circle holding `capsule`, if it is still stowed.
    fn circle_of(&self, capsule: &[u8; 32]) -> Option<usize> {
        (1..self.deck.n()).find(|&i| self.kist(i).is_some_and(|k| k.capsule == *capsule))
    }

    /// Deck (WINDOWS.md "The helm"; owner, 2026-11-11: "Home backgrounds the kist so depending on how it was designed, like Photon, it doesn't die but it stops rendering everything and stops playing anything except for notifications"): the app in front behind (display op 60, the app told so); the map is on the glass as it was left once it draws (`draw`, or the caller's own frame). Whether an app went behind.
    fn send_behind(&mut self, draw: bool) -> bool {
        let Some((k, g)) = ferros_sys::window::behind(self.display) else { return false };
        let mut l = Line::new();
        let _ = write!(l, "map: deck: the window on surface {k} (generation {g}) behind\n");
        console(self.grants, l.as_str().as_bytes());
        self.app_front = false;
        self.front_kist = None;
        if draw {
            self.draw();
        }
        true
    }

    /// A console circle's page by its zone's id (`dash_page`), dragged toward the centre or tapped still (a radio's by its tap alone, its drag down being its switch), whatever is in front (owner, 2026-11-12: "The console slide to center should work with anything open..."): an app in front goes behind first, as deck's tap sends it, and the settings circle opens on the page over the map as it was left.
    /// Until then a kist in front took the gesture to nothing (the pages live on the plane, and the map stood aside), altho the touch was the console's from its landing (op 41 gave its zone, op 27 told the app the point was not its own).
    fn dash_open(&mut self, id: u8) {
        if self.app_front && !self.send_behind(false) {
            // None went behind: the app ended since the map last looked, and the map has the glass (as back's tap finds it).
            self.app_front = false;
            self.front_kist = None;
        }
        self.show_page(dash_page(id));
    }

    /// Back's swipe (owner, 2026-11-11: "flip to the previous kist (this one to the background)"): the kist before the one in front, or with the map on the glass the last kist in front, launched as a tap on its circle would (init's RUNNING brings its window to the front; one that ended since starts again). The one in front goes behind first. A kist unstowed since is passed over.
    fn flip(&mut self) -> &'static str {
        let skip = if self.app_front { self.front_kist } else { None };
        loop {
            let Some(c) = self.recent.iter().copied().find(|c| Some(*c) != skip) else { return "map: back: no other kist to flip to" };
            let Some(i) = self.circle_of(&c) else {
                self.recent.retain(|x| *x != c);
                continue;
            };
            // The one in front behind first, the map not drawn: the next window is raised in the same breath, so the glass goes from one kist to the other. Not raised (starting again, or refused), the map draws until the kist's window shows.
            if self.app_front {
                self.send_behind(false);
            }
            let said = match self.launch(i) {
                ferros_kist::launch::RUNNING => "map: back: flipped to the kist before",
                ferros_kist::launch::STARTED => "map: back: the kist before starting again",
                _ => "map: back: the kist before could not come to the front",
            };
            if !self.app_front {
                self.draw();
            }
            return said;
        }
    }

    /// A gesture of the person's landed in the kist `capsule` (its window in front, or its puck): one ticket for it, whatever was held before.
    fn gesture(&mut self, capsule: [u8; 32]) {
        let mut t = ferros_kist::ask::Ticket::default();
        t.hand();
        self.ticket = Some((capsule, t));
        self.ticket_at = self.land;
    }

    /// A question put: the kist's permission card raised over its window (docs/KISTS.md "Asking at use"), its switches as the person left them, the right asked now first. False when it cannot be shown (the kist has no window, or the display refused the card): the question is then unanswered.
    fn qcard_open(&mut self, ki: usize, right: u8, surface: u8, generation: u8) -> bool {
        // A puck's question is the deck's own page, not this layer; until that is built it is unanswered.
        if surface == 0xFF {
            return false;
        }
        let k = &self.kists.kists[ki];
        let on = k.wants.iter().enumerate().fold(0u64, |m, (j, w)| m | (w.answer.is_some_and(|a| a.0) as u64) << j);
        self.qcard_serial += 1;
        self.qcard = Some(Card { capsule: k.capsule, developer: k.developer, option: k.option, right, surface, generation, serial: self.qcard_serial, on, again: k.asks_again(), cx: 0, cy: 0, r: 0, rows: Vec::new(), shown: false, armed: false });
        self.qcard_press = None;
        if self.qcard_draw() {
            return true;
        }
        self.qcard = None;
        false
    }

    /// The card drawn, or drawn again after a switch turned: one batch, the display's op 103 naming its region and its window, then the card's controls front to back and its ground last. The region is the square about the card's disc. False when the display refused it or the kist left the list; the card is then no longer held.
    fn qcard_draw(&mut self) -> bool {
        let Some(mut c) = self.qcard.take() else { return false };
        let Some(k) = self.kists.kists.iter().find(|k| k.developer == c.developer && k.option == c.option).cloned() else { return false };
        // The page's unit as an open page takes it (`page_frame`): a 48th of the width, by the person's scale.
        let uq = ((self.w << 8) as f32 / 48. * libm::exp2f(ferros_sys::ui_scale() as f32 / 64.)) as i64;
        let uu = |n: i64, d: i64| n * uq / (d << 8);
        // The asked wants, the one asked now first.
        let mut order: Vec<usize> = (0..k.wants.len()).filter(|&j| k.wants[j].asked()).collect();
        order.sort_by_key(|&j| k.wants[j].right != c.right);
        let pitch = uu(7, 2);
        let h = uu(4, 1) + order.len() as i64 * pitch + uu(3, 1) + uu(4, 1);
        // The disc: seven sixteenths of the width its radius, or two thirds of the rows' height when they are taller than that holds. WHY the max: a layout rule between two sizes of the map's own, no bound on anything read.
        let r = (self.w * 7 / 16).max(h * 2 / 3);
        let (cx, mut cy) = (self.w / 2, self.h / 2);
        // No control lies under the tap that raised it (docs/KISTS.md): a card that would cover where that finger landed stands below it, or above when there is no room below.
        let (lx, ly) = self.ticket_at;
        if (lx - cx).abs() <= r && (ly - cy).abs() <= r {
            cy = if ly + 2 * r < self.h { ly + r } else { ly - r };
        }
        let mut b = Batch::new();
        let mut m = [0u8; 15];
        m[0] = ferros_sys::window::OP_CARD;
        // The region is laid out from the glass's own size; one that leaves the glass is refused by the display, never drawn.
        m[1..3].copy_from_slice(&((cx - r) as i16).to_le_bytes());
        m[3..5].copy_from_slice(&((cy - r) as i16).to_le_bytes());
        m[5..7].copy_from_slice(&((2 * r) as u16).to_le_bytes());
        m[7..9].copy_from_slice(&((2 * r) as u16).to_le_bytes());
        m[9] = c.surface;
        m[10] = c.generation;
        m[11..15].copy_from_slice(&c.serial.to_le_bytes());
        b.op(&m);
        let mut y = cy - h / 2 + uu(2, 1);
        b.text(cx, y, uu(2, 1) as u16, white(), 1, &k.name);
        y += uu(4, 1);
        c.rows.clear();
        let lk = look::look(look::Family::Device);
        for &j in &order {
            let w = &k.wants[j];
            let on = c.on >> j & 1 == 1;
            let now = w.right == c.right;
            let (sw, colours, tick) = mark_look(uu(5, 4), lk.accent);
            // The right asked now reads white; the ones it may ask for later grey until they are on.
            b.mark(50, cx, y - uu(1, 2), uu(5, 4), uu(1, 1), sw, on as u8 | ((on && tick) as u8) << 1, [colours[0], colours[1], if now || on { white() } else { grey() }, colours[3]], right_name(w.right as usize));
            b.text(cx, y + uu(3, 2), uu(7, 8) as u16, dim(), 1, &w.reason);
            c.rows.push((y - uu(2, 1), y + uu(3, 2), CardRow::Want(j as u8)));
            y += pitch;
        }
        let (sw, colours, tick) = mark_look(uu(1, 1), lk.accent);
        b.mark(50, cx, y - uu(1, 2), uu(1, 1), uu(1, 1), sw, c.again as u8 | ((c.again && tick) as u8) << 1, [colours[0], colours[1], if c.again { white() } else { grey() }, colours[3]], tr(Msg::MayAskAgain));
        c.rows.push((y - uu(3, 2), y + uu(1, 1), CardRow::Again));
        y += uu(7, 2);
        let plain = ferros_sys::theme::current().button[0];
        b.button(cx, y - uu(1, 2), uu(10, 1), uu(2, 1), uu(3, 2), [if self.qcard_press == Some(CardRow::Ok) { plain } else { lk.control }, lk.rim, lk.ground, white()], tr(Msg::Ok));
        c.rows.push((y - uu(2, 1), y + uu(1, 1), CardRow::Ok));
        b.disc(cx, cy, r, lk.ground);
        (c.cx, c.cy, c.r) = (cx, cy, r);
        let mut reply = [0xFFu8; 4];
        call(self.display, &b.b, &mut reply);
        if reply[0] != 0 {
            let mut l = Line::new();
            let _ = write!(l, "map: the display refused the card over {} (status {}): its question is unanswered\n", k.name, reply[0]);
            console(self.grants, l.as_str().as_bytes());
            ferros_sys::claim::settle(cap(self.grants, S_SETTINGS), &c.capsule);
            return false;
        }
        self.qcard = Some(c);
        true
    }

    /// The card taken down by the map (an op 103 of no size) and its question settled, so the kist hears an end on its own bell. Nothing with no card held.
    fn qcard_close(&mut self) {
        let Some(c) = self.qcard.take() else { return };
        let mut b = Batch::new();
        let mut m = [0u8; 15];
        m[0] = ferros_sys::window::OP_CARD;
        m[9] = c.surface;
        m[10] = c.generation;
        m[11..15].copy_from_slice(&c.serial.to_le_bytes());
        b.op(&m);
        b.send(self.display);
        self.qcard_press = None;
        ferros_sys::claim::settle(cap(self.grants, S_SETTINGS), &c.capsule);
    }

    /// The display's words about the card (wifi.rs `CARDS`): on the glass, so touches that begin from now may act on it (`down`: a finger is on the glass now, and that touch is dead for the card); or taken down by the display (its window left the front, or a frame the GPU did not compose), which leaves the question unanswered.
    fn qcard_events(&mut self, down: bool) {
        let n = wifi::CARDS_N.load(Ordering::Acquire);
        if n == self.qcards_seen {
            return;
        }
        self.qcards_seen = n;
        let got = core::mem::take(&mut *wifi::CARDS.lock());
        for (kind, serial) in got {
            let Some(c) = self.qcard.as_mut().filter(|c| c.serial == serial) else { continue };
            if kind == ferros_sys::window::EV_CARD_SHOWN {
                if !c.shown {
                    c.shown = true;
                    c.armed = !down;
                }
            } else {
                let capsule = c.capsule;
                self.qcard = None;
                self.qcard_press = None;
                console(self.grants, b"map: the display took the card down: its question is unanswered\n");
                ferros_sys::claim::settle(cap(self.grants, S_SETTINGS), &capsule);
            }
        }
    }

    /// The card's row at a point of the glass, inside its disc.
    fn qcard_row(&self, x: i64, y: i64) -> Option<CardRow> {
        let c = self.qcard.as_ref()?;
        if (x - c.cx) * (x - c.cx) + (y - c.cy) * (y - c.cy) > c.r * c.r {
            return None;
        }
        c.rows.iter().find(|r| y >= r.0 && y < r.1).map(|r| r.2)
    }

    /// A row of the card tapped: a switch turned and the card drawn again, or OK.
    /// OK writes the answers (the right asked now as its switch stands, so OK with it off is a no; any other switch the person turned; "may ask me again" if it changed), then hands what was granted live, or relaunches the kist if a right it held was turned off (a revoke is kill and relaunch), and settles the question.
    fn qcard_tap(&mut self, row: CardRow) {
        let Some(c) = self.qcard.as_mut() else { return };
        match row {
            CardRow::Want(j) => {
                c.on ^= 1 << j;
                self.qcard_draw();
            }
            CardRow::Again => {
                c.again = !c.again;
                self.qcard_draw();
            }
            CardRow::Ok => {
                let (developer, option, right, on, again) = (c.developer, c.option, c.right, c.on, c.again);
                self.refresh_circles();
                let now = ferros_detail::eagle_now();
                let Some(ki) = self.kists.kists.iter().position(|k| k.developer == developer && k.option == option) else {
                    self.qcard_close();
                    return;
                };
                let (mut revoked, mut yes) = (false, false);
                for (j, w) in self.kists.kists[ki].wants.iter_mut().enumerate().filter(|(_, w)| w.asked()) {
                    let (had, has) = (w.answer.is_some_and(|a| a.0), on >> j & 1 == 1);
                    // The right asked now is answered whatever its switch says; another only where the person turned it.
                    if w.right == right || had != has {
                        w.answer = Some((has, now));
                        revoked |= had && !has;
                    }
                    yes |= w.right == right && has;
                }
                let name = self.kists.kists[ki].name.clone();
                let saved = self.save_kists();
                if saved && again != self.kists.kists[ki].asks_again() && self.save_again(&developer, &option, (again, now)) {
                    self.kists.kists[ki].again = Some((again, now));
                }
                let mut l = Line::new();
                let _ = write!(l, "map: {} answered on its card: {}{}\n", name, if !saved { "not kept (the list was not written)" } else if yes { "yes" } else { "no" }, if revoked { ", a right turned off: relaunched" } else { "" });
                console(self.grants, l.as_str().as_bytes());
                if saved {
                    if revoked {
                        self.relaunch(ki);
                    } else {
                        self.grant(ki);
                    }
                }
                self.qcard_close();
            }
        }
    }

    /// The questions' bell rang (ASKS_WORD): each question a kist put (ferros_sys::claim::asks) taken under the rule (ferros_kist::ask::ask) with the ticket its kist's last gesture left, then settled, so the kist hears an end on its own bell whatever became of it.
    /// A right the person granted already is handed live (init's OP_GRANT). A question to put raises the kist's card (`qcard_open`), and is settled when the card is answered or goes.
    fn asks_rang(&mut self) {
        let mut buf = [0u8; ferros_sys::claim::ASK_REC << 3];
        self.refresh_circles();
        // Read again while a pass settles one: each pass takes the next ones, and the loop ends at a pass that settled none (none waits, or only the question the standing card is for).
        // Read without that end, the card's own question came back in the next pass with its ticket spent and was settled as "no gesture" under the card (komodo, 2026-12-22, Lumis's first ask).
        loop {
            let Some(n) = ferros_sys::claim::asks(cap(self.grants, S_SETTINGS), &mut buf) else { return };
            let mut settled = false;
            // WHY the bound: the count is how many wait, the buffer how many came (whole records, as many as fit).
            for rec in buf.chunks_exact(ferros_sys::claim::ASK_REC).take(n) {
                let capsule: [u8; 32] = rec[..32].try_into().unwrap();
                let (right, surface, generation) = (rec[32], rec[33], rec[34]);
                // The question the standing card is for waits on the card.
                if self.qcard.as_ref().is_some_and(|c| c.capsule == capsule && c.right == right) {
                    continue;
                }
                settled = true;
                use ferros_kist::ask::Ask;
                let mut none = ferros_kist::ask::Ticket::default();
                let ki = self.kists.kists.iter().position(|k| k.capsule == capsule);
                let what = match ki {
                    Some(ki) => {
                        let ticket = match self.ticket.as_mut() {
                            Some((c, t)) if *c == capsule => t,
                            _ => &mut none,
                        };
                        let a = ferros_kist::ask::ask(&self.kists.kists[ki], right, ticket);
                        if a == Ask::Held {
                            self.grant(ki);
                        }
                        if matches!(a, Ask::Put { .. }) {
                            // A card standing for another question goes first, unanswered.
                            self.qcard_close();
                            if self.qcard_open(ki, right, surface, generation) {
                                let mut l = Line::new();
                                l.s("map: ");
                                l.s(&self.kists.kists[ki].name);
                                l.s(" asked for ");
                                // WHY the get: the right is the kernel's record; a kernel newer than this map may name one past this build's vocabulary.
                                l.s(ferros_kist::RIGHTS.get(right as usize).copied().unwrap_or("a right this build cannot name"));
                                l.s(": its card is up\n");
                                console(self.grants, l.as_str().as_bytes());
                                // Settled when the card is answered or goes.
                                continue;
                            }
                            // `qcard_draw` settled a card the display refused; a kist with no window is settled below.
                            if surface != 0xFF {
                                continue;
                            }
                        }
                        match a {
                            Ask::Held => "granted before, handed now",
                            Ask::Put { .. } => "a question for its puck's page, which is not built: unanswered",
                            Ask::Silent => "refused, and the person stopped its asking: nothing asked",
                            Ask::NoGesture => "no gesture of the person's behind it: nothing asked",
                            Ask::Never => "not a right it is asked for: nothing asked",
                        }
                    }
                    None => "not in the person's list: nothing asked",
                };
                let mut l = Line::new();
                l.s("map: ");
                l.s(ki.map_or("a kist", |ki| self.kists.kists[ki].name.as_str()));
                l.s(" asked for ");
                // WHY the bound: the right is the kernel's record of a want the capsule declares; a kernel newer than this map may name one past this build's vocabulary.
                l.s(ferros_kist::RIGHTS.get(right as usize).copied().unwrap_or("a right this build cannot name"));
                l.s(": ");
                l.s(what);
                l.s("\n");
                console(self.grants, l.as_str().as_bytes());
                ferros_sys::claim::settle(cap(self.grants, S_SETTINGS), &capsule);
            }
            if !settled {
                return;
            }
        }
    }

    /// The kists' bell rang (KISTS_WORD): the records the kernel keeps (ferros_sys::not_started) read, each one newer than the last taken (`kists_read`) taken once. The launch asked last (`asked`), rung after the ask, whether it did not start or started and then stopped: kept for its circle (`fault`) and shown once the plane is at rest (`show_fault`), the person having just tapped it or being in it. Any other kist that stopped abnormally (a fault, a panic, a kill from outside): said as its circle is next tapped, once (`stopped`). A start that failed for a launch this map did not ask (a relaunch) says nothing here. A stop the kernel no longer keeps (that kist started again since) is dropped unsaid. Then the kists alive read, and the circles' states sent where they changed (`state`, `send_states`).
    fn kists_rang(&mut self) {
        // The guess: the kernel keeps a record a kist at most, so the person's list (and one more) holds them; a longer list (a kist unstowed here, its record still kept) is read again whole (`read_whole`), never cut.
        let settings = cap(self.grants, S_SETTINGS);
        let Some(buf) = read_whole(ferros_sys::not_started::REC, 1 + self.kists.kists.len(), |b| ferros_sys::not_started::list(settings, b)) else { return };
        let records = || buf.chunks_exact(ferros_sys::not_started::REC);
        // Every kist the kernel keeps a record for is stopped on its circle (`state`), whatever the reason, until it starts again.
        self.ended = records().map(|r| (r[1..33].try_into().unwrap(), r[0])).collect();
        self.stopped.retain(|s| records().any(|r| r[1..33] == s.0 && ferros_kist::launch::why::stopped(r[0])));
        let read = self.kists_read;
        for r in records() {
            let at = u64::from_le_bytes(r[33..41].try_into().unwrap());
            if at <= read {
                continue;
            }
            // The newest record taken, so the next ring takes only what came after it.
            if at > self.kists_read {
                self.kists_read = at;
            }
            let capsule: [u8; 32] = r[1..33].try_into().unwrap();
            let why = r[0];
            // No capsule here: the kist waits for the stower to bring it (`absent`), said once.
            if why == ferros_kist::launch::why::NOT_HERE && !self.absent.contains(&capsule) {
                self.absent.push(capsule);
                let name = self.kists.kists.iter().find(|k| k.capsule == capsule).map(|k| k.name.clone()).unwrap_or_default();
                let mut l = Line::new();
                let _ = write!(l, "map: {name} waits: its capsule is not in the vault; launched again when the stower brings it\n");
                ferros_sys::console_flash(self.grants, l.as_str().as_bytes());
            }
            let mut l = Line::new();
            if self.asked.is_some_and(|(c, bell)| c == capsule && at > bell) {
                self.asked = None;
                self.fault = Some((capsule, why, false));
                // Flying into its circle: back to the deck, where its circle then opens on why once the plane is at rest (`show_fault`).
                if self.launching.is_some_and(|l| l.capsule == capsule) {
                    self.launch_back(if ferros_kist::launch::why::stopped(why) { "it stopped before its window" } else { "it did not start" });
                }
                let _ = write!(l, "map: the kist asked last {} (reason {why})\n", if ferros_kist::launch::why::stopped(why) { "stopped" } else { "did not start" });
            } else if ferros_kist::launch::why::stopped(why) {
                self.stopped.retain(|s| s.0 != capsule);
                self.stopped.push((capsule, why));
                let _ = write!(l, "map: a kist stopped (reason {why}), said at its circle's next tap\n");
            } else {
                continue;
            }
            console(self.grants, l.as_str().as_bytes());
        }
        // The kists alive (op 2), and every circle whose state that changed sent again (`state`): the bell rings at each kist's start and end, so the glows follow them with nothing asked on a timer. A kernel without op 2 leaves them with no state.
        // The guess: a capsule a kist circle; more alive (a kist off this device's deck) is read again whole (`read_whole`).
        if let Some(live) = read_whole(32, 1 + self.kists.kists.len(), |b| ferros_sys::not_started::live(settings, b)) {
            self.live = Some(live.chunks_exact(32).map(|c| c.try_into().unwrap()).collect());
        }
        // A puck that ended is up no more (2026-11-18 on the 8a: a puck stowed over its running self kept the old process, and one that ended was never started again): launched again by `send_pucks` unless it stopped on a fault, which waits for a tap on its circle, so a broken puck never runs in a loop.
        // The puck starting settles when it is alive or the kernel kept a record of it newer than its ask (it did not start, or stopped); then the next puck may go.
        let settled = match (self.puck_pending, self.live.as_ref()) {
            (Some((c, bell)), live) => live.is_some_and(|l| l.contains(&c)) || records().any(|r| r[1..33] == c && u64::from_le_bytes(r[33..41].try_into().unwrap()) > bell),
            (None, _) => false,
        };
        if settled {
            self.puck_pending = None;
        }
        if let Some(live) = self.live.as_ref() {
            let before = self.pucks_up.len();
            let pending = self.puck_pending.map(|p| p.0);
            self.pucks_up.retain(|c| live.contains(c) || pending == Some(*c));
            if self.pucks_up.len() != before || settled {
                self.send_pucks();
            }
        } else if settled {
            self.send_pucks();
        }
        if self.send_states(false) && !self.app_front {
            self.draw();
        }
    }

    /// A kist that did not start, its circle opened on why, as a tap on it opens it (`fault_page`): once the plane is at rest, nothing is held and no app is in front, so it never pulls the view from under a finger or a flight. Its circle gone meanwhile (the kist unstowed), nothing is shown.
    fn show_fault(&mut self) {
        let Some((capsule, _, false)) = self.fault else { return };
        if self.view != View::Map || self.settling || self.touching || self.app_front {
            return;
        }
        let Some(i) = (1..self.deck.n()).find(|&i| self.kist(i).is_some_and(|k| k.capsule == capsule)) else {
            self.fault = None;
            return;
        };
        if let Some(f) = self.fault.as_mut() {
            f.2 = true;
        }
        let to = self.at(i);
        self.back = Some(self.cam);
        self.view = View::Open(i);
        self.leaving = false;
        self.fly(to);
        self.draw();
    }

    /// Init asked to grant a running kist what the person's list now says yes to (init's OP_GRANT): whether a slot was filled under it.
    fn grant(&self, k: usize) -> bool {
        let Some(kist) = self.kists.kists.get(k) else { return false };
        let mut m = [0u8; 33];
        m[0] = ferros_kist::launch::OP_GRANT;
        m[1..].copy_from_slice(&kist.capsule);
        let mut r = [ferros_kist::launch::REFUSED];
        call(cap(self.grants, S_LAUNCH), &m, &mut r);
        r[0] == ferros_kist::launch::GRANTED
    }

    /// A running kist relaunched with its answers as they now stand (owner, 2026-11-08: a revoke is a kill and a respawn without that right, and the kill is one shot dead): init's `OP_RELAUNCH`; nothing happens to a kist not running.
    fn relaunch(&self, k: usize) {
        let Some(kist) = self.kists.kists.get(k) else { return };
        let mut m = [0u8; 33];
        m[0] = ferros_kist::launch::OP_RELAUNCH;
        m[1..].copy_from_slice(&kist.capsule);
        let mut r = [0u8; 1];
        call(cap(self.grants, S_LAUNCH), &m, &mut r);
    }

    /// Where an arrived circle stands on the panel, centre and radius: the circle an app lives in (ferros_sys::active_circle, the display's, its hairline), so every active app's page is inscribed in the same circle (owner, 2026-11-05). Until then fifteen thirty-seconds of the width across, at the panel's centre. The zoom keeps the map's own circle within the screen's width, so the page's fill, at this radius, is what shows.
    fn arrived(&self) -> (i64, i64, i64) {
        let (cx, cy, r) = ferros_sys::active_circle(self.w as usize, self.h as usize);
        (cx as i64, cy as i64, r as i64)
    }

    /// A value of the map's scope whole, up to `max` bytes: Ok(None) absent, Err refused or past `max` (a deck document past it is none this build reads, ferros_kept::deck `CIRCLES_MAX`).
    fn read_value(&self, key: &[u8], max: usize) -> Result<Option<Vec<u8>>, ()> {
        let mut b = alloc::vec![0u8; max];
        match ferros_sys::store_read_at(cap(self.grants, S_STORE), key, 0, &mut b) {
            ferros_sys::NOTHING => Ok(None),
            ferros_sys::ERR => Err(()),
            n if n as usize > max => Err(()),
            n => {
                b.truncate(n as usize);
                Ok(Some(b))
            }
        }
    }

    /// The deck document read into `kept` (ferros_kept::deck: every place kept by hand, by each circle's thing). Absent, the places kept the old way (`place.<label>`, until 2026-11-20) become it once: the document written, the old values dropped; an old value that is no place document leaves them all as they are (ferros_kept::deck `migrate`). A document this build does not read is no places, as an old place that did not read was.
    fn load_deck(&mut self) {
        match self.read_value(deck::KEY, DECK_MAX) {
            Ok(Some(doc)) => self.kept = deck::read(&doc).unwrap_or_default(),
            Ok(None) => {
                let circles: Vec<(CircleId, &str)> = (0..self.deck.n()).map(|i| (self.deck.circles[i].id, self.label(i))).collect();
                let mut refused = false;
                let migrated = deck::migrate(&circles, |k| self.read_small(k).unwrap_or_else(|_| {
                    refused = true;
                    None
                }));
                self.kept = match migrated {
                    Some((kept, old)) if !refused && !old.is_empty() => {
                        let c = cap(self.grants, S_STORE);
                        if deck::document(&kept, ferros_sys::eagle_now()).is_some_and(|d| ferros_sys::store_set(c, deck::KEY, &d)) {
                            for k in &old {
                                let _ = ferros_sys::store_delete(c, k);
                            }
                            console(self.grants, b"map: the places kept by name are the deck document now\n");
                        }
                        kept
                    }
                    Some((kept, _)) => kept,
                    None => deck::Kept::default(),
                };
            }
            Err(()) => return,
        }
        // The places the person's fleet sent, waiting in the identity service's synced copy (`map.deck.synced`, whose one writer is the sync): taken into the deck and written, stamped after the copy, which tells the sync they are taken (ferros_kept::deck `take`, `taken`). The map is the deck document's one writer (owner, 2026-11-20).
        if let Ok(Some(doc)) = self.read_value(deck::SYNCED, DECK_MAX) {
            if let Some(synced) = deck::read(&doc) {
                if deck::take(&mut self.kept, &synced) && !deck::document(&self.kept, ferros_sys::eagle_now()).is_some_and(|d| ferros_sys::store_set(cap(self.grants, S_STORE), deck::KEY, &d)) {
                    console(self.grants, b"map: the vault did not take the deck\n");
                }
            }
        }
    }

    /// A small value of the map's scope whole: Ok(None) absent, Err refused.
    /// A value past the buffer comes back cut to it: a place's, the view's and Developer's documents are each far shorter, so the cut bytes are refused as the whole would be.
    fn read_small(&self, key: &[u8]) -> Result<Option<Vec<u8>>, ()> {
        let mut b = [0u8; 1 << 8];
        match ferros_sys::store_read_at(cap(self.grants, S_STORE), key, 0, &mut b) {
            ferros_sys::NOTHING => Ok(None),
            ferros_sys::ERR => Err(()),
            // WHY the min: the vault says the whole length and copies at most the buffer.
            n => Ok(Some(b[..(n as usize).min(b.len())].to_vec())),
        }
    }

    /// The arrangement made by hand, from the vault's deck document (ferros_kept::deck, the one definition ferros_space syncs too): each circle's place by its thing, x and y in world units ×256, the radius, and its turn as cos and sin in Q14 (a turn that is not one left upright). Which circles it placed, one a circle (a bit each until 2026-12-03, a u32 of them).
    fn load_places(&mut self) -> Vec<bool> {
        self.load_deck();
        let mut loaded = alloc::vec![false; self.deck.n()];
        for i in 0..self.deck.n() {
            let Some(p) = self.kept.get(&self.deck.circles[i].id).copied() else { continue };
            self.deck.circles[i].set_place(&p);
            loaded[i] = true;
        }
        loaded
    }

    /// Keep the places of the circles `moved` in the vault: the deck document read again (the identity service may have written another device's move into it since), each moved circle's place set in it, and it written whole. True when the vault took it, or nothing changed.
    fn save_places(&mut self, moved: &[usize]) -> bool {
        self.load_deck();
        let mut changed = false;
        for &i in moved {
            let c = self.deck.circles[i];
            changed |= self.kept.set(c.id, c.place());
        }
        if !changed {
            return true;
        }
        let kept = deck::document(&self.kept, ferros_sys::eagle_now()).is_some_and(|d| ferros_sys::store_set(cap(self.grants, S_STORE), deck::KEY, &d));
        if kept {
            ring_copy();
        }
        kept
    }

    /// No two circles overlap: after circle `held` moved or grew (None: none held), every overlapping pair is pushed apart along the line between their centres until they touch (with a hair of air), the held one never moving — so a push carries on through the neighbours (owner, 2026-10-22). A few rounds settle it; every circle that moved is redrawn and kept when the fingers lift.
    fn push_apart(&mut self, held: Option<usize>) {
        const AIR: i64 = 4;
        // Which circles a round moved: the display is told each one's place once, after the rounds, never inside them.
        // Measured on komodo, 2026-12-23, a circle thrown thru nineteen: 9028 calls in 18 frames, 521 ms of the 557, the arithmetic here the rest.
        let mut moved = alloc::vec![false; self.deck.n()];
        // Where each stood before the rounds: a circle a round touched and left where it was is not told.
        // Measured on komodo, 2026-12-23, a circle held still against others for 960 frames: 7354 calls for places that had not changed, 418 ms (a pair a 256th short of apart by the root's floor is found again every frame, and its push of under a 256th moves nothing).
        let before: Vec<deck::At> = self.deck.circles.iter().map(|c| c.at).collect();
        for _ in 0..8 {
            let mut any = false;
            for a in 0..self.deck.n() {
                for b in a + 1..self.deck.n() {
                    let (dx, dy) = (self.deck.circles[b].at.x - self.deck.circles[a].at.x, self.deck.circles[b].at.y - self.deck.circles[a].at.y);
                    let want = (self.deck.circles[a].r + self.deck.circles[b].r + AIR) << 8;
                    let d2 = dx * dx + dy * dy;
                    if d2 >= want * want {
                        continue;
                    }
                    any = true;
                    let d = isqrt(d2);
                    let (ux, uy) = if d > 0 { ((dx << 14) / d, (dy << 14) / d) } else { (ONE, 0) };
                    let gap = want - d;
                    // The held circle stays where the fingers are; between two others, each gives half.
                    let (ka, kb) = if Some(a) == held { (0, gap) } else if Some(b) == held { (gap, 0) } else { (gap / 2, gap - gap / 2) };
                    self.deck.circles[a].at.x -= ux * ka >> 14;
                    self.deck.circles[a].at.y -= uy * ka >> 14;
                    self.deck.circles[b].at.x += ux * kb >> 14;
                    self.deck.circles[b].at.y += uy * kb >> 14;
                    for i in [a, b] {
                        if Some(i) != held {
                            self.deck.circles[i].arranged = true;
                            moved[i] = true;
                        }
                    }
                }
            }
            if !any {
                break;
            }
        }
        for i in 0..moved.len() {
            if moved[i] && self.deck.circles[i].at != before[i] {
                self.send_move(i);
            }
        }
    }

    /// The circle a finger at this panel pixel takes hold of: the one under it, if it is small enough on screen to be an object rather than the place the view is in, and only on the plane (an arrived circle's front or back moves the view).
    fn grasp(&self, sx: i64, sy: i64) -> Option<usize> {
        if self.view != View::Map {
            return None;
        }
        // A circle is the plane only when it covers the whole screen — all four corners inside it, nothing else to see: then fingers on it pan and zoom, the way out of the zoom-in limit. Any other circle under the fingers is held, however big and wherever its centre is (owner, 2026-10-23: a big circle with its centre off screen only moved the camera).
        self.hit(sx, sy).filter(|&i| !self.covers_screen(i))
    }

    /// Whether circle `i` covers all four corners of the screen (distance squared, world units).
    fn covers_screen(&self, i: usize) -> bool {
        [(0, 0), (self.w, 0), (0, self.h), (self.w, self.h)].iter().all(|&(sx, sy)| {
            let (wx, wy) = self.cam.world(self.w, self.h, sx, sy);
            let (dx, dy) = ((wx - self.deck.circles[i].at.x) >> 8, (wy - self.deck.circles[i].at.y) >> 8);
            dx * dx + dy * dy <= self.deck.circles[i].r * self.deck.circles[i].r
        })
    }

    /// The zoom's bounds, relative to the circles as they are: out, until together they cover 1/AREA_FRACTION of the screen; in, until the smallest alone fills it, or sooner where the largest would pass the radius the display's GPU holds a circle at (`reach::reach`; owner, 2026-12-13: "Stop the zoom slightly sooner"). (16.16, like `cam.z`.)
    fn zoom_limits(&self) -> (i64, i64) {
        let mut sum_r2 = 0i64;
        let mut r_min = i64::MAX;
        let mut r_max = 1i64;
        for i in 0..self.deck.n() {
            let r = self.deck.circles[i].r.max(1);
            sum_r2 += r * r;
            r_min = r_min.min(r);
            r_max = r_max.max(r);
        }
        // Σ π r² z² ≥ w h / F  →  z ≥ √(w h / (F π Σ r²)); 804 ≈ 256 π, scaled for F.
        let den = (sum_r2 * 804 * AREA_FRACTION / 256).max(1);
        let z_out = isqrt((self.w * self.h / den) << 32).max(1);
        // WHY the min with the reach: past it the display may refuse the largest circle its GPU entry (depending on where its edge crosses the glass) and draw it on the CPU, the one such path left for a circle (owner, 2026-12-13: "All the things"). PROOF it binds only at the far end: the largest is at most 256 times the smallest (`RADIUS_RATIO` either side of the median), so at the smallest filling the Pro's width (672 pixels of radius) it reaches 172032 pixels, over the reach of 161879 only where the two are more than 240 times apart; there the zoom stops with the smallest at 94% of the width or more.
        let z_in = ((self.w.min(self.h) << 16) / (2 * r_min)).min(((reach::reach(self.w as u64, self.h as u64) as i64) << 16) / r_max);
        (z_out.min(z_in), z_in.max(z_out))
    }

    /// The radius circle `i` may take, given the others: within RADIUS_RATIO of the median of them (owner, 2026-11-29: "it won't let me make pucks bigger than a certain random size": one circle at 26 units beside fourteen at 400 to 870 capped every other at 16 × 26 while the limits were the smallest and the largest of the rest; a median is moved by no single outlier, and the outlier itself may grow back to the median's ratio).
    fn radius_limits(&self, i: usize) -> (i64, i64) {
        // Alone, a circle has nothing to be within a ratio of (the search below would leave lo at i64::MAX and lo × RADIUS_RATIO would overflow), so the screen bounds it instead, at the zoom it is held at: from a 64th of the screen's width across to the width itself (past three quarters of the width it is a place, and the fingers move the plane anyway). Two fingers on a kist circle size it, the only one too (owner, 2026-11-07: until then a lone circle kept its size and only turned).
        if self.deck.n() == 1 {
            return (((self.w >> 7) << 16) / self.cam.z, ((self.w >> 1) << 16) / self.cam.z);
        }
        let m = self.median_radius(i);
        ((m / RADIUS_RATIO).max(1), (m * RADIUS_RATIO).max(1))
    }

    /// The median radius of the circles but `i` (a sort of a deck's circles, at a two-finger size: tens of them is nothing): the upper middle one of an even count.
    fn median_radius(&self, i: usize) -> i64 {
        let mut rs: Vec<i64> = (0..self.deck.n()).filter(|&j| j != i).map(|j| self.deck.circles[j].r.max(1)).collect();
        rs.sort_unstable();
        rs[rs.len() / 2]
    }

    /// The circles may not leave the screen entirely: their joint bounding box on the panel must still touch it (owner, 2026-10-23: "at least one edge has to be touching so we don't lose the circles"). Called after every camera change; the camera is pulled back by the overshoot.
    fn keep_on_screen(&mut self) {
        let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
        for i in 0..self.deck.n() {
            let (sx, sy) = self.cam.screen(self.w, self.h, self.deck.circles[i].at.x, self.deck.circles[i].at.y);
            let sr = (self.deck.circles[i].r * self.cam.z >> 16).max(1);
            x0 = x0.min(sx - sr);
            y0 = y0.min(sy - sr);
            x1 = x1.max(sx + sr);
            y1 = y1.max(sy + sr);
        }
        let shift_x = if x1 < 0 { -x1 } else if x0 > self.w { self.w - x0 } else { 0 };
        let shift_y = if y1 < 0 { -y1 } else if y0 > self.h { self.h - y0 } else { 0 };
        if shift_x != 0 || shift_y != 0 {
            // Content must move by the shift on the panel: the camera moves the other way, in world units.
            let (dx, dy) = self.cam.delta(shift_x, shift_y);
            self.cam.x -= dx;
            self.cam.y -= dy;
        }
    }

    /// The release: the camera's zoom back to exactly one, the world rescaled to match (positions ×256 and radii alike), so nothing accumulates. Every circle is then kept, since its stored place changed.
    fn renormalise(&mut self) {
        let z = self.cam.z;
        if z == Z_ONE {
            return;
        }
        // To the nearest unit, not toward zero (owner, 2026-11-29: "How often do we reorient and tare the deck so it doesn't eventually go into infinity land or 0 land?"): a truncation each release shrank every place and radius by up to a unit a gesture, always the same way, so a deck pinched hundreds of times crept toward the centre and the floor; rounded, the drift is a random walk of half a unit with no bias.
        let near = |v: i64| (v * z + (Z_ONE >> 1)).div_euclid(Z_ONE);
        for i in 0..self.deck.n() {
            self.deck.circles[i].at.x = near(self.deck.circles[i].at.x);
            self.deck.circles[i].at.y = near(self.deck.circles[i].at.y);
            self.deck.circles[i].r = near(self.deck.circles[i].r).max(1);
            self.deck.circles[i].arranged = true;
        }
        // What else is kept in world units goes with it, so it shows as before: the undo's steps, by the circles' own rounding so each stays equal to the deck it was taken from (until 2026-12-04 the pack's scatter, which until 2026-11-21 kept the old scale, and a Back after a pan put the circles back at the wrong size for their places), and a travel's places, radii and the camera it lands under (its glass offsets are the glass's, unchanged).
        let rez = |c: Cam| Cam { x: c.x * z / Z_ONE, y: c.y * z / Z_ONE, z: c.z * Z_ONE / z, c: c.c, s: c.s };
        self.undo_rescale(near, rez);
        // The view before a puck was centred, which the helm's Deck flies back to, likewise.
        self.puck_view = self.puck_view.map(rez);
        // A launch flight's two cameras likewise (2026-11-29: the flight landed at its zoom, the world was rescaled to it, and the window's arrival put the camera back to the deck's at the old scale, so the deck came up eight times its size with one circle filling the glass).
        if let Some(l) = self.launching.as_mut() {
            l.from = rez(l.from);
            l.to = rez(l.to);
        }
        let was = self.cam;
        self.cam.x = self.cam.x * z / Z_ONE;
        self.cam.y = self.cam.y * z / Z_ONE;
        self.cam.z = Z_ONE;
        if let Some(t) = self.travel.as_mut() {
            for q in t.land[..t.n].iter_mut() {
                *q = (q.0 * z / Z_ONE, q.1 * z / Z_ONE);
            }
            t.cam = if t.cam == was { self.cam } else { rez(t.cam) };
            let a = z as f64 / Z_ONE as f64;
            if !t.glass {
                for i in 0..t.n {
                    t.off[i] = (t.off[i].0 * a, t.off[i].1 * a);
                    t.vel[i] = (t.vel[i].0 * a, t.vel[i].1 * a);
                }
            }
            // The radii are world units on the glass's way too.
            for i in 0..t.n {
                t.size[i].0 = near(t.size[i].0).max(1);
                t.size_off[i].0 *= a;
                t.size_vel[i].0 *= a;
            }
        }
        self.send_scene();
    }

    /// The deck's view into the vault once it has moved since it was last kept (`saved`), with its resting view and what is in it (notes.rs): on the plane only, with no flight under way, and at zoom one, the world rescaled first and every circle kept (`renormalise`), since the view document holds the centre and the turn but no zoom (`save_view`).
    /// Until 2026-11-22 the view was kept wherever the camera came to rest: arrived at an open circle (its zoom the circle's, its centre the circle's), and landed on a fit or a pack before any lift.
    /// A map started again (the jump back from Android, a restart, a reboot) then put that centre at zoom one: the owner opened the settings circle, started Android from it, jumped back, and the deck came up centred on the settings circle, half a screen high on the Pro, where that circle sits at the bottom of his packed deck.
    fn keep_view(&mut self, saved: &mut Cam) {
        if self.view != View::Map || self.target.is_some() || self.cam == *saved {
            return;
        }
        if self.cam.z != Z_ONE {
            self.renormalise();
            self.draw();
            self.save_arranged();
        }
        self.rest = self.cam;
        self.notes_view();
        if self.save_view() {
            *saved = self.cam;
        } else {
            console(self.grants, b"map: the vault did not take the view\n");
        }
    }

    /// The view, where the camera is and how the plane is turned, into the vault (`map.view`, its document: x, y, cos, sin), so a restart shows the plane as it was left. The zoom is always one at a release (`renormalise`), so the scale is already in the radii.
    fn save_view(&self) -> bool {
        let Some(doc) = ferros_kept::map::view(&[self.cam.x, self.cam.y, self.cam.c, self.cam.s], ferros_sys::eagle_now()) else { return false };
        let kept = ferros_sys::store_set(cap(self.grants, S_STORE), b"view", &doc);
        if kept {
            ring_copy();
        }
        kept
    }
    fn load_view(&mut self) -> bool {
        let Some(vals) = self.read_small(b"view").ok().flatten().and_then(|d| ferros_kept::map::read_view(&d)) else { return false };
        // A sane turn only: (c, s) near the unit circle in Q14.
        let len2 = vals[2] * vals[2] + vals[3] * vals[3];
        if !(ONE * ONE * 9 / 10..=ONE * ONE * 11 / 10).contains(&len2) {
            return false;
        }
        self.cam = Cam { x: vals[0], y: vals[1], z: Z_ONE, c: vals[2], s: vals[3] };
        self.keep_on_screen();
        true
    }


    /// Keep every circle moved since the last time in the vault.
    fn save_arranged(&mut self) {
        let moved: Vec<usize> = (0..self.deck.n()).filter(|&i| self.deck.circles[i].arranged).collect();
        if moved.is_empty() {
            return;
        }
        for &i in &moved {
            self.deck.circles[i].arranged = false;
        }
        if !self.save_places(&moved) {
            console(self.grants, b"map: the vault did not take the deck\n");
        }
    }

    /// The circle under a panel pixel, smallest first when they overlap (the smaller is drawn on top).
    fn hit(&self, sx: i64, sy: i64) -> Option<usize> {
        let (wx, wy) = self.cam.world(self.w, self.h, sx, sy);
        let mut best: Option<usize> = None;
        for i in 0..self.deck.n() {
            let (dx, dy) = ((wx - self.deck.circles[i].at.x) >> 8, (wy - self.deck.circles[i].at.y) >> 8);
            if dx * dx + dy * dy <= self.deck.circles[i].r * self.deck.circles[i].r && best.is_none_or(|b| self.deck.circles[i].r < self.deck.circles[b].r) {
                best = Some(i);
            }
        }
        best
    }

    /// Each kist circle's icon to the display (owner, 2026-11-20: the display keeps a cache by `hp` and the map hands it what it lacks): asked by its `hp` (`OP_ICON_HAVE`); one the display does not hold read decoded from the vault and handed over in pieces (`put_icon`). The slots it answers are the scene's icon bytes (`spec`); an icon not decoded yet, or with no room, draws the theme's fill.
    fn send_icons(&mut self) {
        let mut slots: Vec<(ferros_thing::Hp, u8)> = Vec::new();
        // What it did, one line for the flash log whenever an icon was handed over (the Pro, 2026-11-20: the icons indexed and decoded, none on the glass): each circle's icon by its hp's first bytes and the slot it got, or 0 for none.
        // Only then: a pass where the display held every icon says nothing, so a scene sent again writes no flash.
        let mut said = alloc::format!("map: icons: A#{} in the index;", self.icons.len());
        let mut handed = false;
        for i in 1..self.deck.n() {
            let Some(h) = self.deck.circles[i].icon else { continue };
            if slots.iter().any(|(x, _)| *x == h) {
                continue;
            }
            let mut m = [0u8; 33];
            m[0] = OP_ICON_HAVE;
            m[1..].copy_from_slice(h.as_bytes());
            let mut r = [0u8; 1];
            let have = call(self.display, &m, &mut r);
            let (slot, how) = if have >= 1 && r[0] != 0 { (r[0], "held") } else { handed = true; (self.put_icon(&h), "handed") };
            let _ = write!(said, " circle A#{i} G#{:02X}{:02X}{:02X}{:02X} {how} slot G#{slot:02X};", h.as_bytes()[0], h.as_bytes()[1], h.as_bytes()[2], h.as_bytes()[3]);
            if slot != 0 {
                slots.push((h, slot));
            }
        }
        if handed {
            ferros_sys::console_flash(self.grants, said.as_bytes());
        }
        self.icon_slots = slots;
    }

    /// The pandok's icons to the display while the pandok shows (owner, 2026-12-29: "Need to see the icons in the pandok, they only show when stowed now."): each icon a directory row names for a kist that is not on the deck, asked by its `hp` and handed over from the vault when the display lacks it and the stower has brought and decoded it (payloads/kists `directory_icons`).
    /// Run when the pandok opens, when the stower's copy moves while it is open (an icon came, the directory was read again), and with every scene (a display started again holds none). True when what the display holds changed, so the page is drawn again.
    /// The display's cache is the deck's too, 2^6 slots (payloads/display `ICON_SLOTS`): past that it keeps the scene's and hands on the one used longest ago, and a card whose icon went draws the plain picture (the display looks an icon up by its `hp` at each draw).
    fn pandok_icons(&mut self) -> bool {
        let mut held: Vec<ferros_thing::Hp> = Vec::new();
        if self.pandok_open {
            let ks = &self.kists.kists;
            let want: Vec<ferros_thing::Hp> = self.stower.dir.iter().filter(|e| !ks.iter().any(|k| k.developer == e.developer && k.option == e.option)).filter_map(|e| e.icon).collect();
            for h in want {
                if held.contains(&h) {
                    continue;
                }
                let mut m = [0u8; 33];
                m[0] = OP_ICON_HAVE;
                m[1..].copy_from_slice(h.as_bytes());
                let mut r = [0u8; 1];
                let have = call(self.display, &m, &mut r) >= 1 && r[0] != 0;
                if have || read_decoded(self.grants, &h).is_some_and(|t| self.put_texels(&h, &t) != 0) {
                    held.push(h);
                }
            }
        }
        let changed = held != self.pandok_held;
        self.pandok_held = held;
        changed
    }

    /// One icon's texels to the display in pieces, from the start, in order (ferros_kept::icon `Pieces`): its slot once built, 0 when there is no decoded icon in the vault yet, the display dropped it, or it has no room.
    fn put_icon(&self, h: &ferros_thing::Hp) -> u8 {
        let Some(t) = read_decoded(self.grants, h) else {
            console(self.grants, b"map: icons: no decoded icon in the vault for one\n");
            return 0;
        };
        self.put_texels(h, &t)
    }

    /// A decoded icon's texels to the display (`put_icon`).
    fn put_texels(&self, h: &ferros_thing::Hp, t: &[u8]) -> u8 {
        let mut m = alloc::vec![0u8; 37 + ICON_PIECE];
        m[0] = OP_ICON_PUT;
        m[1..33].copy_from_slice(h.as_bytes());
        // The answer: [0 more due, 1 built (then the slot), 2 dropped][slot].
        let mut r = [0u8; 2];
        for (k, piece) in t.chunks(ICON_PIECE).enumerate() {
            m[33..37].copy_from_slice(&((k * ICON_PIECE) as u32).to_le_bytes());
            m[37..37 + piece.len()].copy_from_slice(piece);
            let n = call(self.display, &m[..37 + piece.len()], &mut r);
            if n < 2 || r[0] == 2 {
                ferros_sys::console_flash(self.grants, alloc::format!("map: icons: the display refused piece A#{k}: answer A#{n} bytes, G#{:02X}", r[0]).as_bytes());
                return 0;
            }
        }
        if r[0] == 1 { r[1] } else { 0 }
    }

    /// The whole scene to the display server: clear, then every circle in one call, then every circle's state (a fresh scene has none: `send_states`).
    fn send_scene(&mut self) {
        self.send_icons();
        self.pandok_icons();
        let mut r = [0u8; 4];
        call(self.display, &[12], &mut r);
        // WHY the least: the display's scene names a circle by a byte (`SCENE_MOST`); past it the circles are not sent, and the console says so, a clear refusal rather than a circle drawn under another's byte.
        let shown = self.deck.n().min(SCENE_MOST);
        if shown < self.deck.n() {
            ferros_sys::console_flash(self.grants, alloc::format!("map: the deck holds A#{} circles; the display's scene names A#{SCENE_MOST} (a byte each), so A#{} are not drawn\n", self.deck.n(), self.deck.n() - shown).as_bytes());
        }
        // One call, 30 bytes a circle: the display takes a message at its length (`recv_long`, docs/NO-CEILINGS.md 1.0), and the count is a byte, which `shown` is within.
        let mut m = alloc::vec![0u8; 2 + 30 * shown];
        m[0] = 13;
        m[1] = shown as u8;
        for i in 0..shown {
            let a = self.spec(i);
            let at = 2 + i * 30;
            m[at..at + 4].copy_from_slice(&((self.deck.circles[i].at.x >> 8) as i32).to_le_bytes());
            m[at + 4..at + 8].copy_from_slice(&((self.deck.circles[i].at.y >> 8) as i32).to_le_bytes());
            m[at + 8..at + 10].copy_from_slice(&(self.deck.circles[i].r as u16).to_le_bytes());
            m[at + 10] = a.ring;
            m[at + 11] = a.lit;
            m[at + 12] = a.icon;
            // The place's part of a world unit, 256ths (the display's op 13): a circle left between whole units (a drag's) is shown where it is.
            m[at + 13] = self.deck.circles[i].at.x as u8;
            m[at + 14] = self.deck.circles[i].at.y as u8;
            // Bytes 15 to 29 held the rest of the circle's name: no circle shows one (owner, 2026-12-11: every kist and puck has its own icon, a circle with none is slate grey, and names on the deck are gone), the display reads none of them, and they stay 0.
        }
        call(self.display, &m, &mut r);
        self.send_crowd();
        // The circles' own turns ride on `scene move`: a fresh scene starts every circle upright.
        for i in 0..shown {
            if self.deck.circles[i].turn.c != ONE || self.deck.circles[i].turn.s != 0 {
                self.send_move(i);
            }
        }
        // A new scene ends the display's lifted circle: told again while a drag's goes on.
        if self.drop.lifted.is_some() {
            self.lift_tell();
        }
        let _ = self.send_states(true);
        let _ = self.send_pies(true);
        self.send_pucks();
    }

    /// The pucks to the display and up (docs/PUCKS.md): display op 73 binds each puck's kist identity to its scene icon (`puck_icon`: the j-th puck of the list, `PUCK0 + j`), so the square that kist hands over on `puck` is drawn in that circle and nowhere else; then each puck not yet up is launched by init with its granted rights, once a person is present (the map runs only then), never on a tap. A puck whose wants are not answered waits for its circle's tap, which asks them as a kist's does.
    fn send_pucks(&mut self) {
        // An entry a puck, 65 bytes: its developer, its option, and its own icon as a scene icon (the slot the display holds it in, `send_icons`; 0 while it holds none), which its circle shows until the puck's first square is ready (owner, 2026-12-11: "draws the icon until we get a buffer that's ready to rock from the puck").
        let mut m = [0u8; 2 + 65 * PUCKS];
        m[0] = 73;
        let mut n = 0;
        for (ki, k) in self.kists.kists.iter().enumerate().filter(|(_, k)| k.is_puck()).take(PUCKS) {
            m[2 + 65 * n..34 + 65 * n].copy_from_slice(&k.developer);
            m[34 + 65 * n..66 + 65 * n].copy_from_slice(&k.option);
            // Kist `ki`'s circle is `ki + 1` (`spec`); a list longer than the deck (a kist just stowed, its circle not yet made) has none yet, and its icon goes with the next scene.
            m[66 + 65 * n] = self.deck.circles.get(ki + 1).and_then(|c| c.icon).and_then(|h| self.icon_slots.iter().find(|s| s.0 == h)).map_or(0, |s| s.1);
            n += 1;
        }
        m[1] = n as u8;
        let mut r = [0u8; 1];
        call(self.display, &m[..2 + 65 * n], &mut r);
        // One puck at a time: the next once the last one's outcome has come (`puck_pending`, settled in `kists_rang`); none before the kists' bell is counted (`kists_ready`).
        if self.puck_pending.is_some() || !self.kists_ready {
            return;
        }
        for i in 1..self.deck.n() {
            let Some(k) = self.kist(i) else { continue };
            if k.is_puck() && !k.unanswered() && !self.pucks_up.contains(&k.capsule) && !self.stopped.iter().any(|s| s.0 == k.capsule) && !self.pucks_held.contains(&k.capsule) && !self.absent.contains(&k.capsule) {
                self.launch(i);
                // Started: its outcome first. Refused (another kist starting) or running: the next bell brings this pass again.
                if self.puck_pending.is_some() {
                    return;
                }
            }
        }
    }

    /// Circle `i`'s state as its glow (ferros_glow, display op 57; owner, 2026-11-11, on the Pro: "glow is good! you can nix the test circles and use those colours for realzies"), with the count of things waiting on the person. The settings circle is the system's own, 703 nm (owner: "For the ferros settings specifically, I think 703nm"). A kist circle, from what the kernel last said (`kists_rang`), first that matches:
    /// - for you (400 nm): something waits on the person for it: a note of its (`waiting`), or a question due before it starts (`Kist::unanswered`).
    /// - running (500 nm): a live process of it, in front or behind (deck leaves it alive behind).
    /// - stopped (600 nm): the kernel keeps a record for it (ferros_sys::not_started): its last process ended by a fault, a panic or a kill from outside, or its last launch did not start; gone once it starts again.
    /// - not running (a ring of darkness): stowed and none of those (not launched since boot, or ended by its own exit or the person's relaunch).
    /// Before the kernel has said (a kernel without op 2), a kist circle has no state: the theme's glow as before.
    fn state(&self, i: usize) -> (ferros_glow::Glow, u16) {
        use ferros_glow::Glow;
        let Some(k) = self.kist(i) else { return (Glow::System, 0) };
        // Launched from its circle and flying in (`launching`): running from the tap, before the kernel has its process (the kist is starting; its load can take most of a second), so the circle the flight lands on glows 500 nm.
        if self.launching.is_some_and(|l| l.capsule == k.capsule && !l.back) {
            return (Glow::Running, 0);
        }
        if let Some(w) = self.waiting.iter().find(|w| w.0 == k.capsule).filter(|w| w.1 > 0) {
            return (Glow::ForYou, w.1);
        }
        // A question due before it starts (a want marked asked at launch, never answered) waits on the person: its tap opens the question, not the kist (owner, 2026-12-29, of the satellite puck sitting on its icon with no place: "if it's asking for a permission and not granted, shouldn't it be 400nm colour?").
        if k.unanswered() {
            return (Glow::ForYou, 1);
        }
        // Its restore failed (not fetched, or refused by its checks): stopped, as a launch that did not start is, with its pie where the restore stood (`pie_of`) and the reason on its card (owner, 2026-12-06: never a silent grey).
        if self.stower.restore_failed(&k.capsule).is_some() {
            return (Glow::Stopped, 0);
        }
        let Some(live) = self.live.as_ref() else { return (Glow::None, 0) };
        if live.contains(&k.capsule) {
            (Glow::Running, 0)
        } else if self.ended.iter().any(|e| e.0 == k.capsule) {
            (Glow::Stopped, 0)
        } else {
            (Glow::NotRunning, 0)
        }
    }

    /// A kist's state in words, for its row and its card on the Deck, as its glow says it (`state`): running, stopped (with the kernel's reason), or not running; None before the kernel has said which kists are alive (a kernel without op 2). Not for a puck: never a process, it has no state to say.
    fn kist_state(&self, capsule: &[u8; 32]) -> Option<(Msg, Option<u8>)> {
        let live = self.live.as_ref()?;
        Some(if live.contains(capsule) {
            (Msg::Running, None)
        } else if let Some(e) = self.ended.iter().find(|e| &e.0 == capsule) {
            (Msg::Stopped, Some(e.1))
        } else {
            (Msg::NotRunning, None)
        })
    }

    /// The circles' states to the display (op 57): every circle's after a fresh scene (`all`), else only those changed since last sent. Whether any was sent.
    /// Circle `i`'s loading pie (docs/KISTS.md "The loading pie and the not-loaded look"): the stower's job under way that brings its kist, found by the thing the stower names, else by the capsule (the person's list names it for a restore; the directory's row names its developer and option for a stow or an update), its shares (`stower::pie`); with no such job, every share 0 (the not-loaded look, no pie) for a kist whose capsule is not on this device, and `Shares::DONE` (its own icon) for one that is.
    /// A stow of a kist not yet in the person's list has no circle to show it on: its pie waits for one (KISTS.md, open).
    fn pie_of(&self, i: usize) -> ferros_glow::pie::Shares {
        let Some(k) = self.kist(i) else { return ferros_glow::pie::Shares::DONE };
        // A development build can show every kist circle loading with no stower job (FERROS_MAP_START=pie): each at one of a spread of stages, in turn, for seeing the pie on the glass.
        if option_env!("FERROS_MAP_START") == Some("pie") {
            use ferros_glow::pie::{Shares, WHOLE};
            const SPREAD: [(u16, u16, u16); 8] = [(WHOLE >> 4, 0, 0), (WHOLE >> 1, 0, 0), (WHOLE - (WHOLE >> 3), 0, 0), (WHOLE, WHOLE >> 2, 0), (WHOLE, WHOLE - (WHOLE >> 2), 0), (WHOLE, WHOLE, WHOLE >> 1), (WHOLE, WHOLE, WHOLE - (WHOLE >> 5)), (0, 0, 0)];
            let (blue, green, red) = SPREAD[(i - 1) % SPREAD.len()];
            return Shares { blue, green, red };
        }
        let t = k.thing();
        let brings = |j: &stower::Job| match j.thing {
            Some((_, h)) => h == t,
            None => j.capsule == k.capsule || self.stower.dir.iter().any(|e| e.capsule == j.capsule && ferros_thing::kist(&e.developer, &e.option) == t),
        };
        // The latest job that brings it, alone: one that ended (done) is the circle's own icon, never an older job's pie behind it (a restore that failed, then one that landed).
        if let Some(p) = self.stower.jobs.iter().rev().find(|j| brings(j)).and_then(stower::pie) {
            return p;
        }
        // Waiting is not loading (owner, 2026-12-12): a kist the person's list names whose capsule is not on this device (the stower's op 10), with no job bringing it, shows the not-loaded look and no pie, which is every share at 0 (display op 87); a pie appears only once a job moves a share.
        if self.stower.missing.contains(&k.capsule) {
            return ferros_glow::pie::Shares::default();
        }
        ferros_glow::pie::Shares::DONE
    }

    /// The stower's icon index read again (its deck generation moved: an icon came ahead of its capsule, docs/KISTS.md "Icons ahead of capsules"): each kist circle's icon as the index has it now, and the scene sent again when any changed, so a circle that was slate shows its icon, in the not-loaded look while its capsule is still to come (`pie_of`).
    fn refresh_icons(&mut self) {
        let icons = read_icons(self.grants);
        if icons == self.icons {
            return;
        }
        self.icons = icons;
        let mut changed = false;
        for c in self.deck.circles.iter_mut() {
            let (CircleId::Kist(t) | CircleId::Puck(t)) = c.id else { continue };
            let icon = self.icons.iter().find(|(x, _)| *x == t).map(|(_, h)| *h);
            if c.icon != icon {
                c.icon = icon;
                changed = true;
            }
        }
        if changed {
            self.send_scene();
            // Drawn now unless an app is in front, as the pies are.
            if !self.app_front {
                self.draw();
            }
        }
    }

    /// Each circle's loading pie to the display (op 87: `[87][count] [index][blue u16][green u16][red u16]…`), only those that moved unless `all`; true when any was sent (a frame then shows it).
    fn send_pies(&mut self, all: bool) -> bool {
        // WHY the least: the scene names a circle by a byte (`SCENE_MOST`, `send_scene`), and the count is a byte too, so at most that many go in one call.
        let shown = self.deck.n().min(SCENE_MOST);
        self.sent_pie.resize(shown, ferros_glow::pie::Shares::DONE);
        let mut m = alloc::vec![0u8; 2 + 7 * shown];
        m[0] = 87;
        let mut count = 0;
        for i in 0..shown {
            let p = self.pie_of(i);
            if !all && self.sent_pie[i] == p {
                continue;
            }
            self.sent_pie[i] = p;
            let at = 2 + count * 7;
            m[at] = i as u8;
            m[at + 1..at + 7].copy_from_slice(&p.bytes());
            count += 1;
        }
        if count == 0 {
            return false;
        }
        m[1] = count as u8;
        let mut r = [0u8; 4];
        call(self.display, &m[..2 + 7 * count], &mut r);
        true
    }

    fn send_states(&mut self, all: bool) -> bool {
        // WHY the least: as `send_pies`.
        let shown = self.deck.n().min(SCENE_MOST);
        self.sent.resize(shown, (0, 0));
        let mut m = alloc::vec![0u8; 2 + 4 * shown];
        m[0] = 57;
        let mut count = 0;
        for i in 0..shown {
            let (g, n) = self.state(i);
            let s = (g as u8, n);
            if !all && self.sent[i] == s {
                continue;
            }
            self.sent[i] = s;
            let at = 2 + count * 4;
            m[at] = i as u8;
            m[at + 1] = s.0;
            m[at + 2..at + 4].copy_from_slice(&n.to_le_bytes());
            count += 1;
        }
        if count == 0 {
            return false;
        }
        m[1] = count as u8;
        let mut r = [0u8; 4];
        call(self.display, &m[..2 + 4 * count], &mut r);
        true
    }

    /// The crowd's circles (world units: x, y, r), kept so every `send_scene` appends them again after the map's own.
    fn send_crowd(&self) {
        let (xs, ys, rs, k) = unsafe { &*(&raw const CROWD) };
        let mut r = [0u8; 4];
        let mut done = 0;
        while done < *k {
            let count = (*k - done).min(120);
            let mut m = [0u8; 2 + 30 * 120];
            m[0] = 13;
            m[1] = count as u8;
            for c in 0..count {
                let i = done + c;
                let at = 2 + c * 30;
                m[at..at + 4].copy_from_slice(&(xs[i] as i32).to_le_bytes());
                m[at + 4..at + 8].copy_from_slice(&(ys[i] as i32).to_le_bytes());
                m[at + 8..at + 10].copy_from_slice(&(rs[i].clamp(1, 65535) as u16).to_le_bytes());
                m[at + 10] = (i % 3) as u8;
                m[at + 11] = (i % 17 == 0) as u8;
                m[at + 12] = [1u8, 2, 3, 4, 5, 6][i % 6];
            }
            call(self.display, &m[..2 + 30 * count], &mut r);
            done += count;
        }
    }

    /// A stress scene (FERROS_MAP_START=crowd): `n` circles of random size, 20-120 px across at the current zoom, around the view (1.2 screens), none overlapping each other or the map's own, appended to the display's scene only. Random importance (so the glows vary), a few lit, icons from the bundle in turn. Returns how many fit.
    fn crowd(&self, n: usize) -> usize {
        let mut rng = Rng(0x6372_6F77_6400_0001);
        let z = self.cam.z.max(1);
        let px = |p: i64| p * 65536 / z;
        let (cx, cy) = (self.cam.x >> 8, self.cam.y >> 8);
        let (hw, hh) = (px(self.w) * 6 / 10, px(self.h) * 6 / 10);
        let mut xs = [0i64; 256];
        let mut ys = [0i64; 256];
        let mut rs = [0i64; 256];
        let mut k = 0;
        for i in 0..self.deck.n() {
            xs[k] = self.deck.circles[i].at.x >> 8;
            ys[k] = self.deck.circles[i].at.y >> 8;
            rs[k] = self.deck.circles[i].r;
            k += 1;
        }
        let own = k;
        let mut tries = 0;
        while k < own + n && tries < 200_000 {
            tries += 1;
            let r = px(20 + (rng.next() >> 40) as i64 % 101);
            let (x, y) = (cx + rng.signed(hw), cy + rng.signed(hh));
            if (0..k).all(|j| {
                let (dx, dy, g) = (x - xs[j], y - ys[j], r + rs[j]);
                dx * dx + dy * dy >= g * g
            }) {
                xs[k] = x;
                ys[k] = y;
                rs[k] = r;
                k += 1;
            }
        }
        let mut c = (xs, ys, rs, 0usize);
        for i in own..k {
            c.0[i - own] = xs[i];
            c.1[i - own] = ys[i];
            c.2[i - own] = rs[i];
        }
        c.3 = k - own;
        unsafe { CROWD = c };
        self.send_crowd();
        k - own
    }

    /// One circle moved or resized in the display server's scene (op 17).
    /// The places owed since the loop began stepping, each told to the display once as the circle stands now.
    fn tell_owed(&self) {
        let owed = self.owed.borrow_mut().take();
        for (i, fr) in owed.into_iter().flatten() {
            // WHY: a step may have rebuilt the deck with fewer circles since the place was owed.
            if i < self.deck.n() {
                self.send_move_fine(i, fr);
            }
        }
    }
    fn send_move(&self, i: usize) {
        self.send_move_fine(i, 0)
    }

    /// `send_move` with the radius's part of a world unit, 256ths (`fr`): a circle changing size on its way (an undo's travel) grows by what it has grown, not a whole unit at a time. The deck's own radius stays whole units.
    fn send_move_fine(&self, i: usize, fr: u8) {
        // WHY: a circle past what the scene's byte names was never sent (`send_scene`); its byte would move another.
        if i >= SCENE_MOST {
            return;
        }
        // While the loop steps, the place is owed, the newest for a circle taking the place of one owed before.
        if let Some(owed) = self.owed.borrow_mut().as_mut() {
            match owed.iter_mut().find(|o| o.0 == i) {
                Some(o) => o.1 = fr,
                None => owed.push((i, fr)),
            }
            return;
        }
        // The place to a 256th of a world unit (owner, 2026-12-14, of a pack's circles: "it doesn't follow a smooth line in position"): until then the whole unit alone went, about a pixel at a pack's zoom, so a travelling circle sat on a grid a pixel wide that the camera's flight slid under it.
        let mut m = [0u8; 19];
        m[0] = 17;
        m[1] = i as u8;
        m[16] = self.deck.circles[i].at.x as u8;
        m[17] = self.deck.circles[i].at.y as u8;
        m[18] = fr;
        m[2..6].copy_from_slice(&((self.deck.circles[i].at.x >> 8) as i32).to_le_bytes());
        m[6..10].copy_from_slice(&((self.deck.circles[i].at.y >> 8) as i32).to_le_bytes());
        m[10..12].copy_from_slice(&(self.deck.circles[i].r as u16).to_le_bytes());
        m[12..14].copy_from_slice(&(self.deck.circles[i].turn.c as i16).to_le_bytes());
        m[14..16].copy_from_slice(&(self.deck.circles[i].turn.s as i16).to_le_bytes());
        let mut r = [0u8; 4];
        let t = ferros_sys::now();
        call(self.display, &m, &mut r);
        // The trail's count of these calls and their time (measuring where a frame's time goes while circles push each other; `trail_say`).
        MOVE_CALLS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        let d = ferros_sys::now().wrapping_sub(t);
        MOVE_TICKS.fetch_add(d, core::sync::atomic::Ordering::Relaxed);
        if d >= ferros_sys::freq() >> 10 {
            SLOW_CALLS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            SLOW_TICKS.fetch_add(d, core::sync::atomic::Ordering::Relaxed);
            SLOW_MOST.fetch_max(d, core::sync::atomic::Ordering::Relaxed);
        }
    }

    /// The camera that shows every circle with air around them, never closer than one world unit to a pixel: every circle inside the screen's width and the big circle (`active_circle`) together, so none lands past an edge or under the console in a top corner (owner, 2026-11-08: "the fit doesn't fit to screen extents anded with the big circle"). The turn is kept; the zoom is the largest at which every circle passes both tests, with no margin, about the best centre for them (`camera::fit_at`), put on the big circle's centre.
    fn deck_fit(&self) -> Cam {
        self.deck_fit_at(self.cam.c, self.cam.s).0
    }

    /// `deck_fit` at the turn (c, s), Q14: the camera, and the fit's own zoom before the zoom limits hold it (what the turn is chosen by).
    /// The circles as the display draws them: its scene holds whole world units (`send_scene`), so the fit takes the same, and the outermost circle touches its edge on the glass, not a world unit off it.
    fn deck_fit_at(&self, c: i64, s: i64) -> (Cam, f64) {
        let discs: Vec<camera::Disc> = self.deck.circles.iter().map(|d| ((((d.at.x >> 8) << 8) as f64), (((d.at.y >> 8) << 8) as f64), ((d.r << 8) as f64))).collect();
        let (_, ay, ar) = self.arrived();
        let room = camera::Room { half_w: self.w as f64 * 0.5, radius: ar as f64 };
        let (wx, wy, z) = camera::fit_at(&discs, c as f64 / ONE as f64, s as f64 / ONE as f64, room);
        let (lo, hi) = self.zoom_limits();
        let mut cam = Cam { x: libm::round(wx) as i64, y: libm::round(wy) as i64, z: (z as i64).clamp(lo, hi), c, s };
        // The camera's centre is the panel's: it stands off the fit's middle by the big circle's offset from the panel's centre, as `at` does.
        let (dx, dy) = cam.delta(0, self.h / 2 - ay);
        cam.x += dx;
        cam.y += dy;
        (cam, z)
    }

    /// The camera that has arrived at circle i: the circle on the active circle (`arrived`), the circle an app lives in, however much larger than the screen that is (no zoom limit here: arriving, the map's own circle becomes the app's). The camera's centre is the panel's, so it stands off the circle's centre by the active circle's offset from the panel's centre, in world units at the arrived zoom.
    fn at(&self, i: usize) -> Cam {
        let (_, ay, ar) = self.arrived();
        let mut cam = Cam { x: self.deck.circles[i].at.x, y: self.deck.circles[i].at.y, z: (ar << 16) / self.deck.circles[i].r.max(1), c: self.cam.c, s: self.cam.s };
        let (dx, dy) = cam.delta(0, self.h / 2 - ay);
        cam.x += dx;
        cam.y += dy;
        cam
    }

    /// The camera a kist's launch flight lands at (`launch_flight`): circle i centred on the panel and level as `centred` has it, grown until its diameter is the panel's diagonal, so the circle covers every corner of the glass and its icon fills it.
    fn launch_cam(&self, i: usize) -> Cam {
        let c = &self.deck.circles[i];
        let diag = libm::sqrt((self.w * self.w + self.h * self.h) as f64);
        // WHY the floor of 1, as in `centred`: a radius of 0 is a legal circle a tap can land on, and the division would panic.
        Cam { x: c.at.x, y: c.at.y, z: libm::round(diag * (1u64 << 15) as f64 / c.r.max(1) as f64) as i64, c: c.turn.c, s: -c.turn.s }
    }

    /// A kist launched from circle i (`launch` answered STARTED): its glow running from the tap, and the camera flying from the deck as it stands to the circle filling the glass (`launch_cam`), from the display's two images (`prerender_scenes`), while the kist loads; its window wins the glass the moment it shows, landed or not (`launch_arrived`).
    fn launch_flight(&mut self, i: usize, capsule: [u8; 32], t: u64) {
        let to = self.launch_cam(i);
        let from = self.target.unwrap_or(self.cam);
        self.launching = Some(Launching { capsule, from, to, back: false, t });
        let t_s = now();
        let _ = self.send_states(false);
        self.fly(to);
        self.draw();
        let us = |a: u64| a * 1_000_000 / freq();
        let mut l = Line::new();
        let _ = write!(l, "map: launch flight: {}, the first frame sent A#{} us after the tap (the launch answered in A#{} us, the landing image and the first frame A#{} us)\n", if self.fast { "prerendered" } else { "drawn whole" }, us(now() - t), us(t_s - t), us(now() - t_s));
        console(self.grants, l.as_str().as_bytes());
    }

    /// The launched kist's window came to the front (display op 5): its window has the glass, whatever the flight was doing, and the flight ends where it is; the camera goes back to the deck as it stood before the tap, so Deck from the kist brings the deck back as it was (a cut, as before).
    fn launch_arrived(&mut self) {
        let Some(l) = self.launching.take() else { return };
        let mut m = Line::new();
        let _ = write!(m, "map: launch flight: the window in front, seen A#{} ms after the tap ({}; the map asks eight times a second, the display's own line says when it came)\n", (now() - l.t) * 1000 / freq(), if l.back { "the flight had turned back" } else if self.target.is_some() { "mid-flight" } else { "landed" });
        console(self.grants, m.as_str().as_bytes());
        self.cam = l.from;
        self.target = None;
        self.flight = None;
        self.fast = false;
        self.fast_scenes = false;
        self.fade = 0.;
        self.settling = false;
        let _ = self.send_states(false);
    }

    /// The launch flight turns round to the deck as it stood (the kist did not start, or stopped, before its window; Deck pressed with no window yet): its glow back to the kernel's word, and the flight back from where the camera is, on the same images path (`prerender_scenes` draws one whole frame first, the canvas holding where the flight began).
    fn launch_back(&mut self, why: &str) {
        let Some(l) = self.launching.as_mut().filter(|l| !l.back) else { return };
        l.back = true;
        let from = l.from;
        let _ = self.send_states(false);
        self.fly(from);
        self.draw();
        let mut m = Line::new();
        let _ = write!(m, "map: launch flight: back to the deck ({why})\n");
        console(self.grants, m.as_str().as_bytes());
    }

    /// The camera that centres circle i on the panel, tangent to its left and right edges, its face upright (a tapped puck; owner, 2026-11-28: "tap to center and rotate in frame so it's tangent left/right, unlike the full zoom in on a kist").
    /// The centre is the circle's, the zoom puts its radius at half the panel's width (`at` with the active circle's radius made the half width, and no offset), and the turn is the circle's own undone: the display turns the face by the camera's turn times the circle's (display `puck::seen`), so the conjugate leaves it level.
    fn centred(&self, i: usize) -> Cam {
        let c = &self.deck.circles[i];
        // WHY the floor of 1, as in `at`: a radius of 0 is a legal circle (deck.rs: "0 draws nothing") and `hit` takes it at its centre pixel (0 ≤ 0), so a tap can land here with it, and the division would panic.
        Cam { x: c.at.x, y: c.at.y, z: ((self.w / 2) << 16) / c.r.max(1), c: c.turn.c, s: -c.turn.s }
    }

    /// Whether camera `a` shows circle i as `centred(i)` does to within a pixel on the glass: its centre within a pixel of the panel's centre, its radius within a pixel of the half width, its face within a pixel of level at the rim.
    /// WHY a pixel and not equality: the plane let go at the centred view is rescaled to zoom one (`renormalise`), which floors the circle's radius and the camera's place to whole units of the new scale, so the same view comes back up to a pixel off the camera `centred` then computes; a tap there must still read as "already centred", or it flies a sub-pixel flight that moves the zoom off one again.
    fn shows_centred(&self, a: Cam, i: usize) -> bool {
        let c = &self.deck.circles[i];
        let (gx, gy) = a.glass(c.at.x as f64, c.at.y as f64);
        let rim = (c.r * a.z >> 16) - self.w / 2;
        // The face's turn on the glass (the camera's times the circle's, Q28): its sine times the radius in pixels is how far its rim is off level; a positive cosine, so not upside down.
        let (fc, fs) = (a.c * c.turn.c - a.s * c.turn.s, a.s * c.turn.c + a.c * c.turn.s);
        gx.abs() <= 1. && gy.abs() <= 1. && rim.abs() <= 1 && fc > 0 && (fs * (self.w / 2)).abs() <= ONE * ONE
    }

    /// Whether a one-finger drag from circle i is its puck's own (display op 90) rather than the deck's move of it: an answered puck, and the one the camera shows centred, judged by where the camera is going as the tap's centring is (`shows_centred` of the target, else the camera), so a drag during the flight to it is the puck's too.
    fn drags_puck(&self, i: usize) -> bool {
        self.kist(i).is_some_and(|k| k.is_puck() && !k.unanswered()) && self.shows_centred(self.target.unwrap_or(self.cam), i)
    }

    /// A point of a drag on circle i's puck to the display (op 90), which passes it to the puck in its face's frame. The display's answer (`PUCK_HEARS_PRESSES` when the puck hears a finger from its landing).
    fn puck_drag(&self, i: usize, x: i64, y: i64, phase: u8) -> u8 {
        // WHY the casts: the point is a finger on the glass (the touch's own u16 pixels), and i a scene circle, which the display hit-tested, so within the scene's byte (`SCENE_MOST`).
        let mut m = [0u8; 7];
        m[0] = 90;
        m[1] = i as u8;
        m[2..4].copy_from_slice(&(x as u16).to_le_bytes());
        m[4..6].copy_from_slice(&(y as u16).to_le_bytes());
        m[6] = phase;
        let mut r = [0u8; 1];
        call(self.display, &m, &mut r);
        r[0]
    }

    /// Go to `to`: the camera flies there a display frame at a time (`step_cam`), each part of it on the critically damped spring (`spring`) in the space it looks even in (owner, 2026-11-05: the tap's flight follows the settings' snap; 2026-11-06: eased, as the pages are). From rest it eases in; a new target mid-flight keeps the speed the camera has, so a second tap turns the flight without a jolt.
    /// The zoom and the turn spring together about the one screen point the camera now and the target show alike (`camera::Spiral`; owner, 2026-11-15: "one motion ... both at same rate"): from rest everything on the glass turns and grows about that point, which stays put.
    fn fly(&mut self, to: Cam) {
        let mut vel: [f64; 5] = match (self.target, self.flight) {
            (Some(_), Some(f)) => {
                // The camera's speed now: the zoom's, the turn's and the fade's on their springs, the centre's the old pivot point's plus its pivot term's.
                let p: [(f64, f64); 5] = core::array::from_fn(|i| spring(f.off[i], f.vel[i], f.t));
                let (_, cv) = f.spiral.centre(p[0], p[1], p[2], p[3]);
                [cv.0, cv.1, p[2].1, p[3].1, p[4].1]
            }
            _ => [0.; 5],
        };
        let (c, s) = (self.cam.c as f64, self.cam.s as f64);
        let (tc, ts) = (to.c as f64, to.s as f64);
        // The fade's end: the open page when flying to it, the plane when leaving it; on the plane there is no page, the fade at rest at 0, but for a flight between two scenes (`scene_flight`), which fades from 0 where it starts to 1 where it lands, from 0 again if it turns round (its images are made again from where the camera is then).
        let fade_to = match (self.view, self.leaving) {
            (View::Open(_), false) => 1.,
            (View::Open(_), true) => 0.,
            _ => {
                self.fade = 0.;
                vel[4] = 0.;
                if self.scene_flight(to) { 1. } else { 0. }
            }
        };
        let mut off = [(self.cam.x - to.x) as f64, (self.cam.y - to.y) as f64, libm::log(self.cam.z as f64 / to.z as f64), libm::atan2(tc * s - ts * c, tc * c + ts * s), self.fade - fade_to];
        // The centre's part becomes the pivot point's: its offset nought from rest, its speed the camera's less the pivot term's.
        let (spiral, po, pv) = camera::Spiral::start((off[0], off[1]), (vel[0], vel[1]), off[2], off[3], vel[2], vel[3]);
        (off[0], off[1], vel[0], vel[1]) = (po.0, po.1, pv.0, pv.1);
        self.flight = Some(Flight { off, vel, spiral, fade_to, t: 0 });
        self.target = Some(to);
        self.settling = true;
        self.frame_seen = None;
        self.prerender();
    }

    /// A flight to or from the open circle starts (COMPOSITOR.md "The flight, prerendered"): the display is asked to make what it lacks of the flight's two images (op 45), the plane at its camera and the page landed, and the flight then sends only the camera and the fade a frame (op 46). Refused (no free surface, an app in front), the flight draws every frame as before.
    fn prerender(&mut self) {
        self.fast_scenes = false;
        if let (View::Map, Some(to)) = (self.view, self.target) {
            self.prerender_scenes(to);
            return;
        }
        let (View::Open(i), Some(to)) = (self.view, self.target) else {
            self.fast = false;
            return;
        };
        let opening = !self.leaving;
        // Opening: the plane is where the camera is now, the page where it lands. Closing: the plane where it lands, the page as it was landed.
        let (plane, page) = if opening { (self.cam, to) } else { (to, self.page_cam.unwrap_or_else(|| self.at(i))) };
        // Grown as the page needs, as a `Batch` is.
        let mut b: Vec<u8> = Vec::with_capacity(1 << 12);
        b.push(45);
        b.push(opening as u8);
        b.extend_from_slice(&plane.op(true));
        b.extend_from_slice(&page.op(true));
        let put = |b: &mut Vec<u8>, op: &[u8]| {
            b.extend_from_slice(&(op.len() as u16).to_le_bytes());
            b.extend_from_slice(op);
        };
        if opening {
            // The page as landing shows it: laid out with no flight (`page_frame` landed), its region op, its ops, the landed camera.
            let target = self.target.take();
            let mut pb = Batch::new();
            let (cx, cy, r, _) = self.page_frame();
            pb.region(cx, cy, r, self.ground_now());
            match self.view {
                View::Open(i) if i > 0 => self.ask_page(&mut pb, i, true),
                _ => self.settings(&mut pb, true),
            }
            self.rows.clear();
            self.target = target;
            // The page's batch carries its ops whole, each with its length: copied as they are.
            b.extend_from_slice(&pb.b[1..]);
            put(&mut b, &page.op(true));
            self.page_cam = Some(page);
        } else {
            put(&mut b, &plane.op(true));
        }
        let mut r = [0u8; 4];
        let got = call(self.display, &b, &mut r);
        self.fast = got >= 1 && got != ferros_sys::ERR && r[0] == 0;
        let mut l = Line::new();
        let _ = write!(l, "map: flight {}: {}\n", if opening { "in" } else { "out" }, if self.fast { "prerendered" } else { "drawn whole (the display has no room)" });
        console(self.grants, l.as_str().as_bytes());
    }

    /// Whether a flight on the plane to `to` is one between two scenes the display can fly from two images (COMPOSITOR.md "The flight on the plane"): into or out of a circle shown centred (the tap that centres a puck, spinning and growing it to the glass's width; Deck back to the view before it), with nothing else moving on the plane (no circles travelling, no drop targets up, no finger down), so both ends are still pictures.
    fn scene_flight(&self, to: Cam) -> bool {
        let launch = self.launching.is_some_and(|l| to == l.to || to == l.from);
        self.view == View::Map && self.travel.is_none() && !self.drop_up() && !self.touching && (launch || (0..self.deck.n()).any(|i| self.shows_centred(to, i) || self.shows_centred(self.cam, i)))
    }

    /// A flight between two scenes starts (`scene_flight`; COMPOSITOR.md "The flight on the plane"; owner, 2026-11-28: "There's a pretty nasty lag from the 500nm glow and the spin/zoom into the really big icon"): the display is asked (op 45's form 2) to take its canvas as where the flight starts and to draw the scene where it lands once, and each frame then sends only the camera and the fade (op 46, byte 21 of 2), no scene drawn.
    /// The canvas must hold the frame at the camera now: when the last whole frame sent was elsewhere (a flight turned round mid-way, whose frames drew nothing into the canvas), one whole frame here first.
    /// Refused (an app in front, no temporal phases, the canvas not at the camera now), the flight draws every frame whole as before, and the console says so.
    fn prerender_scenes(&mut self, to: Cam) {
        self.fast = false;
        if !self.scene_flight(to) {
            return;
        }
        if self.plane_drawn != Some(self.cam) {
            self.draw();
        }
        let mut m = [0u8; 38];
        m[0] = 45;
        m[1] = 2;
        m[2..20].copy_from_slice(&self.cam.op(true));
        m[20..38].copy_from_slice(&to.op(true));
        let mut r = [0u8; 4];
        let got = call(self.display, &m, &mut r);
        self.fast = got >= 1 && got != ferros_sys::ERR && r[0] == 0;
        self.fast_scenes = self.fast;
        let mut l = Line::new();
        let _ = write!(l, "map: flight on the plane: {}\n", if self.fast { "prerendered" } else { "drawn whole (the display has no room, or its canvas is not at the camera)" });
        console(self.grants, l.as_str().as_bytes());
    }

    /// One display frame of the camera's flight to `target`: each part where its spring has it now — the centre at the pivot point's world offset plus the pivot term (`camera::Spiral`), the zoom at the target's times e to the logarithm's offset (a circle grows by smooth factors), the turn at the target's direction turned by the angle's. Landed, exactly on the target, once every part and its speed are under half a pixel on the screen; then, leaving, the view is the plane again. Returns whether it is still flying.
    fn step_cam(&mut self) -> bool {
        let (Some(t), Some(mut f)) = (self.target, self.flight) else { return false };
        f.t += 1;
        let mut p: [(f64, f64); 5] = core::array::from_fn(|i| spring(f.off[i], f.vel[i], f.t));
        // The centre's offset and speed, pivot term and all, in the pivot point's place from here on.
        let (co, cv) = f.spiral.centre(p[0], p[1], p[2], p[3]);
        (p[0], p[1]) = ((co.0, cv.0), (co.1, cv.1));
        // The fade: from rest the spring never passes its end, and a flight turned round starts it with a speed under ω times its offset (each step keeps that so), so it stays between the plane and the page.
        self.fade = f.fade_to + p[4].0;
        let z = t.z as f64 * libm::exp(p[2].0);
        let (cs, sn) = (libm::cos(p[3].0), libm::sin(p[3].0));
        let (tc, ts) = (t.c as f64, t.s as f64);
        self.cam = Cam {
            // Floored: the centre to a 256th of a world unit, the zoom to a 65536th of a pixel a unit. The turn's two words are left rounded: floored each alone they would shorten the turn's length, which the zoom is reckoned by.
            x: t.x + floor_i64(p[0].0),
            y: t.y + floor_i64(p[1].0),
            z: floor_i64(z),
            c: libm::round(tc * cs - ts * sn) as i64,
            s: libm::round(ts * cs + tc * sn) as i64,
        };
        self.flight = Some(f);
        // On the screen, in pixels: the centre's offset at this zoom (world ×256 at 16.16 pixels a unit), the zoom's and the turn's across the screen's width; each part and its speed.
        let w = self.w as f64;
        // The fade in 1024ths: it lands within a thousandth of its end, so landing on the real page shows no step.
        let px = |i: usize, v: f64| if i < 2 { v.abs() * z / (1u64 << 24) as f64 } else if i < 4 { v.abs() * w } else { v.abs() * (1 << 10) as f64 };
        let still = (0..5).any(|i| px(i, p[i].0) >= 0.5 || px(i, p[i].1) >= 0.5);
        if DEV {
            let left = |i: usize| if f.off[i] == 0. { 0 } else { libm::round(p[i].0 / f.off[i] * 1000.) as i64 };
            let _ = core::fmt::Write::write_fmt(&mut self.flight_trace, format_args!(" {}:z{}t{}", f.t, left(2), left(3)));
        }
        if !still && DEV && !self.flight_trace.is_empty() {
            let l = alloc::format!("map: flight landed (zoom G#{:X}, turn {} mrad at the start): frame:zoom left, turn left, per mille;{}\n", t.z, libm::round(f.off[3] * 1000.) as i64, self.flight_trace);
            console(self.grants, l.as_bytes());
            self.flight_trace.clear();
        }
        if !still {
            self.cam = t;
            self.target = None;
            self.flight = None;
            self.fade = f.fade_to;
            self.fast = false;
            // A launch flight turned round is over once it is back on the deck.
            if self.launching.is_some_and(|l| l.back) {
                self.launching = None;
            }
            if self.leaving {
                self.leaving = false;
                self.view = View::Map;
                self.picker = false;
                // A circle that said why its kist did not start has been read and closed.
                if self.fault.is_some_and(|f| f.2) {
                    self.fault = None;
                }
            }
        }
        still
    }

    /// Draw the frame: the overlay for the view first (what is sent first is on top), then the scene under it through the camera. The one circle is the system's: the device's settings.
    /// Landed on an open circle, the frame is its region (COMPOSITOR.md "The open circle is an app's region"): the ground and the scene made once by the display, the page in front of them, only what changed drawn and published. Flying, or on the plane, every frame is drawn whole.
    fn draw(&mut self) {
        let t_draw0 = ferros_sys::now();
        // The trail (`trail_at`): this frame's place for every circle. A deck whose circles changed in number starts it again, so every frame kept has the same circles.
        if DEV && self.view == View::Map && (self.touching || self.settling) {
            if self.trail_n != self.deck.n() {
                self.trail_at.clear();
                self.trail_xy.clear();
                self.trail_n = self.deck.n();
            }
            self.trail_at.push(t_draw0);
            for i in 0..self.deck.n() {
                let (gx, gy) = self.cam.glass(self.deck.circles[i].at.x as f64, self.deck.circles[i].at.y as f64);
                self.trail_xy.push(((self.w / 2) as f32 + gx as f32, (self.h / 2) as f32 + gy as f32));
            }
            // A run of frames where nothing moved is kept as its first and its last: three alike in a row, and the middle one goes.
            // Measured 2026-12-23: a finger held still on a circle for 25 s left 3000 rows alike, and saying them took the whole kept console.
            let (n, k) = (self.trail_n, self.trail_at.len());
            if n > 0 && k >= 3 && self.trail_xy[(k - 3) * n..(k - 2) * n] == self.trail_xy[(k - 2) * n..(k - 1) * n] && self.trail_xy[(k - 2) * n..(k - 1) * n] == self.trail_xy[(k - 1) * n..] {
                self.trail_at[k - 2] = self.trail_at[k - 1];
                self.trail_at.pop();
                self.trail_xy.truncate((k - 1) * n);
            }
        }
        let mut b = Batch::new();
        // Off the permissions page, its "since you last looked" is let go: the next visit looks again.
        if !(matches!(self.view, View::Open(0)) && PAGES[self.page] == "permissions") {
            self.perm_snap = None;
        }
        // Off the Device page its snapshot is let go (device.rs): the next visit takes its own.
        if !(matches!(self.view, View::Open(0)) && PAGES[self.page] == "device") {
            device::leave(self.display);
        }
        // Flying to or from the open circle on the display's prerendered images, or between two scenes on the plane: the camera now and the fade, nothing drawn (op 46; byte 21 of 2 for the plane's form).
        let scenes = self.fast_scenes && self.view == View::Map;
        if self.fast && self.target.is_some() && (scenes || (!self.fast_scenes && matches!(self.view, View::Open(_)))) {
            self.rows.clear();
            let mut m = [0u8; 22];
            m[0] = 46;
            m[1..19].copy_from_slice(&self.cam.op(true));
            // The fade in 65536ths, floored by the cast; it stays within 0 to 1 (`step_cam`), and the cast holds the landed fade's 65536 at 65535, the field's marker for one whole (the display's `fly_whole`).
            m[19..21].copy_from_slice(&((self.fade * 65536.) as u16).to_le_bytes());
            // The plane's form goes alone, not in a batch: the display's batch runner makes its landing image again or draws it whole from the op as it comes (display main.rs, op 46).
            if scenes {
                m[21] = 2;
                let mut r = [0u8; 4];
                call(self.display, &m, &mut r);
                return;
            }
            b.op(&m[..21]);
            b.send(self.display);
            return;
        }
        let region = matches!(self.view, View::Open(_)) && self.target.is_none();
        if region {
            let (cx, cy, r, _) = self.page_frame();
            self.page_cam = Some(self.cam);
            b.region(cx, cy, r, self.ground_now());
        } else {
            b.op(&[1]);
        }
        self.rows.clear();
        match self.view {
            View::Map => self.drop_draw(&mut b),
            View::Open(0) => self.settings(&mut b, region),
            View::Open(i) => self.ask_page(&mut b, i, region),
        }
        // Flag bit 1: something moves (a finger is down, or a flight, fling or spring goes on): the display may pan by shifting what it drew (COMPOSITOR.md "Pans from the last frame"); a frame without it is drawn whole, at rest.
        let mut cam = [0u8; 19];
        cam[..18].copy_from_slice(&self.cam.op(true));
        cam[13] |= ((self.touching || self.settling) as u8) << 1;
        // Byte 18: the focused circle, the puck this camera shows centred (`shows_centred`, as a tap's centring leaves it), G#FF none (owner, 2026-12-28, of a flag in place of the display's own test of the edges: "I'd say go for it").
        // The deck is the one judge of it: the same test sends the centred puck its taps and its drags, and the display passes this on, so only that puck may ask for the panel's rate.
        cam[18] = if self.view == View::Map { (0..self.deck.n()).find(|&i| self.kist(i).is_some_and(|k| k.is_puck()) && self.shows_centred(self.cam, i)).map_or(0xFF, scene_byte) } else { 0xFF };
        b.op(&cam);
        let t_send = ferros_sys::now();
        b.send(self.display);
        // Measuring an open page's frames while something moves (2026-12-05, GPU-COMPOSE.md 6.14): every 128, the page's build (layout and ops) and the display's call, mean and worst, µs.
        if region && (self.touching || self.settling) {
            let (build, call) = (t_send - t_draw0, ferros_sys::now() - t_send);
            unsafe {
                let m = &mut *(&raw mut PAGE_FRAMES);
                m[0] += 1;
                m[1] += build;
                m[2] += call;
                m[3] = m[3].max(build);
                m[4] = m[4].max(call);
                if m[0] == 128 {
                    let f = ferros_sys::freq();
                    let us = |t: u64| t * 1_000_000 / f;
                    let mut l = Line::new();
                    let _ = write!(l, "map: page, 128 moving frames: build {} us (worst {}), the display's call {} us (worst {})\n", us(m[1] / 128), us(m[3]), us(m[2] / 128), us(m[4]));
                    console(self.grants, l.as_str().as_bytes());
                    *m = [0; 5];
                }
            }
        }
        // What the display's canvas holds now: this plane frame, or on an open circle no plane frame at all.
        self.plane_drawn = (self.view == View::Map).then_some(self.cam);
        // Development builds: the deck at rest under a camera not said before, said with the screen it is for and the circles' extent on it, so a deck that comes back in the wrong place says where it is (2026-11-22, the Pro's deck half a screen high after a jump).
        if DEV && self.view == View::Map && !self.touching && !self.settling && self.cam_said != Some(self.cam) {
            self.cam_said = Some(self.cam);
            let (mut y0, mut y1) = (i64::MAX, i64::MIN);
            for i in 0..self.deck.n() {
                let (_, sy) = self.cam.screen(self.w, self.h, self.deck.circles[i].at.x, self.deck.circles[i].at.y);
                let sr = self.deck.circles[i].r * self.cam.z >> 16;
                y0 = y0.min(sy - sr);
                y1 = y1.max(sy + sr);
            }
            let l = alloc::format!("map: deck at rest: camera x A#{} y A#{} zoom G#{:X} turn A#{} A#{}; screen A#{}x A#{}; the circles from row A#{} to A#{}\n", self.cam.x, self.cam.y, self.cam.z, self.cam.c, self.cam.s, self.w, self.h, y0, y1);
            console(self.grants, l.as_bytes());
        }
    }

    /// How many settings pages there are now: Developer the last of them on development builds, or once the twelve taps made it one.
    fn pages(&self) -> usize {
        if DEV || self.dev { PAGES.len() } else { PAGES.len() - 1 }
    }
    /// Page `p`, round the ring either way.
    /// Settings at the page named `name` (a link's page, from Connections or from its console circle dragged toward the centre): from the plane the settings circle flies open on it, as a tap on it does; already open, it is on that page at once.
    fn show_page(&mut self, name: &str) {
        let Some(p) = PAGES.iter().position(|q| *q == name) else { return };
        self.page = p;
        self.page_dx = 0;
        self.scroll = 0;
        self.fling = 0.;
        self.spring = None;
        // The page itself, not the page picker over it.
        self.picker = false;
        // The settings circle open and staying: the page is enough. Otherwise it opens: from the map (the way back kept), from a kist's circle (how its launch stopped, or its first-launch question; the way back to the map it kept stays), or from its own flight out (`leaving`). Until 2026-11-12 the page was set and a kist's circle stayed open, drawing its own page: Mahere's "it crashed" circle swallowed the first kist offered over USB, which then counted as shown and never opened again.
        if self.view != View::Open(0) || self.leaving {
            if !matches!(self.view, View::Open(_)) {
                self.back = Some(self.cam);
            }
            let to = self.at(0);
            self.view = View::Open(0);
            self.leaving = false;
            self.fly(to);
        }
        self.settling = true;
        self.frame_seen = None;
        self.draw();
    }

    fn wrap(&self, p: isize) -> usize {
        p.rem_euclid(self.pages() as isize) as usize
    }
    /// Where the open page stands on the panel now: centre, radius and its layout unit in 256ths of a pixel. While the camera flies, on the circle as the camera shows it, so the page grows and shrinks with it and nothing pops in on arrival; landed, exactly the arrived circle. The unit is a 48th of the width at the circle's arrived size (28 px on husky: the page as it stood at 1344 px), times the UI scale, 2^(s/64): the device's (preference 14), or the pinch's while one goes on.
    fn page_frame(&self) -> (i64, i64, i64, i64) {
        let (ax, ay, ar) = self.arrived();
        let s = self.scale_live.unwrap_or(ferros_sys::ui_scale() as f32);
        let k = libm::exp2f(s / 64.);
        let unit = |r: i64| ((self.w << 8) * r / (48 * ar)) as f32 * k;
        match (self.view, self.target) {
            (View::Open(i), Some(_)) => {
                let (sx, sy) = self.cam.screen(self.w, self.h, self.deck.circles[i].at.x, self.deck.circles[i].at.y);
                let r = (self.deck.circles[i].r * self.cam.z) >> 16;
                (sx, sy, r, unit(r) as i64)
            }
            _ => (ax, ay, ar, unit(ar) as i64),
        }
    }
    /// The open circle's ground now (look.rs): the page's family's deep tint; while the strip turns between pages of two families, the two mixed in light by how far it has turned, sin²(π/2 · its offset in screens), so the ground passes from one to the other with no step and no kink (the weight's slope is the same either side of the half screen where the page changes). A kist's question and its notes are the device's.
    fn ground_now(&self) -> u32 {
        if self.view != View::Open(0) {
            return look::look(look::Family::Device).ground;
        }
        let fa = look::family(PAGES[self.page]);
        let a = look::look(fa).ground;
        if self.page_dx == 0 || self.picker {
            return a;
        }
        // The neighbour the strip shows: the page before on the left while it is pulled right, else the page after.
        let fb = look::family(PAGES[self.wrap(self.page as isize + if self.page_dx > 0 { -1 } else { 1 })]);
        if fb == fa {
            return a;
        }
        let s = libm::sinf(core::f32::consts::FRAC_PI_2 * self.page_dx.abs() as f32 / self.w as f32);
        look::blend(a, look::look(fb).ground, s * s)
    }
    /// The settings' layout unit in 256ths of a pixel, as the page stands now (`page_frame`).
    fn unit(&self) -> i64 {
        self.page_frame().3
    }
    /// The settings' bands, from the circle as the page stands now: the titles' baseline just under its top (under the camera, landed), and the band the page lives in (top, bottom).
    fn bands(&self) -> (i64, i64, i64) {
        let (_, cy, r, uq) = self.page_frame();
        let title = cy - r + (4 * uq >> 8);
        (title, title + (3 * uq >> 8), cy + r - (4 * uq >> 8))
    }
    /// How far page `p` scrolls: what of it does not fit its band.
    /// The console's text since the Log page last read it, onto `log` (kernel SYS_CONSOLE), as much as the kernel's ring holds: what `log` holds past the ring's length goes, from a line's start, so the page shows the console as the kernel keeps it and no more.
    /// A move of the position larger than the bytes given is text the ring let go of before this read: an ellipsis line stands for it.
    fn log_take(&mut self) {
        let mut buf = [0u8; 1 << 12];
        loop {
            let before = LOG_AT.load(core::sync::atomic::Ordering::Relaxed);
            let Some(n) = ferros_sys::console_since(&mut buf, &LOG_AT) else { return };
            let after = LOG_AT.load(core::sync::atomic::Ordering::Relaxed);
            if after - before > n as u64 {
                self.log.extend_from_slice("\u{2026}\n".as_bytes());
            }
            self.log.extend_from_slice(&buf[..n]);
            if n < buf.len() {
                break;
            }
        }
        if self.log.len() > ferros_console::RING {
            let cut = self.log.len() - ferros_console::RING;
            let cut = self.log[cut..].iter().position(|&c| c == b'\n').map_or(cut, |k| cut + k + 1);
            self.log.drain(..cut);
        }
    }
    /// The console's lines, the last one's newline not making an empty line after it.
    fn log_lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
        text.strip_suffix(b"\n").unwrap_or(text).split(|&c| c == b'\n')
    }
    /// Where a Log row's line breaks, as `row` breaks a row's words: at `fits` bytes, back at the last space when there is one, on a character boundary.
    /// As `row` has it: a line that takes nothing would never end the caller's loop, so at least one character goes.
    fn log_cut(rest: &str, fits: usize) -> usize {
        let cut = if rest.len() <= fits {
            rest.len()
        } else {
            let mut f = fits;
            while !rest.is_char_boundary(f) {
                f -= 1;
            }
            rest[..f].rfind(' ').map_or(f, |k| k + 1)
        };
        if cut == 0 { rest.chars().next().map_or(rest.len(), char::len_utf8) } else { cut }
    }
    /// The Log page's height as `draw_page` lays it out (the same wrap, `log_cut`, at the note size): its rows a line's height apart, then a unit and a half under the last and a unit to the page's end.
    /// The words run from the card's gutter to its edge: the card a unit inside the half width either side (sheet.rs), the words a unit inside that.
    fn log_height(&self) -> i64 {
        let uq = self.unit();
        let uu = |n: i64, d: i64| n * uq / (d << 8);
        let fits = ((self.w - 4 * (uq >> 8)) * 8 / (uu(7, 8) * 5)) as usize;
        let mut rows = 0i64;
        for line in Self::log_lines(&self.log) {
            let line = alloc::string::String::from_utf8_lossy(line);
            let mut rest = line.trim_end();
            loop {
                rest = rest[Self::log_cut(rest, fits)..].trim_start();
                rows += 1;
                if rest.is_empty() {
                    break;
                }
            }
        }
        rows * uu(3, 2) + uu(3, 1)
    }
    fn scroll_max(&self, p: usize) -> i64 {
        let (_, top, bottom) = self.bands();
        (self.page_h[p] - (bottom - top)).max(0)
    }

    /// The settings (owner, 2026-11-05): the pages a ring, the page on show inscribed in the circle an app lives in, its title large at the top with its neighbours' small and dim either side; a swipe across goes round the ring, up and down scrolls a page longer than its band. Laid out in 48ths of the width (`unit`).
    fn settings(&mut self, b: &mut Batch, region: bool) {
        let (cx, cy, r, uq) = self.page_frame();
        // Lengths in the unit, from its 256ths (uq): k units over d, rounded once, so the page scales smoothly through a flight or a pinch.
        let uu = |n: i64, d: i64| n * uq / (d << 8);
        let (title_y, _, _) = self.bands();
        // The titles ride the circle (owner, 2026-11-07: "rotate around with the circle", not slid left and right and clipped, not spun about themselves, no vertical skew): each page's title stands on the arc about the circle's centre through the title's place, a page apart by the angle whose arc is the screen's width, so at the top a title moves with the finger. Turning from one page to the next the outgoing title rides the arc away and the incoming one rides in from the other side, each turned to its place on the arc (its baseline the arc's tangent), at one size. Each is drawn at α = cos²(π · its offset in pages), gone at half a page with α's slope 0 there, so the hand-over is C¹. The offset is the finger's or its spring's, counted in display frames: the motion has no clock of its own.
        let span = uu(18, 1);
        let size = uu(2, 1);
        // The ink's centre about 0.36 of an em over the baseline (as the display centres turned text), and its distance from the circle's centre: the arc's radius.
        let (ink_y, cyf) = ((title_y - size * 23 / 64) as f64, cy as f64);
        let arc = cyf - ink_y;
        let per_page = self.w as f64 / arc;
        let t = self.page_dx as f64 / self.w as f64;
        // The page picker's head is the ferros logo, no words (owner, 2026-11-28): the titles are the pages', and the root is ferros itself.
        if self.picker {
            b.logo(cx, libm::round(ink_y) as i64, size);
        }
        for k in -1isize..=1 {
            if self.picker {
                break;
            }
            let d = k as f64 + t;
            let v = libm::cos(core::f64::consts::PI * d);
            // In 256ths, floored by the cast, which holds a whole title's 256 at 255.
            let alpha = (v * v * 256.) as u8;
            // Past half a page (or so near it that nothing would show) the title is gone.
            if d.abs() >= 0.5 || alpha == 0 {
                continue;
            }
            // Its angle round the circle from straight up, clockwise as the strip moves right.
            let phi = d * per_page;
            let (c, s) = (libm::cos(phi), libm::sin(phi));
            let (x, y) = (cx as f64 + arc * s, cyf - arc * c);
            let p = self.wrap(self.page as isize + k);
            b.turned(libm::round(x) as i64, libm::round(y) as i64, size as u16, white(), alpha, libm::round(c * 16384.) as i16, libm::round(s * 16384.) as i16, page_title(PAGES[p]));
        }
        // The neighbours are still a tap away, either side of the title where their titles stood.
        for k in [-1i8, 1] {
            let x = cx + k as i64 * span;
            self.push_row(x - span / 2, x + span / 2, title_y - uu(2, 1), title_y + uu(1, 1), Choice::Page(k));
        }
        // The title itself: a tap brings up the page picker (owner, 2026-11-08: "a vertical scrolling settings picker that comes up with just titles when you click on the title"), a tap again puts it away.
        self.push_row(cx - span / 2, cx + span / 2, title_y - uu(2, 1), title_y + uu(1, 1), Choice::Picker);
        // The title band is the page's ground, opaque (owner, 2026-11-28: the permissions page's scrolled rows drew thru the title): the page's rows were laid out from its band's top less the scroll and sent whole wherever that put them, the titles' text the only thing over them and nothing between, so a row scrolled up drew in the title's rows and, past the circle's top, over the wallpaper. The display now draws what follows only from the band's top to the circle's foot (op 20), and a row's tap counts only there.
        let (_, band_top, _) = self.bands();
        // The page's rows scroll in their band (op 93): what a vertical drag moves (`vscroll`) kept out of the ops.
        b.scroll_band(band_top, cy + r, self.vscroll());
        let taps = self.rows.len();
        if self.picker {
            self.draw_picker(b, cx);
        } else {
            let cur = self.page;
            // Each page's height at the unit it is drawn at, laid out first into a batch that is not sent (not live, so no rows): its centring needs it, and the unit changes every frame of a flight (a page never laid out was centred as empty, 2026-11-05).
            for k in -1isize..=1 {
                let p = self.wrap(cur as isize + k);
                self.draw_page(&mut Batch::new(), p, cx, false);
            }
            self.draw_page(b, cur, cx + self.page_dx, true);
            if self.page_dx > 0 {
                let p = self.wrap(cur as isize - 1);
                self.draw_page(b, p, cx + self.page_dx - self.w, false);
            } else if self.page_dx < 0 {
                let p = self.wrap(cur as isize + 1);
                self.draw_page(b, p, cx + self.page_dx + self.w, false);
            }
        }
        // A row scrolled under the title band is not drawn there, nor tapped: its tap is cut to the band (the titles' own taps are above, kept).
        let mut k = taps;
        while k < self.rows.len() {
            let t = &mut self.rows[k];
            if t.3 <= band_top {
                self.rows.remove(k);
            } else {
                // WHY the max: a row straddling the band's top is drawn only below it (op 20), so only that part takes its tap; above it the title's taps and the band are the person's to touch.
                t.2 = t.2.max(band_top);
                k += 1;
            }
        }
        // The page out to the circle itself, which the display's hairline draws over; a region's ground is its region op's, made once. Under the title band too: the band op before it set back to the whole screen.
        if !region {
            b.band(-32768, 32767);
            b.disc(cx, cy, r, self.ground_now());
        } else {
            // The scroll band closed, its rows still the band (op 20): whatever is drawn after the page is clipped as before and not scrolled.
            b.band(band_top, cy + r);
        }
    }

    /// The first-launch question (owner, 2026-11-08), inscribed in the kist's open circle: its name, then each asked want not yet answered (never the implicit set, ferros_kist::IMPLICIT: owner, 2026-11-12, "Yes on the implicit set"), its switch as the person has it (`ask`, started from their defaults: out of the box every one off) and the developer's reason under it, then "start". Asked once for this person and this kist, on every device of theirs; a kist itself can never ask.
    fn ask_page(&mut self, b: &mut Batch, i: usize, region: bool) {
        let (cx, cy, r, uq) = self.page_frame();
        let uu = |n: i64, d: i64| n * uq / (d << 8);
        let half = self.w / 2;
        let (title_y, top, bottom) = self.bands();
        let Some(k) = self.kist(i).cloned() else { return };
        // A live note's page first (notes.rs): the takeover is the system's, over any question.
        if self.live_page(b, i, region) {
            return;
        }
        b.text(cx, title_y, uu(2, 1) as u16, white(), 1, &k.name);
        // Opened on why its launch did not start (`show_fault`): that, in the person's language, and nothing to tap; a tap outside closes it, and a tap on the circle again asks again.
        if let Some((_, why, true)) = self.fault.filter(|f| f.0 == k.capsule) {
            let reason = why_words(why);
            let y = (top + bottom) / 2;
            let head = if ferros_kist::launch::why::stopped(why) { say(Say::Stopped(&k.name)) } else { say(Say::CouldNotStart(&k.name)) };
            b.text(cx, y - uu(1, 1), uu(5, 4) as u16, white(), 1, head.as_str());
            b.text(cx, y + uu(1, 1), uu(1, 1) as u16, grey(), 1, tr(reason));
            if !region {
                b.disc(cx, cy, r, self.ground_now());
            }
            return;
        }
        // The wants asked before it starts: those marked asked at launch and never answered (docs/KISTS.md "Asking at use"); every other is asked when it is used.
        let open: alloc::vec::Vec<usize> = (0..k.wants.len()).filter(|&j| k.wants[j].due_at_launch()).collect();
        // Nothing left to ask (the question just answered, its circle flying back to the deck; or a page that went while the circle stayed open): its name alone, never the question with no switch and a start button, which reads as the person's answers lost.
        if open.is_empty() {
            if !region {
                b.disc(cx, cy, r, self.ground_now());
            }
            return;
        }
        // The rows' height, centred in the band: a line saying what this is, each want two lines, then start.
        let pitch = uu(7, 2);
        let h = uu(3, 1) + open.len() as i64 * pitch + uu(4, 1);
        let mut y = (top + bottom - h) / 2 + uu(2, 1);
        b.text(cx, y, uu(1, 1) as u16, grey(), 1, tr(Msg::AsksForOnce));
        y += uu(3, 1);
        let live = self.target.is_none();
        for &j in &open {
            let w = &k.wants[j];
            let on = self.ask >> j & 1 == 1;
            // Its checkbox (COMPOSITOR.md "Controls"), the label white when on.
            let (sw, colours, tick) = mark_look(uu(5, 4), look::look(look::Family::Device).accent);
            b.mark(50, cx, y - uu(1, 2), uu(5, 4), uu(1, 1), sw, on as u8 | ((on && tick) as u8) << 1, [colours[0], colours[1], if on { white() } else { grey() }, colours[3]], right_name(w.right as usize));
            b.text(cx, y + uu(3, 2), uu(7, 8) as u16, dim(), 1, &w.reason);
            if live {
                self.push_row(cx - half, cx + half, y - uu(2, 1), y + uu(3, 2), Choice::AskWant(j as u8));
            }
            y += pitch;
        }
        y += uu(1, 1);
        // The button that starts it: fluor's, held while a finger is on it.
        // The device family's control colour (look.rs), the theme's plain fill under the finger, as every page's buttons.
        let lk = look::look(look::Family::Device);
        let plain = ferros_sys::theme::current().button[0];
        b.button(cx, y - uu(1, 2), uu(16, 1), uu(2, 1), uu(3, 2), [if self.pressed == Some(Choice::AskGo) { plain } else { lk.control }, lk.rim, lk.ground, white()], tr(Msg::Start));
        if live {
            self.push_row(cx - half, cx + half, y - uu(2, 1), y + uu(1, 1), Choice::AskGo);
        }
        if !region {
            b.disc(cx, cy, r, self.ground_now());
        }
    }

    /// The page picker's rows: their pitch and the size of their titles, in the unit (`unit`), and how far the list scrolls (what of it does not fit the page's band).
    fn picker_metrics(&self) -> (i64, i64, i64) {
        let uq = self.unit();
        let (_, top, bottom) = self.bands();
        let pitch = 3 * uq >> 8;
        let size = 3 * uq / (2 << 8);
        // WHY the floor: a list shorter than the band does not scroll at all.
        (pitch, size, (self.picker_layout().2 - (bottom - top)).max(0))
    }

    /// The root list's layout (the page picker; owner, 2026-11-28: grouped row cards with chevrons): each family's pages in `PAGES`' order one card (look.rs `FAMILIES`: the device, people, connections, developer), a section label over each but the device's (the catalogs have no word for it), a unit between cards. As each page's row top from the list's top (by page), each label's family and baseline from the list's top, and the list's height.
    fn picker_layout(&self) -> (Vec<i64>, Vec<(look::Family, i64)>, i64) {
        let uq = self.unit();
        let uu = |n: i64, d: i64| n * uq / (d << 8);
        let pitch = 3 * uq >> 8;
        let mut tops = alloc::vec![0i64; self.pages()];
        let mut labels = Vec::new();
        let mut y = 0;
        for f in look::FAMILIES {
            let mut first = true;
            for p in (0..self.pages()).filter(|&p| look::family(PAGES[p]) == f) {
                if first {
                    first = false;
                    if y > 0 {
                        y += uu(1, 1);
                    }
                    if f != look::Family::Device {
                        labels.push((f, y + uu(2, 1)));
                        y += uu(3, 1);
                    }
                }
                tops[p] = y;
                y += pitch;
            }
        }
        (tops, labels, y)
    }

    /// The page picker (owner, 2026-11-08; grouped 2026-11-28): every page's title, a row each on its family's card in that family's colours (look.rs), a hairline between rows, a chevron at each row's edge, the open page's title white and the rest in the family's note colour, the list scrolled by `pick_scroll`; a tap on a row opens that page. Only the rows meeting the band are sent (the band op cuts the rest at the title); the text moves, nothing is laid out again.
    fn draw_picker(&mut self, b: &mut Batch, cx: i64) {
        let (_, top, bottom) = self.bands();
        let (pitch, size, _) = self.picker_metrics();
        let (tops, labels, _) = self.picker_layout();
        let uq = self.unit();
        let live = self.page_dx == 0;
        let seen = |t: i64, h: i64| t + h > top && t < bottom;
        for f in look::FAMILIES {
            let sh = sheet::Sheet::new(cx, self.w / 2, uq, self.w, self.h, live, look::look(f));
            let ps: Vec<usize> = (0..self.pages()).filter(|&p| look::family(PAGES[p]) == f).collect();
            let (Some(&p0), Some(&pn)) = (ps.first(), ps.last()) else { continue };
            for (j, &p) in ps.iter().enumerate() {
                // The row's band and its baseline, about two thirds down it.
                let row_top = top + tops[p] - self.pick_scroll;
                if !seen(row_top, pitch) {
                    continue;
                }
                let base = row_top + pitch * 2 / 3;
                if j > 0 {
                    sh.rect(b, sh.gutter(), row_top, sh.edge(), row_top + sh.uu(1, 16), sh.look.ground);
                }
                b.text(sh.gutter(), base, size as u16, if p == self.page { white() } else { sh.look.note }, 0, page_title(PAGES[p]));
                sh.chevron(b, base);
                sh.tap(self, row_top, row_top + pitch, Choice::Pick(p as u8));
            }
            let (y0, y1) = (top + tops[p0] - self.pick_scroll, top + tops[pn] + pitch - self.pick_scroll);
            if seen(y0, y1 - y0) {
                sh.ground(b, y0, y1, false, None);
            }
        }
        for (f, ly) in labels {
            let y = top + ly - self.pick_scroll;
            if seen(y - uq / 256, uq / 256) {
                let words = match f {
                    look::Family::People => Msg::PagePeople,
                    look::Family::Connections => Msg::PageConnections,
                    _ => Msg::PageDeveloper,
                };
                b.text(cx - self.w / 2 + 3 * uq / (2 << 8), y, (uq >> 8) as u16, grey(), 0, tr(words));
            }
        }
    }

    /// What a vertical drag and its fling move: the open page's scroll, or the page picker's while it is up; and how far it goes.
    fn vscroll(&self) -> i64 {
        if self.picker { self.pick_scroll } else { self.scroll }
    }
    fn vscroll_max(&self) -> i64 {
        if self.picker { self.picker_metrics().2 } else { self.scroll_max(self.page) }
    }
    fn set_vscroll(&mut self, v: i64) {
        if self.picker {
            self.pick_scroll = v;
        } else {
            self.scroll = v;
        }
    }

    /// Page `p` centred on x = `cx`: centred in its band when it fits, else from the band's top less the scroll. `live`: the page on show, whose rows a tap reaches (only once the strip has settled on it).
    /// Laid out as cards on the page's ground in its family's hue (sheet.rs, look.rs; owner, 2026-11-28: "most UI elements blend together too much"; COMPOSITOR.md "Cards"): every helper below draws a row on the open card, a section label or a split closes it, and the page's end closes the last.
    fn draw_page(&mut self, b: &mut Batch, p: usize, cx: i64, live: bool) {
        let uq = self.unit();
        let uu = |n: i64, d: i64| n * uq / (d << 8);
        let (_, top, bottom) = self.bands();
        let fits = self.page_h[p] <= bottom - top;
        let y0 = if fits { (top + bottom - self.page_h[p]) / 2 } else { top - if live { self.scroll } else { 0 } };
        let hit = live && self.page_dx == 0;
        let half = self.w / 2;
        let sh = &sheet::Sheet::new(cx, half, uq, self.w, self.h, hit, look::look(look::family(PAGES[p])));
        let (gut, edge) = (sh.gutter(), sh.edge());
        // The first card's top at the page's top.
        let mut y = y0 + uu(2, 1);
        // A row of words, left from the gutter, wrapped at spaces to the card's width (owner, 2026-11-10: "this device is asking your fleet for its rela" ran off the screen with room below): as many words as fit a line by the typeface's average advance (five eighths of its size, as `fact` judges it), the lines a row and a half apart, the whole of it one tap target as wide as the card.
        // A heading (a unit and a half or larger: a kist's name over its card) stands alone on the page's ground, centred, closing the card above; a note's size continues the row above it (the reason under a switch); anything else is a row of its own. A row that opens something (a kist's card, a link's page) carries a chevron at its edge.
        let row = |m: &mut Map, b: &mut Batch, y: &mut i64, px: i64, colour: u32, t: &str, what: Option<Choice>| {
            let heading = px >= uu(3, 2);
            if heading {
                sh.close(b, y);
            } else if px < uu(5, 4) {
                sh.more(b, *y);
            } else {
                sh.row(b, *y);
            }
            let opens = !heading && matches!(what, Some(Choice::Card(_) | Choice::Link(_) | Choice::SoundAt(_) | Choice::PandokOpen));
            let (x, align, width) = if heading { (cx, 1, 2 * half - uu(2, 1)) } else { (gut, 0, edge - gut - if opens { uu(2, 1) } else { 0 }) };
            let fits = (width * 8 / (px * 5)) as usize;
            let colour = if heading { colour } else { sh.ink(colour) };
            let y0 = *y;
            if opens {
                sh.chevron(b, y0);
            }
            // A `\n` is a forced line break (the shared fleet text's contract, fgtw text.rs); each line between is wrapped at spaces.
            for (k, para) in t.split('\n').enumerate() {
                if k > 0 {
                    *y += uu(3, 2);
                }
                let mut rest = para;
                loop {
                    let cut = if rest.len() <= fits {
                        rest.len()
                    } else {
                        let mut f = fits;
                        while !rest.is_char_boundary(f) {
                            f -= 1;
                        }
                        // A word longer than the line is cut where the line ends.
                        rest[..f].rfind(' ').map_or(f, |k| k + 1)
                    };
                    // WHY: a line that takes nothing (fewer than one character fits: a page narrower than a glyph, or a first character wider in bytes than the line) would leave `rest` as it was and never end the loop. PROOF: every other case cuts at least one byte (rfind's k + 1, or f past a boundary). A line takes at least its first character.
                    let cut = if cut == 0 { rest.chars().next().map_or(rest.len(), char::len_utf8) } else { cut };
                    b.text(x, *y, px as u16, colour, align, rest[..cut].trim_end());
                    rest = rest[cut..].trim_start();
                    if rest.is_empty() {
                        break;
                    }
                    *y += uu(3, 2);
                }
            }
            if !heading {
                sh.at(*y);
            }
            if let (false, Some(c)) = (heading, what) {
                sh.tap(m, y0 - uu(2, 1), *y + uu(1, 1), c);
            }
            *y += uu(3, 1);
        };
        // The open card closed (a group of rows ends; the next row starts a card of its own), and a section label over the next card.
        let split = |b: &mut Batch, y: &mut i64| sh.close(b, y);
        let label = |b: &mut Batch, y: &mut i64, t: &str| sh.label(b, y, t);
        // The controls (COMPOSITOR.md "Controls"), each a row of its card, tappable across the card. A button: fluor's pill, sixteen units wide (a longer label grows it), two high, centred on the text's middle, in the family's control colour inside its rim, and in the theme's plain fill while a finger is down on it or while `armed` (the first tap of two).
        let button = |m: &mut Map, b: &mut Batch, y: &mut i64, t: &str, armed: bool, what: Option<Choice>| {
            sh.row(b, *y);
            let plain = ferros_sys::theme::current().button[0];
            let down = armed || what.is_some() && m.pressed == what;
            b.button(cx, *y - uu(1, 2), uu(16, 1), uu(2, 1), uu(5, 4), [if down { plain } else { sh.look.control }, sh.look.rim, sh.look.ground, white()], t);
            if let Some(c) = what {
                sh.tap(m, *y - uu(2, 1), *y + uu(1, 1), c);
            }
            *y += uu(3, 1);
        };
        // A checkbox (op 50) or a radio button (op 49) at the gutter with its label after it, the mark a unit across: filled with the family's hue when on (`mark_look`), the label white when on and in the note colour when off. `using`: a right in use now, the for-you bead's 400 nm mark at the row's edge (owner, 2026-11-28: in place of the words "using now").
        let mark_used = |m: &mut Map, b: &mut Batch, y: &mut i64, op: u8, t: &str, on: bool, what: Option<Choice>, using: bool| {
            sh.row(b, *y);
            let (sw, colours, tick) = mark_look(uu(5, 4), sh.look.accent);
            let state = on as u8 | ((on && tick) as u8) << 1 | 4;
            b.mark(op, gut, *y - uu(1, 2), uu(5, 4), uu(1, 1), sw, state, [colours[0], colours[1], if on { white() } else { sh.look.note }, colours[3]], t);
            if using {
                sh.bead(b, *y);
            }
            if let Some(c) = what {
                sh.tap(m, *y - uu(2, 1), *y + uu(1, 1), c);
            }
            *y += uu(3, 1);
        };
        let mark = |m: &mut Map, b: &mut Batch, y: &mut i64, op: u8, t: &str, on: bool, what: Option<Choice>| mark_used(m, b, y, op, t, on, what, false);
        // A radio group (op 49, state bit 2): one choice of several, each a row with its mark at the gutter; `now` the one chosen, `what` each one's choice.
        let radios = |m: &mut Map, b: &mut Batch, y: &mut i64, names: &[&str], now: usize, what: &dyn Fn(usize) -> Choice| {
            let (px, mk) = (uu(5, 4), uu(1, 1));
            let (sw, colours, _) = mark_look(px, sh.look.accent);
            for (v, n) in names.iter().enumerate() {
                sh.row(b, *y);
                let on = v == now;
                b.mark(49, gut, *y - uu(1, 2), px, mk, sw, on as u8 | 4, [colours[0], colours[1], if on { white() } else { sh.look.note }, colours[3]], n);
                sh.tap(m, *y - uu(2, 1), *y + uu(1, 1), what(v));
                *y += uu(3, 1);
            }
        };
        // A slider (op 48): fluor's, the family's hue up to the knob, black past it, the knob the theme's text colour; its knob a unit across and its track a quarter of that thick (fluor's proportions); on the row above's card (its name), its tap a unit and a half either side.
        let slider = |m: &mut Map, b: &mut Batch, y: &mut i64, what: Choice| {
            sh.more(b, *y);
            let (a, z) = m.track(cx);
            let kr = uq >> 1;
            b.slider(a, z, *y, kr >> 2, kr, m.slider_t(what, cx), sh.look.accent, 0, white());
            sh.tap(m, *y - uu(3, 2), *y + uu(3, 2), what);
            sh.at(*y + uu(1, 2));
            *y += uu(4, 1);
        };
        // A fact: its name at the gutter in the family's note colour, its value at the edge in white. A value too long for the room beside its name (an IPv6 address; owner, 2026-11-10: "should wrap when it hits the edge of the screen") goes under it, broken after its own separators (`seps`) onto as many lines as it needs, each ending at the edge. The map has no font metrics (the display has them): a character is taken as five eighths of the size, wider than the face's digits, so a line errs short.
        let fact_at = |b: &mut Batch, y: &mut i64, name: &str, value: &str, seps: &[char]| {
            sh.row(b, *y);
            let px = uu(5, 4);
            let est = |t: &str| t.chars().count() as i64 * px * 5 / 8;
            b.text(gut, *y, px as u16, sh.look.note, 0, name);
            if est(value) <= edge - gut - est(name) - uu(1, 1) {
                b.text(edge, *y, px as u16, white(), 2, value);
            } else {
                // The card's width less a unit either side is always tens of characters, so a line is never empty.
                let fits = ((edge - gut - uu(2, 1)) * 8 / (px * 5)) as usize;
                let mut rest = value;
                loop {
                    *y += uu(3, 2);
                    let cut = if rest.len() <= fits {
                        rest.len()
                    } else {
                        let mut f = fits;
                        while !rest.is_char_boundary(f) {
                            f -= 1;
                        }
                        rest[..f].rfind(seps).map_or(f, |k| k + 1)
                    };
                    b.text(edge, *y, px as u16, white(), 2, &rest[..cut]);
                    rest = &rest[cut..];
                    if rest.is_empty() {
                        break;
                    }
                }
            }
            sh.at(*y);
            *y += uu(2, 1) + uu(1, 4);
        };
        let fact = |b: &mut Batch, y: &mut i64, name: &str, value: &str| fact_at(b, y, name, value, &[' ']);
        let fact_wrap = |b: &mut Batch, y: &mut i64, name: &str, value: &str| fact_at(b, y, name, value, &[':', ' ', '.']);
        let small = uu(5, 4);
        let note = uu(7, 8);
        // A note under the control above it, small, in the family's note colour on its card: a message's lines ('\n' between them, each wrapped to the card), the first a unit over `y` and each next a unit and a half lower, `y` then past them all (where the two-line notes always left it).
        let notes = |b: &mut Batch, y: &mut i64, t: &str| {
            sh.more(b, *y - uu(1, 1));
            let mut n = 0;
            for line in t.split('\n') {
                for l in wrap_lines(line, edge - gut, note) {
                    b.text(gut, *y - uu(1, 1) + n * uu(3, 2), note as u16, sh.ink(dim()), 0, l);
                    n += 1;
                }
            }
            sh.at(*y - uu(1, 1) + (n - 1) * uu(3, 2));
            *y += n * uu(3, 2);
        };
        // Rows for a message of several lines ('\n' a forced break; each line still wrapped at its spaces by `row`).
        let rows = |m: &mut Map, b: &mut Batch, y: &mut i64, px: i64, colour: u32, t: &str| {
            for line in t.split('\n') {
                row(m, b, y, px, colour, line, None);
            }
        };
        // A typed setting (typed.rs, its index in `typed::ALL`): its name with its value in words (a level's name alone, its slider says it), its slider under it on the same row, the value under a finger as it moves.
        let typed_row = |m: &mut Map, b: &mut Batch, y: &mut i64, i: usize| {
            let s = typed::ALL[i];
            let what = Choice::Typed(i as u8);
            let v = match m.slide {
                Some((c, t)) if c == what => s.value(t),
                _ => s.now(),
            };
            let mut words = Line::new();
            s.words(v, &mut words);
            if words.as_str().is_empty() {
                sh.row(b, *y);
                b.text(gut, *y, small as u16, sh.look.note, 0, tr(s.name));
                *y += uu(2, 1);
            } else {
                fact(b, y, tr(s.name), words.as_str());
            }
            slider(m, b, y, what);
        };
        match PAGES[p] {
            "appearance" => {
                // Whose choices these are (docs/SETTINGS.md "What follows the person"): the identity's, the same on all the person's devices that follow it, or this device's own. A kernel from before 2026-12-11 has no such choice and shows none.
                if let Some(on) = follow_group_on("appearance") {
                    mark(self, b, &mut y, 50, tr(Msg::FollowMyIdentity), on, Some(Choice::FollowIdentity));
                    if on {
                        notes(b, &mut y, tr(Msg::SetHereAllFollow));
                    }
                    split(b, &mut y);
                }
                // The themes as swatches, a card of their own: each its ground with its ring around it, the one in use with its mark colour at the centre, its name beneath.
                let now_t = ferros_sys::theme::index();
                sh.row(b, y - uu(1, 1));
                for (i, t) in ferros_sys::theme::THEMES.iter().enumerate() {
                    let x = cx + (2 * i as i64 - 3) * uu(3, 1);
                    if i == now_t {
                        // The chosen one's dot in its theme's mark colour, as a radio's (white in the default theme; owner, 2026-11-08: "no amber").
                        b.disc(x, y, uu(1, 2), t.mark);
                    }
                    b.disc(x, y, uu(2, 1) - uu(1, 4), t.plane);
                    b.disc(x, y, uu(2, 1), t.ring);
                    b.text(x, y + uu(3, 1) + uu(1, 2), note as u16, if i == now_t { white() } else { sh.look.note }, 1, theme_name(i));
                    if hit {
                        self.push_row(x - uu(3, 1), x + uu(3, 1), y - uu(2, 1) - uu(1, 2), y + uu(4, 1), Choice::Theme(i as u8));
                    }
                }
                sh.at(y + uu(7, 2));
                y += uu(7, 1);
                split(b, &mut y);
                // Brightness: a typed setting (typed.rs), continuous, dimmest on the left, dragged or tapped (owner, 2026-11-08: "sliders (for brightness)", "why's brightness not continuous?"); the brightness ring's tap opens this page, and its drag down sets the same preference (QUICK.md "Quick pages").
                // While the display's white is paper the room sets it (owner, 2026-12-04: "When set to relative, the brightness slider should def grey out"): the name, the track and the knob drawn grey at the kept value, no tap target, and the note under it; the slider answers again the moment the mode changes (quick.rs `bright_inert`).
                if quick::bright_inert() {
                    let what = Choice::Typed(typed::BRIGHTNESS as u8);
                    sh.row(b, y);
                    b.text(gut, y, small as u16, grey(), 0, tr(typed::ALL[typed::BRIGHTNESS].name));
                    y += uu(2, 1);
                    sh.more(b, y);
                    let (a, z) = self.track(cx);
                    let kr = uq >> 1;
                    b.slider(a, z, y, kr >> 2, kr, self.slider_t(what, cx), grey(), 0, grey());
                    sh.at(y + uu(1, 2));
                    y += uu(4, 1);
                    notes(b, &mut y, tr(Msg::RoomSetsIt));
                } else {
                    typed_row(self, b, &mut y, typed::BRIGHTNESS);
                }
                // The display's white (preference 11; owner, 2026-12-04: "add two options under appearance in addition to the current absolute ODT"): absolute (E at the set stop, the default), ambient (the room's white point), or its white point and brightness (paper: as a sheet of paper in the room's light); estimated and applied by the display (its ambient.rs, SETTINGS.md "The display's white").
                split(b, &mut y);
                label(b, &mut y, tr(Msg::DisplayWhite));
                let now_w = ferros_sys::pref(ferros_sys::PREF_WHITE) as usize;
                radios(self, b, &mut y, &[tr(Msg::WhiteAbsolute), tr(Msg::WhiteAmbient), tr(Msg::WhitePaper)], now_w, &|i| Choice::White(i as u8));
                split(b, &mut y);
                // The UI scale, half to twice, as a pinch on the page sets it.
                row(self, b, &mut y, small, grey(), tr(Msg::Scale), None);
                y -= uu(1, 1);
                slider(self, b, &mut y, Choice::Scale);
                split(b, &mut y);
                // The temporal dither, from Developer (owner, 2026-11-12: the brightness page is where "brightness, theme, other look related items" go): checked, the four phases flip at rest; unchecked, spatial alone and the panel rests (DISPLAY-POWER.md: the flips cost nothing measurable with the 10 Hz floor).
                let spatial = ferros_sys::pref(ferros_sys::PREF_DITHER) == 1;
                mark(self, b, &mut y, 50, tr(Msg::TemporalDither), !spatial, Some(Choice::Dither));
                // The circles' edges (owner, 2026-12-09: "Needs a toggle. I need to see the two but you're probably right"; docs/PUCK-LAYERS.md): checked, the smoothstep across the one-pixel ring (the default); unchecked, fluor's linear ramp.
                let linear = ferros_sys::pref(ferros_sys::PREF_EDGES) == 1;
                mark(self, b, &mut y, 50, tr(Msg::SmoothCircleEdges), !linear, Some(Choice::Edges));
                // The filter the deck's circles are read thru (owner, 2026-12-13: "in dev options allow for single/nearest vs quad/bilinear"; docs/PUCK-LAYERS.md): checked, linear, four texels a pixel (the default); unchecked, nearest, one.
                let nearest = ferros_sys::pref(ferros_sys::PREF_FILTER) == 1;
                mark(self, b, &mut y, 50, tr(Msg::BilinearCircleFilter), !nearest, Some(Choice::Filter));
            }
            "units" => {
                // Whose choice rules (2026-11-22, as the language: settings flow identity to device only): the identity's, the same on all the person's devices that follow it, or this device's own. A kernel from before SYS_BASE has no such choice and shows none.
                if let Some(st) = ferros_sys::base::state() {
                    mark(self, b, &mut y, 50, tr(Msg::FollowMyIdentity), st.follows, Some(Choice::BaseFollow));
                    let says = match (st.follows, st.identity) {
                        (false, _) => Msg::BaseOwn,
                        (true, None) => Msg::BaseIdentityNone,
                        (true, Some(_)) => Msg::SetHereAllFollow,
                    };
                    notes(b, &mut y, tr(says));
                }
                // The number base is chosen by seeing: each row is two seconds and a mebibyte (2^23 bits, a whole number of doublings) written in that base, its name small beneath, its radio at the gutter; the bases a card of their own. The one shown chosen is the base in effect.
                let now_base = ferros_sys::device_base();
                split(b, &mut y);
                for code in BASES {
                    let f = tatau::Fmt::new(tatau::Base::from_code(code).unwrap_or(tatau::Base::Dms), Style::Glyphs);
                    let mut v = Line::new();
                    let _ = tatau::duration_ns(&mut v, f, 2_000_000_000, 1);
                    v.s("   ");
                    let _ = tatau::size_bits(&mut v, f, 1 << 23, 1);
                    let current = code == now_base;
                    sh.row(b, y);
                    b.text(gut + uu(2, 1), y, (uu(3, 2)) as u16, if current { white() } else { sh.look.note }, 0, v.as_str());
                    b.text(gut + uu(2, 1), y + uu(11, 8), note as u16, sh.look.note, 0, base_name(code));
                    // Its radio button left of it, chosen for the base in use (one of a group: a choice, not a switch).
                    let (sw, colours, _) = mark_look(small, sh.look.accent);
                    b.mark(49, gut, y - uu(1, 2), small, uu(1, 1), sw, current as u8 | 4, [colours[0], colours[1], 0, 0], "");
                    sh.tap(self, y - uu(2, 1), y + uu(15, 8), Choice::Base(code));
                    sh.at(y + uu(11, 8));
                    y += uu(4, 1);
                }
                // The key (owner, 2026-12-16; English in every language for now): the twelve digits with their names, a stem a row (the stems count by threes, the endings add one and two), then how a measure, an arrow and a share read, and what the other two bases show.
                split(b, &mut y);
                label(b, &mut y, tr(Msg::UnitsDigits));
                for stem in 0..4u32 {
                    let mut l = Line::new();
                    for d in stem * 3..stem * 3 + 3 {
                        let _ = l.write_char(char::from_u32(tatau::GLYPH_ZERO + d).unwrap_or('?'));
                        l.s(" ");
                        l.s(tatau::NAMES[d as usize]);
                        l.s("    ");
                    }
                    row(self, b, &mut y, small, white(), l.as_str(), None);
                }
                split(b, &mut y);
                for m in [Msg::UnitsReading, Msg::UnitsArrows, Msg::UnitsShares, Msg::UnitsLinear] {
                    rows(self, b, &mut y, note, dim(), tr(m));
                }
                // The scales (owner, 2026-12-15: "get the units solidified and put into the ferros units page"; tatau::units): each a row as a base's is, this device's own reading of it now in the base in effect, and beneath it the scale's name and what one of it is, in the constants' letters (f the hydrogen line's cycle).
                // Drawn again at the facts' bell; a reading the device does not have now leaves its row out.
                let f = ferros_sys::numbers(Style::Glyphs);
                let facts = ferros_sys::facts();
                split(b, &mut y);
                label(b, &mut y, tr(Msg::PageDevice));
                {
                    use tatau::units as u;
                    let mut scale = |b: &mut Batch, name: &str, one: &str, v: &Line| {
                        let mut under = Line::new();
                        under.s(name);
                        under.s("   ");
                        under.s(one);
                        sh.row(b, y);
                        b.text(gut, y, (uu(3, 2)) as u16, white(), 0, v.as_str());
                        b.text(gut, y + uu(11, 8), note as u16, sh.look.note, 0, under.as_str());
                        sh.at(y + uu(11, 8));
                        y += uu(4, 1);
                    };
                    // The counter runs from the SoC's reset (About's "since power on").
                    let (t, hz) = (now(), freq());
                    let mut v = Line::new();
                    if let Ok(tatau::Out::Written) = tatau::duration_ns(&mut v, f, t / hz * 1_000_000_000 + t % hz * 1_000_000_000 / hz, u::DURATION.frac as usize) {
                        scale(b, tr(Msg::SincePowerOn), u::DURATION.one, &v);
                    }
                    if let Some((_, pool)) = ferros_sys::arc::free() {
                        let mut v = Line::new();
                        if let Ok(tatau::Out::Written) = tatau::size_bits(&mut v, f, pool as u64 * 8, 1) {
                            scale(b, tr(Msg::DeviceMemory), "bit", &v);
                        }
                    }
                    let (uv, ua) = (facts.cell_uv(), facts.battery_ua().map(i64::unsigned_abs));
                    let mut reading = |b: &mut Batch, name: &str, unit: &u::Unit, num: u64, den: u64| {
                        let mut v = Line::new();
                        if let Ok(tatau::Out::Written) = u::quantity(&mut v, f, unit, num, den) {
                            scale(b, name, unit.one, &v);
                        }
                    };
                    if let Some(uv) = uv {
                        reading(b, tr(Msg::Voltage), &u::VOLTAGE, uv, 1_000_000);
                    }
                    if let Some(ua) = ua {
                        reading(b, tr(Msg::Current), &u::CURRENT, ua, 1_000_000);
                    }
                    // Microvolts times microamps, in watts: a cell's 5e6 of each is 2.5e13, far inside 64 bits.
                    if let (Some(uv), Some(ua)) = (uv, ua) {
                        reading(b, tr(Msg::PowerDraw), &u::POWER, uv * ua, 1_000_000_000_000);
                    }
                    // The WiFi link's carrier (its measures' slots, kHz), when it has one.
                    let carrier = facts.0[41..49].iter().filter_map(|&m| ferros_sys::measure_of(m)).find(|m| m.0 == ferros_sys::measure::FREQ).map(|m| m.1);
                    if let Some(khz) = carrier.filter(|&k| k > 0) {
                        reading(b, tr(Msg::Frequency), &u::FREQUENCY, khz as u64 * 1000, 1);
                    }
                    // Hundredths of a degree C to millikelvin; a gauge reading below absolute zero is no reading.
                    if let Some(mk) = facts.battery_temp_cc().map(|cc| cc * 10 + 273_150).filter(|&mk| mk > 0) {
                        let mut v = Line::new();
                        if let Ok(tatau::Out::Written) = u::temperature_mk(&mut v, f, mk as u64) {
                            scale(b, tr(Msg::Temperature), u::TEMPERATURE.one, &v);
                        }
                    }
                }
                rows(self, b, &mut y, note, dim(), tr(Msg::UnitsLetters));
                if let Some(t) = self.zone_note {
                    row(self, b, &mut y, note, white(), tr(t), None);
                }
            }
            // What Deck and Back do (owner, 2026-11-18: "a settings addition to choose what back and home do"; WINDOWS.md "The helm"): a choice per gesture, each a pair, the default first (PREF_HELM, 0 every default).
            "helm" => {
                // Whose choices these are (docs/SETTINGS.md "What follows the person"): the identity's, the same on all the person's devices that follow it, or this device's own. A kernel from before 2026-12-11 has no such choice and shows none.
                if let Some(on) = follow_group_on("helm") {
                    mark(self, b, &mut y, 50, tr(Msg::FollowMyIdentity), on, Some(Choice::FollowIdentity));
                    if on {
                        notes(b, &mut y, tr(Msg::SetHereAllFollow));
                    }
                    split(b, &mut y);
                }
                let helm = ferros_sys::pref(ferros_sys::PREF_HELM);
                use ferros_sys::helm::*;
                let rows: [(Msg, u8, [Msg; 2]); 5] = [
                    (Msg::HelmBackTap, BACK_OUT, [Msg::HelmUpTop, Msg::HelmUpOut]),
                    (Msg::HelmBackSwipe, BACK_SWIPE_FORWARD, [Msg::HelmRecent, Msg::HelmForward]),
                    (Msg::HelmBackSwipeDeck, BACK_SWIPE_DECK_RECENT, [Msg::HelmForward, Msg::HelmRecent]),
                    (Msg::HelmDeckSwipe, DECK_SWIPE_OUT, [Msg::HelmControls, Msg::HelmToDeck]),
                    (Msg::HelmDeckSwipeDeck, DECK_SWIPE_DECK_FIT, [Msg::HelmPack, Msg::HelmFit]),
                ];
                for (title, bit, choices) in rows {
                    label(b, &mut y, tr(title));
                    let names = [tr(choices[0]), tr(choices[1])];
                    radios(self, b, &mut y, &names, (helm & bit != 0) as usize, &|v| Choice::Helm(bit, v == 1));
                    split(b, &mut y);
                }
            }
            "keyboard" => {
                // Whose choices these are (docs/SETTINGS.md "What follows the person"): the identity's, the same on all the person's devices that follow it, or this device's own. A kernel from before 2026-12-11 has no such choice and shows none.
                if let Some(on) = follow_group_on("keyboard") {
                    mark(self, b, &mut y, 50, tr(Msg::FollowMyIdentity), on, Some(Choice::FollowIdentity));
                    if on {
                        notes(b, &mut y, tr(Msg::SetHereAllFollow));
                    }
                    split(b, &mut y);
                }
                label(b, &mut y, tr(Msg::Layout));
                let now_l = ferros_sys::pref(ferros_sys::PREF_LAYOUT);
                radios(self, b, &mut y, &["Dvorak", "QWERTY"], now_l as usize, &|i| Choice::Layout(i as u8));
            }
            "security" => {
                // The shared rows first, as Photon draws them (fgtw::security; owner, 2026-11-24: "so ferros and Photon render the same"): lock, each other device (revoke or reinstate), shred, unbind this device; then ferros's own, attest at boot.
                let (facts_others, n) = self.sec_others();
                let facts = self.sec_facts(&facts_others[..n]);
                rows(self, b, &mut y, note, dim(), fleet(fgtw::security::intro(&facts)).as_str());
                // Each of the shared rows a card: its lead, its line, its button, its note and its warning.
                split(b, &mut y);
                for r in fgtw::security::rows(&facts) {
                    if let Some(l) = r.lead {
                        rows(self, b, &mut y, note, dim(), fleet(l).as_str());
                    }
                    let i = match r.act {
                        fgtw::security::Act::Revoke(k) | fgtw::security::Act::Reinstate(k) => (0..self.fleet.n).find(|&i| self.fleet.keys[i] == k[..8]),
                        _ => None,
                    };
                    if let Some(i) = i {
                        let name = core::str::from_utf8(&self.fleet.names[i][..self.fleet.names_n[i] as usize]).unwrap_or("");
                        if let Some(l) = r.line(name) {
                            row(self, b, &mut y, small, white(), fleet(l).as_str(), None);
                        }
                    }
                    let choice = match r.act {
                        fgtw::security::Act::Lock => Some(Choice::SecLock),
                        fgtw::security::Act::Revoke(_) => i.map(|i| Choice::SecRevoke(i as u8)),
                        fgtw::security::Act::Reinstate(_) => i.map(|i| Choice::SecReinstate(i as u8)),
                        fgtw::security::Act::Shred => Some(Choice::SecShred),
                        fgtw::security::Act::Unbind => Some(Choice::SecUnbind),
                        fgtw::security::Act::Wipe => None,
                    };
                    // A disabled row is drawn and takes no press (fgtw::security::Row::enabled), its note saying why.
                    button(self, b, &mut y, fleet(r.button(false)).as_str(), false, if r.enabled { choice } else { None });
                    if let Some(t) = r.note {
                        rows(self, b, &mut y, note, dim(), fleet(t).as_str());
                    }
                    if let Some(t) = r.warn {
                        rows(self, b, &mut y, note, white(), fleet(t).as_str());
                    }
                    split(b, &mut y);
                }
                // The identity service's line for a revoke, a reinstatement or a shred it carried out (op 41).
                if let Some((st, name)) = self.sec_status() {
                    if let Some(m) = st.msg(name.as_str()) {
                        rows(self, b, &mut y, small, white(), fleet(m).as_str());
                    }
                }
                split(b, &mut y);
                let on = ferros_sys::pref(ferros_sys::PREF_UNLOCK_AT_BOOT) == 1;
                // A checkbox; its words say attest, as the attest screen does (owner, 2026-11-10: "always attest").
                mark(self, b, &mut y, 50, tr(Msg::AttestAtBoot), on, Some(Choice::UnlockAtBoot));
                notes(b, &mut y, tr(Msg::AttestAtBootNote));
                // Device remote control (the owner, 2026-12-08: "If I'm attested, it should be able to control my entire fleet, hence why it's off by default for a new device."; turned on "behind approve."): whether this device answers a fleet session from the person's other attested devices, the kernel's word read as the page is drawn (SYS_UNLOCK op 32; it is no preference byte).
                // On the Security page since 2026-12-29 (the owner: "Device remote control is enabled but under people, that should prolly be under security."); until then it stood on the Fleet page.
                // A tap asks for the approve on the attest screen with the other value (ahau_core::approve::REMOTE_CONTROL_ON or _OFF), and the kernel applies it once the attest settles: no plain write either way.
                // Shown to a member of a fleet, and whenever it is on, so it can always be turned off.
                let control = ferros_sys::approve::remote_control(cap(self.grants, S_SETTINGS));
                if control || self.fleet.state == Some(3) {
                    split(b, &mut y);
                    mark(self, b, &mut y, 50, tr(Msg::RemoteControl), control, Some(Choice::RemoteControl(!control)));
                    notes(b, &mut y, tr(Msg::RemoteControlNote));
                }
                // "Allow unlocking" (docs/FLASHER.md "Updating while locked" (b), docs/SETTINGS.md): the OEM-unlocking flag the bootloader reads, as the kernel last read it from frp's last byte (SYS_UNLOCK op 23).
                // A tap asks for the approve on the attest screen with the other value (ahau_core::approve::ALLOW_UNLOCK), either way; the kernel writes it once the attest settles and the main loop draws the page again when op 23 reads the new value.
                // Not read yet (the first seconds of a boot, no frp): said so, with nothing to tap.
                split(b, &mut y);
                match ferros_sys::approve::allow_unlocking(cap(self.grants, S_SETTINGS)) {
                    Some(on) => mark(self, b, &mut y, 50, tr(Msg::AllowUnlocking), on, Some(Choice::AllowUnlocking(!on))),
                    None => row(self, b, &mut y, small, grey(), tr(Msg::AllowUnlockingUnread), None),
                }
                notes(b, &mut y, tr(Msg::AllowUnlockingAsks));
                y += uu(1, 2);
                notes(b, &mut y, tr(Msg::AllowUnlockingNote));
            }
            // Android on this device (owner, 2026-11-21: Android keeps Google's own identity and starts only when the attested identity chose it, by a reboot ferros triggers; docs/BOOT.md "Android only by the identity's choice"). Off until the person has read the disclaimer in full here and typed their own handle again (2026-11-01: no tap, no hold; once per person). On: Android now, this once, and off again; nothing here makes Android what the device starts into (owner, 2026-12-12: "ferros should always be default").
            #[cfg(not(ferros_production))]
            "Android" => {
                let st = ferros_sys::android(cap(self.grants, S_SETTINGS), ferros_sys::Android::State).unwrap_or(0);
                let (allowed, accepted) = (st & 1 == 1, st & 2 == 2);
                // Android's recovery request first, whatever else the page shows (owner, 2026-11-22: "boot into ferros and then have the user attest, then grant the one time boot wipe"): the gate refused the recovery boot, the kernel kept the request in misc, and the person answers it here, after the attest. A wipe or a rescue: allow once (two taps: a stray tap must not erase Android's data) or no. A remote wipe, or anything that changes what boots: only no (owner, 2026-11-02: proof scales with the stakes).
                let ask = ferros_sys::android(cap(self.grants, S_SETTINGS), ferros_sys::Android::RecoveryAsk).unwrap_or(ferros_sys::RECOVERY_NONE);
                if ask != ferros_sys::RECOVERY_NONE {
                    let words = match ask {
                        ferros_sys::RECOVERY_WIPE => Msg::RecoveryWipe,
                        ferros_sys::RECOVERY_RESCUE => Msg::RecoveryRescue,
                        ferros_sys::RECOVERY_REMOTE => Msg::RecoveryRemote,
                        _ => Msg::RecoveryChanges,
                    };
                    row(self, b, &mut y, small, white(), tr(words), None);
                    if ask == ferros_sys::RECOVERY_WIPE || ask == ferros_sys::RECOVERY_RESCUE {
                        let armed = self.recovery_armed;
                        button(self, b, &mut y, tr(if armed { Msg::TapAgainAllowOnce } else { Msg::AllowOnce }), armed, Some(Choice::RecoveryAllow));
                    }
                    button(self, b, &mut y, tr(Msg::RecoveryNo), false, Some(Choice::RecoveryRefuse));
                    y += uu(1, 1);
                    notes(b, &mut y, tr(Msg::RecoveryNote));
                    split(b, &mut y);
                }
                if allowed {
                    // Two taps: the first arms it, the second restarts into Android (a stray tap must not end the session).
                    let armed = self.android_armed;
                    button(self, b, &mut y, tr(if armed { Msg::TapAgainStartAndroid } else { Msg::StartAndroidNow }), armed, Some(Choice::AndroidNow));
                    button(self, b, &mut y, tr(Msg::TurnAndroidOff), false, Some(Choice::AndroidOff));
                } else if accepted {
                    row(self, b, &mut y, small, grey(), tr(Msg::AndroidOffHere), None);
                    button(self, b, &mut y, tr(Msg::TurnAndroidOn), false, Some(Choice::AndroidOn));
                } else {
                    // The disclaimer in full, then the typed confirmation: the attest screen's keyboard asks for the person's own handle (fgtw op 15 [6], kind 6), which the kernel compares and keeps (SYS_UNLOCK op 14).
                    row(self, b, &mut y, small, grey(), tr(Msg::AndroidOffHere), None);
                    for para in tr(Msg::AndroidDisclaimer).split('\n') {
                        row(self, b, &mut y, note, white(), para, None);
                    }
                    button(self, b, &mut y, tr(Msg::AndroidAgree), false, Some(Choice::AndroidAgree));
                }
            }
            "people" => {
                // The person's people (docs/FACETS.md "People", D5): the people of their identity space, on every device of theirs; each with the name the person gave them and a remove in two taps; "add a person" opens the keyboard for their handle (shown as typed: a handle is not a password), then a name; how the last add ended under it. Nothing here shows a handle: none is kept.
                let ps = people_now();
                if ps.n() == 0 {
                    row(self, b, &mut y, small, grey(), tr(Msg::NoPeopleYet), None);
                }
                for i in 0..ps.n() {
                    row(self, b, &mut y, small, white(), ps.shown(i), None);
                    y -= uu(1, 2);
                    let armed = self.person_armed == Some(i as u32);
                    button(self, b, &mut y, tr(if armed { Msg::TapAgainRemove } else { Msg::TagRemove }), armed, Some(Choice::PersonRemove(i as u32)));
                    // Each person a card: their name and their remove.
                    split(b, &mut y);
                }
                split(b, &mut y);
                button(self, b, &mut y, tr(Msg::AddPerson), false, Some(Choice::PersonAdd));
                let said = match ps.state {
                    1 => Some(Msg::LookingThemUp),
                    2 => Some(Msg::PersonAdded),
                    3 => Some(Msg::NobodyHasHandle),
                    4 => Some(Msg::CouldNotLookUp),
                    5 => Some(Msg::RecordNotTheirs),
                    6 => Some(Msg::ThatIsYou),
                    _ => None,
                };
                if let Some(m) = said {
                    row(self, b, &mut y, small, white(), tr(m), None);
                }
                notes(b, &mut y, tr(Msg::HandleNotKept));
            }
            "fleet" => {
                // The fleet this identity's devices make (payloads/fgtw): where this device stands, the members, and removing this device. Removing wipes the identity's things from it (AUTH.md: the identity class) and it restarts at the attest screen once a device of the fleet approves. Its words are fgtw's (fgtw::text), the same Photon shows, but for the deck's and what removing wipes here.
                let f = self.fleet;
                let named = |b: &[u8], n: usize, or: FleetMsg<'static>| -> Line {
                    match core::str::from_utf8(&b[..n]) {
                        Ok(s) if !s.is_empty() => {
                            let mut l = Line::new();
                            l.s(s);
                            l
                        }
                        _ => fleet(or),
                    }
                };
                'fleet: {
                // A sibling asking to leave: the request alone, nothing else on the page until it is answered (owner, 2026-11-10: "curious why there's so many buttons on that screen", and "it's a bit vague").
                if let (Some(3), Some((intent, result))) = (f.state, f.depart) {
                    let name = named(&f.depart_name, f.depart_name_n, FleetMsg::OneOfYourDevices);
                    rows(self, b, &mut y, small, white(), fleet(FleetMsg::DepartRequestLine(name.as_str())).as_str());
                    match result {
                        0 | 3 => {
                            // What approving does (it asked to have its hardware freed for a new owner, intent 1, or to keep it with this fleet), a sentence wrapped to the page, and what denying does.
                            rows(self, b, &mut y, note, dim(), fleet(if intent == 1 { FleetMsg::DepartFreesHardware } else { FleetMsg::DepartKeepsHardware }).as_str());
                            notes(b, &mut y, fleet(FleetMsg::DepartDenyKeeps).as_str());
                            button(self, b, &mut y, fleet(if result == 3 { FleetMsg::DepartApproveAgainPill } else { FleetMsg::DepartApprovePill }).as_str(), false, Some(Choice::FleetApprove));
                            button(self, b, &mut y, fleet(FleetMsg::DepartDenyPill).as_str(), false, Some(Choice::FleetDeny));
                        }
                        1 => row(self, b, &mut y, small, grey(), fleet(FleetMsg::DepartApproving).as_str(), None),
                        2 => row(self, b, &mut y, small, grey(), fleet(FleetMsg::DepartApproved).as_str(), None),
                        _ => rows(self, b, &mut y, small, grey(), fleet(FleetMsg::DepartDeniedHere(name.as_str())).as_str()),
                    }
                    break 'fleet;
                }
                // This device leaving, or its request on the way: that alone (owner, 2026-11-10: the second tap on remove showed nothing).
                if f.state == Some(8) || f.sent {
                    let me = (0..f.n).find(|&i| f.me[i]).and_then(|i| core::str::from_utf8(&f.names[i][..f.names_n[i] as usize]).ok()).unwrap_or("");
                    if !me.is_empty() {
                        b.text(cx, y, (uu(3, 2)) as u16, white(), 1, me);
                        y += uu(2, 1);
                    }
                    row(self, b, &mut y, small, white(), fleet(if f.state == Some(8) { FleetMsg::DepartAsking } else { FleetMsg::DepartSending }).as_str(), None);
                    notes(b, &mut y, fleet(FleetMsg::DepartTapHint).as_str());
                    notes(b, &mut y, fleet(FleetMsg::DepartThen).as_str());
                    break 'fleet;
                }
                // A departure approved here has gone through: said once, above the page.
                if f.left_n > 0 {
                    let name = named(&f.left, f.left_n, FleetMsg::ADevice);
                    rows(self, b, &mut y, small, white(), fleet(FleetMsg::FleetSignedOut(name.as_str())).as_str());
                }
                let state = match f.state {
                    None => {
                        let mut l = Line::new();
                        l.s(tr(Msg::FleetServiceNotRunning));
                        l
                    }
                    Some(0) => fleet(FleetMsg::NoIdentityHere),
                    Some(1) => fleet(FleetMsg::JoiningConfirm),
                    // Joining, not yet confirmed on this device's attest screen (fgtw V_CONFIRM): nothing of the join has been sent.
                    Some(11) => {
                        let mut l = Line::new();
                        l.s(tr(Msg::JoinNotConfirmed));
                        l
                    }
                    Some(2) => fleet(FleetMsg::InFleetWaitingKey),
                    Some(3) => fleet(FleetMsg::InFleet),
                    Some(8) => fleet(FleetMsg::LeavingFleet),
                    // fgtw's verdicts while not yet bound (payloads/fgtw V_*), each its own words: until 2026-11-08 all four read "looking the identity up", forever when offline.
                    Some(5) => fleet(FleetMsg::NewIdentityNoFleet),
                    Some(6) => fleet(FleetMsg::HandleHasOtherFleet),
                    Some(7) => fleet(FleetMsg::NoVerdict),
                    Some(_) => fleet(FleetMsg::LookingUp),
                };
                row(self, b, &mut y, small, white(), state.as_str(), None);
                for i in 0..f.n {
                    // Each member by the two-word name its fleet knows it by (Photon's Fleet page shows the same one); the key's first four bytes only when the service gave no name.
                    let mut name = Line::new();
                    match core::str::from_utf8(&f.names[i][..f.names_n[i] as usize]) {
                        Ok(s) if !s.is_empty() => {
                            name.s(s);
                        }
                        _ => {
                            for x in &f.keys[i][..4] {
                                let _ = write!(name, "{x:02x}");
                            }
                        }
                    }
                    let l = if f.me[i] {
                        fleet(FleetMsg::MemberThisDevice(name.as_str()))
                    } else if f.heard[i] {
                        fleet(FleetMsg::MemberNearby(name.as_str()))
                    } else {
                        name
                    };
                    row(self, b, &mut y, small, if f.me[i] { white() } else { grey() }, l.as_str(), None);
                }
                // The computers admitted to stow with no tap (docs/KISTS.md "A signed offer"; the owner, 2026-12-09: "get that tap to stow thing gone so you can do it without me"): each by its name, its number (the one the attest screen showed when it was admitted) and when.
                // Nothing here admits one: that is asked from the computer itself and approved on the attest screen. The row under them asks for the approve that forgets them all (ahau_core::approve::HOST_OFF), and the kernel applies it once the attest settles.
                // Shown whenever any is admitted, so they can always be forgotten; the kernel's records are read whole (asked again with the room it names, since one may be admitted between the two calls).
                let mut admitted: Vec<u8> = Vec::new();
                loop {
                    let whole = ferros_sys::approve::hosts(cap(self.grants, S_SETTINGS), &mut admitted);
                    if whole == admitted.len() {
                        break;
                    }
                    admitted.resize(whole, 0);
                }
                if !admitted.is_empty() {
                    split(b, &mut y);
                    row(self, b, &mut y, small, white(), tr(Msg::HostStow), None);
                    let f = ferros_sys::numbers(Style::Glyphs);
                    let mut at = 0;
                    // The records are the kernel's own, whole (the loop above): [key 32][admitted i64 LE][name length u8][name], so every index below is inside them.
                    while at < admitted.len() {
                        let key: [u8; 32] = admitted[at..at + 32].try_into().unwrap();
                        let when_at = i64::from_le_bytes(admitted[at + 32..at + 40].try_into().unwrap());
                        let n = admitted[at + 40] as usize;
                        // The kernel admits a name of printing ASCII only (ferros_kist::host::name_ok), so it is always text.
                        let name = core::str::from_utf8(&admitted[at + 41..at + 41 + n]).unwrap();
                        at += 41 + n;
                        let mut number = Line::new();
                        let _ = ahau_core::approve::host_words(ahau_core::approve::host_arg(&key), &mut number);
                        let mut when = Line::new();
                        // Eagle time to the wall clock in the zone, for the eye only.
                        let _ = ferros_sys::date_time(&mut when, f, when_at, ferros_sys::zone());
                        rows(self, b, &mut y, small, grey(), say(Say::HostAdmitted { name, number: number.as_str(), when: when.as_str() }).as_str());
                    }
                    button(self, b, &mut y, tr(Msg::HostStowOff), false, Some(Choice::HostOff));
                    notes(b, &mut y, tr(Msg::HostStowNote));
                }
                // Adding a device, and approving a sibling's departure (fgtw::sponsor, through payloads/fgtw ops 8-15): a member of the fleet only, a card under the members'.
                split(b, &mut y);
                if f.state == Some(3) {
                    // The deck across the person's devices (owner, 2026-11-08: "on all my ferros devices the homescreen layout should sync, unless of course I go into settings and uncheck that"): its kists and answers always follow them; its arrangement does unless switched off here.
                    if let Some((on, settled)) = f.deck {
                        // A checkbox once the fleet has answered: checked, the same on all your devices; unchecked, this device's own.
                        if settled {
                            mark(self, b, &mut y, 50, tr(Msg::DeckSame), on, Some(Choice::DeckSync));
                        } else {
                            row(self, b, &mut y, small, grey(), tr(Msg::DeckFetching), None);
                        }
                    }
                    if f.denied_by_n > 0 {
                        let name = named(&f.denied_by, f.denied_by_n, FleetMsg::OneOfYourDevices);
                        rows(self, b, &mut y, small, white(), fleet(FleetMsg::DepartDeniedOn(name.as_str())).as_str());
                    }
                    if f.add == 0 {
                        // The page is passive until this is pressed (owner, 2026-11-24): no NFC read for an add, no BLE scan, no list of devices asking, and no word that one asks (until then "a device asks to join" showed here from what the network heard).
                        button(self, b, &mut y, tr(Msg::BindDevice), false, Some(Choice::FleetAdd));
                    } else {
                        let phase = match f.add {
                            1 => FleetMsg::AddAsking,
                            2 => FleetMsg::AddingToFleet,
                            3 => FleetMsg::AddSelected,
                            4 => FleetMsg::HandingKey,
                            5 => FleetMsg::Added,
                            _ => FleetMsg::AddingFailed,
                        };
                        // Binding or handing over the key (phases 2 and 4): the device being added by name, over what is being done with it (op 9's last field).
                        if matches!(f.add, 2 | 4) && f.adding_name_n > 0 {
                            let name = named(&f.adding_name, f.adding_name_n, FleetMsg::TheDevice);
                            row(self, b, &mut y, small, white(), fleet(FleetMsg::AddingDevice(name.as_str())).as_str(), None);
                        }
                        row(self, b, &mut y, small, white(), fleet(phase).as_str(), None);
                        // The identity service's own note on the flow, in its words (payloads/fgtw add.rs, op 9).
                        if f.add_note_n > 0 {
                            notes(b, &mut y, core::str::from_utf8(&f.add_note[..f.add_note_n]).unwrap_or(""));
                        }
                        for i in 0..f.cands {
                            // A device the add machine offers as a pick (flag bit 3: heard nearby, and over Bluetooth only while more than one device asks) is a tap to pick; one only the registry knows is matched by its words.
                            let nearby = f.cand_flags[i] & 3 != 0;
                            let name = named(&f.cand_name[i], f.cand_name_n[i] as usize, FleetMsg::ADevice);
                            let l = fleet(if f.cand_flags[i] & 4 != 0 {
                                FleetMsg::CandAdded(name.as_str())
                            } else if nearby {
                                FleetMsg::CandNearby(name.as_str())
                            } else {
                                FleetMsg::CandNotNearby(name.as_str())
                            });
                            let pick = f.cand_flags[i] & 8 != 0 && f.add == 1;
                            row(self, b, &mut y, small, if pick { white() } else { grey() }, l.as_str(), pick.then_some(Choice::FleetPick(i as u8)));
                        }
                        if f.add == 1 {
                            if f.cands == 0 {
                                notes(b, &mut y, fleet(FleetMsg::OpenPhotonJoin).as_str());
                            }
                            button(self, b, &mut y, fleet(FleetMsg::TypeItsWordsPill).as_str(), false, Some(Choice::FleetWords));
                            notes(b, &mut y, fleet(FleetMsg::HoldTogether).as_str());
                        }
                        // Selected (op 9 phase 3, owner 2026-11-10: "I need a distinct green add, and note to press back otherwise"): the device and its words, the same it shows, Add in VSF RGB primary green, and Back with nothing to undo.
                        if f.add == 3 {
                            let name = named(&f.sel_name, f.sel_name_n, FleetMsg::TheDevice);
                            row(self, b, &mut y, small, white(), fleet(FleetMsg::SelectedDevice(name.as_str())).as_str(), None);
                            // The words four to a line, as the device shows them.
                            let words = core::str::from_utf8(&f.sel_words[..f.sel_words_n]).unwrap_or("");
                            let mut line = Line::new();
                            let mut k = 0;
                            for w in words.split(' ').filter(|w| !w.is_empty()) {
                                if k == 4 {
                                    b.text(cx, y - uu(1, 1), note as u16, grey(), 1, line.as_str());
                                    sh.at(y - uu(1, 1));
                                    y += uu(3, 2);
                                    line = Line::new();
                                    k = 0;
                                }
                                if k > 0 {
                                    line.s(" ");
                                }
                                line.s(w);
                                k += 1;
                            }
                            if k > 0 {
                                b.text(cx, y - uu(1, 1), note as u16, grey(), 1, line.as_str());
                                sh.at(y - uu(1, 1));
                                y += uu(2, 1);
                            }
                            // The question and its two answers side by side (owner, 2026-11-10: "Is your new device bright green? and that should have a yes and no, no does the same as back"): Yes in VSF RGB green adds it; No goes back to the list, nothing to undo.
                            rows(self, b, &mut y, small, white(), fleet(FleetMsg::IsNewDeviceGreen).as_str());
                            let (bw, off) = (uu(7, 1), uu(4, 1));
                            sh.row(b, y);
                            let yes_down = self.pressed == Some(Choice::FleetConfirm);
                            b.button(cx - off, y - uu(1, 2), bw, uu(2, 1), uu(5, 4), [if yes_down { GREEN_HELD } else { GREEN }, GREEN_EDGE, GREEN_EDGE, 0x000000], fleet(FleetMsg::YesPill).as_str());
                            let plain = ferros_sys::theme::current().button[0];
                            let no_down = self.pressed == Some(Choice::FleetAdd);
                            b.button(cx + off, y - uu(1, 2), bw, uu(2, 1), uu(5, 4), [if no_down { plain } else { sh.look.control }, sh.look.rim, sh.look.ground, white()], fleet(FleetMsg::NoPill).as_str());
                            if hit {
                                self.push_row(sh.cl, cx, y - uu(2, 1), y + uu(1, 1), Choice::FleetConfirm);
                                self.push_row(cx, sh.cr, y - uu(2, 1), y + uu(1, 1), Choice::FleetAdd);
                            }
                            y += uu(3, 1);
                        }
                        button(self, b, &mut y, fleet(if f.add >= 5 { FleetMsg::DonePill } else { FleetMsg::ClosePill }).as_str(), false, Some(Choice::FleetClose));
                    }
                }
                if matches!(f.state, Some(2) | Some(3)) {
                    split(b, &mut y);
                    // "unbind" (owner, 2026-11-24: "1 device, 1 identity ... I need to unbind first, then she needs to bind it to her fleet"): ferros's own words, not the fleet's shared "remove this device".
                    button(self, b, &mut y, tr(Msg::UnbindPill), false, Some(Choice::FleetRemove));
                    notes(b, &mut y, tr(Msg::RemoveNote));
                    // 4: the identity's last device cannot leave (fgtw's departure machine refuses it); any other refusal, the departure did not start.
                    match f.leave_result {
                        Some(4) => rows(self, b, &mut y, small, white(), fleet(FleetMsg::LastDevice).as_str()),
                        Some(r) if r != 0 => row(self, b, &mut y, small, white(), fleet(FleetMsg::DepartNotStarted).as_str(), None),
                        _ => {}
                    }
                }
                }
            }
            "power" => {
                // Whose choices these are (docs/SETTINGS.md "What follows the person"): the identity's, the same on all the person's devices that follow it, or this device's own. A kernel from before 2026-12-11 has no such choice and shows none.
                if let Some(on) = follow_group_on("power") {
                    mark(self, b, &mut y, 50, tr(Msg::FollowMyIdentity), on, Some(Choice::FollowIdentity));
                    if on {
                        notes(b, &mut y, tr(Msg::SetHereAllFollow));
                    }
                    split(b, &mut y);
                }
                let on = ferros_sys::pref(ferros_sys::PREF_PROX_WAKE) == 1;
                mark(self, b, &mut y, 50, tr(Msg::ProximityWake), on, Some(Choice::ProxWake));
                notes(b, &mut y, tr(Msg::ProximityWakeNote));
            }
            "connections" => {
                // Each link as its driver says it (measure STATE), each row its own page's door (owner, 2026-11-07).
                let facts = ferros_sys::facts();
                for (k, name) in LINKS.iter().enumerate() {
                    let state = facts.0[33 + 8 * k..41 + 8 * k].iter().filter_map(|&m| ferros_sys::measure_of(m)).find(|m| m.0 == ferros_sys::measure::STATE).map(|m| m.1);
                    // Switched off by its status circle (preference 15; USB, the sixth, has no switch): the driver's last word outlives it, so the switch is read first.
                    // A row of the links' card: its name at the gutter, its state before the chevron that says it opens its page.
                    sh.row(b, y);
                    b.text(gut, y, small as u16, white(), 0, page_title(name));
                    b.text(edge - uu(2, 1), y, small as u16, sh.look.note, 2, link_state(k, state));
                    sh.chevron(b, y);
                    sh.tap(self, y - uu(2, 1), y + uu(1, 1), Choice::Link(k as u8));
                    y += uu(3, 1);
                }
                // The network's knobs (ferros_sys::control `NETWORK`, the ip process their driver; owner, 2026-11-27: "this needs to be in network settings. they may prefer ipv6 all the time or cellular first"): each a radio group in its values' order, unset reading as the default (WiFi first, IPv6 first on the same link).
                use ferros_sys::control as ctl;
                let c = ferros_sys::controls(ctl::NETWORK);
                let links = [tr(Msg::NetWifiFirst), tr(Msg::NetCellFirst), tr(Msg::NetWifiOnly), tr(Msg::NetCellOnly)];
                let family = [tr(Msg::NetV6SameLink), tr(Msg::NetV6First), tr(Msg::NetV4First)];
                for (slot, title, names) in [(ctl::NET_LINK, tr(Msg::NetLinks), &links[..]), (ctl::NET_FAMILY, tr(Msg::NetFamily), &family[..])] {
                    let v = c[slot as usize];
                    let now = if (v as usize) < names.len() { v as usize } else { 0 };
                    label(b, &mut y, title);
                    radios(self, b, &mut y, names, now, &|v| Choice::KnobSet(ctl::NETWORK as u8, slot as u8, v as u8));
                }
                notes(b, &mut y, tr(Msg::NetNote));
            }
            name @ ("cellular" | "WiFi" | "Bluetooth" | "NFC" | "GPS" | "USB") => {
                // A link's own page (owner, 2026-11-07: "the radio details that actually show numbers and config"; the console's circles carry none): its switch, its state, and every measure its driver publishes, each by name in its unit, in the device's base.
                let k = LINKS.iter().position(|l| *l == name).unwrap_or(0);
                let facts = ferros_sys::facts();
                let slots = &facts.0[33 + 8 * k..41 + 8 * k];
                let state = slots.iter().filter_map(|&m| ferros_sys::measure_of(m)).find(|m| m.0 == ferros_sys::measure::STATE).map(|m| m.1);
                // WiFi with a network picked (wifi.rs; owner, 2026-12-07: "details with only that network and about that SSID"): that network's view is the whole page, in place of the switch, the lists and the link's own numbers, as a thing's card is on the Deck page.
                if k == 1 && self.wifi_detail() {
                    // Raised by what keeps its field and buttons above the system keyboard while the field has focus (wifi.rs `lift_aim`); the page's height is the view's own, without the raise.
                    let lift = self.wifi_lift();
                    y -= lift;
                    self.wifi_rows(b, &mut y, sh);
                    split(b, &mut y);
                    self.page_h[p] = y + lift - uu(2, 1) - y0;
                    return;
                }
                if k < 5 {
                    let off = ferros_sys::pref(ferros_sys::PREF_RADIOS_OFF) >> k & 1 == 1;
                    mark(self, b, &mut y, 50, tr(Msg::On), !off, Some(Choice::Switch(k as u8)));
                }
                fact(b, &mut y, tr(Msg::State), link_state(k, state));
                // WiFi: the networks, each a row that opens its view (wifi.rs), first under the switch.
                if k == 1 {
                    self.wifi_rows(b, &mut y, sh);
                }
                let f = ferros_sys::numbers(Style::Glyphs);
                // Everything the driver publishes (docs/RADIO-CONTROLS.md): its eight slots, then its tracks, grouped (signal, channel, link, counters, motion); tracked satellites listed on their own; then its names and addresses (the detail, read with the Settings capability), then its knobs.
                let mut words = [ferros_sys::MEASURE_NONE; 8 + ferros_sys::TRACKS_MAX];
                words[..8].copy_from_slice(slots);
                let nt = ferros_sys::tracks(k as u64, &mut words[8..]);
                let all = &words[..8 + nt];
                // Each group under its section label, a card of its own.
                let header = |b: &mut Batch, y: &mut i64, t: &str| label(b, y, t);
                // GPS: where you are, once the driver this page started (its claim) has a fix (owner, 2026-11-10: "bring up GPS and have the dymaxion words, lat/lon decimal and dms all for display"); then who is using GPS now, this page among them. On the screen only: none of it is logged or kept.
                if k == 4 {
                    header(b, &mut y, tr(Msg::RightGps));
                    match self.gps_fix {
                        Some(Some(fx)) => {
                            let deg = |v: i32| v as f64 / (1u64 << 23) as f64;
                            // The seven Dymaxion words (vsf WorldCoord): the point to a few millimetres, as words to say aloud.
                            let words = ferros_kist::vsf::types::WorldCoord::from_lat_lon(deg(fx.lat), deg(fx.lon)).to_words();
                            fact_wrap(b, &mut y, tr(Msg::PositionWords), &words);
                            let mut l = Line::new();
                            degrees_linear(&mut l, f, fx.lat);
                            l.s(", ");
                            degrees_linear(&mut l, f, fx.lon);
                            fact_wrap(b, &mut y, tr(Msg::LatLon), l.as_str());
                            let mut l = Line::new();
                            degrees_dms(&mut l, f, fx.lat, 'N', 'S');
                            l.s(", ");
                            degrees_dms(&mut l, f, fx.lon, 'E', 'W');
                            fact_wrap(b, &mut y, tr(Msg::DegMinSec), l.as_str());
                        }
                        // Under its heading alone, "where you are" said once (owner, 2026-11-10: it showed as the heading and again as the row's name); "using it now" the same.
                        // No fix yet, and what the chip is doing meanwhile (owner, 2026-11-11: "there's zero satellites showing on this page is the thing ... I'd like to see what's actually going on in this thing"): its frames so far and their kinds, moving as it talks (the driver's doorbell moves every 64 frames). Its satellites come only with a fix message (GPS.md "What the chip sends before a fix").
                        Some(None) => {
                            row(self, b, &mut y, small, white(), tr(Msg::NoFixYet), None);
                            let h = GPS_HEARD.load(core::sync::atomic::Ordering::Acquire);
                            if h != 0 {
                                let l = say(Say::ChipHeard { messages: h >> 8, kinds: h & 0xFF });
                                row(self, b, &mut y, small, white(), l.as_str(), None);
                            }
                        }
                        None if self.gps_claimed => row(self, b, &mut y, small, white(), tr(Msg::StartingUp), None),
                        None => row(self, b, &mut y, small, white(), tr(Msg::SwitchedOff), None),
                    }
                    // How coarse the place a puck keeps is (owner, 2026-12-13: "let's use morton, pick a default and let the user adjust"; ferros_sys `place`, docs/PUCKS.md): a cell's width at each depth from the coarsest to the finest, in the person's base, the one in effect marked (depth 10, some 6.9 km, until chosen).
                    {
                        use ferros_sys::place::{COARSEST, EDGE_KM, FINEST};
                        header(b, &mut y, tr(Msg::PlaceCoarse));
                        // Whose choice this is (docs/SETTINGS.md "What follows the person"): the identity's, the same on all the person's devices that follow it, or this device's own; the row is this group's alone, since nothing else on the page follows the person.
                        if let Some(on) = follow_group_on("GPS") {
                            mark(self, b, &mut y, 50, tr(Msg::FollowMyIdentity), on, Some(Choice::FollowIdentity));
                            if on {
                                notes(b, &mut y, tr(Msg::SetHereAllFollow));
                            }
                        }
                        let mut bufs = [[0u8; ferros_puck::fmt::OUT]; (FINEST - COARSEST + 1) as usize];
                        let mut names = [""; (FINEST - COARSEST + 1) as usize];
                        for (k, (buf, name)) in bufs.iter_mut().zip(names.iter_mut()).enumerate() {
                            // The width in Q16 kilometres: whole kilometres from ten up, a place after the point under ten, metres under one.
                            let km = (EDGE_KM << 16) >> (COARSEST as usize + k);
                            let (v, places, unit) = if km >= 10 << 16 { (km, 0, ferros_puck::fmt::unit::KM) } else if km >= 1 << 16 { (km, 1, ferros_puck::fmt::unit::KM) } else { (km * 1000, 0, ferros_puck::fmt::unit::METRE) };
                            *name = ferros_puck::fmt::number(v as i64, places, unit, ferros_sys::device_base() & 0x7F, buf);
                        }
                        radios(self, b, &mut y, &names, (ferros_sys::place::depth() - COARSEST) as usize, &|v| Choice::PlaceDepth(COARSEST + v as u8));
                    }
                    header(b, &mut y, tr(Msg::UsingNow));
                    let users = self.users(ferros_sys::claim::GPS);
                    if users.is_empty() {
                        row(self, b, &mut y, small, white(), tr(Msg::NoneYet), None);
                    }
                    for u in &users {
                        let mut l = Line::new();
                        self.user_name(u, &mut l);
                        row(self, b, &mut y, small, white(), l.as_str(), None);
                    }
                    // Who may use it (owner, 2026-11-08: "who has GPS"): each kist that wants GPS, its switch the person's answer as on the permissions page, "using now" by its name while it holds a claim.
                    let ks = self.kists.kists.clone();
                    let gps = ferros_sys::claim::GPS as u8;
                    if ks.iter().any(|kk| kk.wants.iter().any(|w| w.right == gps)) {
                        header(b, &mut y, tr(Msg::PagePermissions));
                    }
                    for (ki, kk) in ks.iter().enumerate() {
                        if let Some(j) = kk.wants.iter().position(|w| w.right == gps) {
                            let (l, used) = self.want_label(kk, j, &users);
                            mark_used(self, b, &mut y, 50, l.as_str(), kk.wants[j].answer.is_some_and(|a| a.0), Some(Choice::Answer(ki as u8, j as u8)), used);
                        }
                    }
                }
                let mut any = false;
                for (g, gname) in GROUPS.iter().enumerate() {
                    let mut first = true;
                    for &w in all {
                        let Some((kind, v)) = ferros_sys::measure_of(w) else { continue };
                        if kind == ferros_sys::measure::STATE || kind == ferros_sys::measure::SAT || group_of(kind) != g {
                            continue;
                        }
                        if first {
                            header(b, &mut y, tr(*gname));
                            first = false;
                        }
                        let mut l = Line::new();
                        let what = measure_words(&mut l, f, kind, v);
                        fact(b, &mut y, what, l.as_str());
                        any = true;
                    }
                }
                // Each tracked signal: its system, number and band, where it stands overhead, its carrier to noise, and whether the fix uses it.
                let mut nsat = 0;
                for &w in all {
                    let Some(s) = ferros_sys::sat_of(w) else { continue };
                    if nsat == 0 {
                        header(b, &mut y, tr(Msg::Satellites));
                    }
                    nsat += 1;
                    let cnt = |l: &mut Line, n: i64| {
                        if n < 0 {
                            l.s("-");
                        }
                        if let Ok(tatau::Out::Nothing) = tatau::count(l, f, n.unsigned_abs(), 1) {
                            l.s("0");
                        }
                    };
                    let mut name = Line::new();
                    name.s(system_name(s.system));
                    name.s(" ");
                    cnt(&mut name, s.number as i64);
                    name.s(if s.band == 1 { " L5" } else { " L1" });
                    // Where it stands and how strong, its numbers written in the device's base and handed to the person's language whole.
                    let (mut up, mut round, mut cn0) = (Line::new(), Line::new(), Line::new());
                    cnt(&mut up, s.elevation as i64);
                    cnt(&mut round, s.azimuth as i64);
                    cnt(&mut cn0, s.cn0 as i64);
                    let l = say(Say::SatPlace { up: up.as_str(), round: round.as_str(), cn0: cn0.as_str(), used: s.used });
                    fact(b, &mut y, name.as_str(), l.as_str());
                }
                if !any && nsat == 0 {
                    fact(b, &mut y, tr(Msg::Measures), tr(Msg::NoneYet));
                }
                // The names and addresses: shown only here, to whoever holds the settings.
                let mut doc = [0u8; 1 << 10];
                if let Some(n) = ferros_sys::detail(cap(self.grants, S_SETTINGS), k as u64, &mut doc) {
                    // WHY the bound: the kernel returns the document's whole length, which the call allows to exceed the buffer; a document this page cannot hold whole is not read.
                    if n > 0 && n <= doc.len() {
                        if let Some(fields) = ferros_detail::parse(k as u64, &doc[..n]) {
                            if !fields.is_empty() {
                                header(b, &mut y, tr(Msg::NamesAndAddresses));
                            }
                            for (name, _, v) in fields.iter() {
                                let mut l = Line::new();
                                detail_words(&mut l, f, v);
                                fact_wrap(b, &mut y, detail_label(name), l.as_str());
                            }
                        }
                    }
                }
                // Attest with a tag (AUTH.md; owner, 2026-11-11: "ideally something in settings to add a tag"): the tags kept to attest this device with, each by the start of its id (a keyed hash of its UID: the UID never comes back from the kernel) and when it was kept, each with its remove; "add a tag", which waits for the next tag held to the device while this page shows (the tap on the page is the consent, AUTH.md "An NFC tap is consent"); and what a kept tag means, warned as attest at boot is.
                if k == 3 {
                    header(b, &mut y, tr(Msg::TagAttest));
                    let tags = self.tag_rows.clone();
                    for (i, t) in tags.iter().enumerate() {
                        let mut name = Line::new();
                        name.s("G#");
                        for byte in &t.name[..4] {
                            let _ = write!(name, "{byte:02X}");
                        }
                        let mut when = Line::new();
                        if t.added == 0 {
                            when.s("-");
                        } else {
                            // Eagle time to the wall clock in the zone, for the eye only (tatau writes it in the device's base; hex shows the Eagle stamp itself).
                            let _ = ferros_sys::date_time(&mut when, f, t.added, ferros_sys::zone());
                        }
                        fact(b, &mut y, name.as_str(), when.as_str());
                        // Whether this device opens to it: its own wrap made here (at the first sync after an attest here), or not yet; a wrap of this device's own that the person's list does not name, said so.
                        let here = if !t.mine { Msg::TagThisDeviceOnly } else if t.opens { Msg::TagOpensHere } else { Msg::TagNotYetHere };
                        row(self, b, &mut y, small, grey(), tr(here), None);
                        button(self, b, &mut y, tr(Msg::TagRemove), false, Some(Choice::TagRemove(i as u8)));
                    }
                    if !self.tag_ready {
                        row(self, b, &mut y, small, white(), tr(Msg::TagListWaits), None);
                    } else if tags.is_empty() {
                        row(self, b, &mut y, small, white(), tr(Msg::NoneYet), None);
                    }
                    let adding = TAG_ADD.load(core::sync::atomic::Ordering::Acquire) != 0;
                    button(self, b, &mut y, tr(if adding { Msg::Cancel } else { Msg::TagAdd }), adding, Some(Choice::TagAdd));
                    let said = match self.tag_said {
                        _ if adding => Some(Msg::TagHold),
                        1 => Some(Msg::TagKeptNow),
                        2 => Some(Msg::TagKeptAlready),
                        3 => Some(Msg::TagNotKept),
                        4 => Some(Msg::TagKeptOwed),
                        _ => None,
                    };
                    if let Some(m) = said {
                        row(self, b, &mut y, small, white(), tr(m), None);
                    }
                    notes(b, &mut y, tr(Msg::TagNote));
                }
                // The knobs (ferros_sys::control): a value goes round its choices at each tap, an action happens at its tap. Under "settings", but WiFi's two radio groups, each under its own label.
                let c = ferros_sys::controls(k as u64);
                use ferros_sys::control as ctl;
                match k as u64 {
                    ctl::CELLULAR => {
                        header(b, &mut y, tr(Msg::Settings));
                        button(self, b, &mut y, tr(Msg::ReRegisterNow), false, Some(Choice::Knob(k as u8, ctl::CELL_REREGISTER as u8)));
                        notes(b, &mut y, tr(Msg::ReRegisterNote));
                    }
                    ctl::WIFI => {
                        // Each value knob a radio group, its choices in its own order (unset reads as `unset`'s: power save follows the screen, the band is any).
                        let save = [tr(Msg::Off), tr(Msg::On), tr(Msg::Fast), tr(Msg::WithTheScreen)];
                        let band = [tr(Msg::BandAny), tr(Msg::Band5Only), tr(Msg::Band24Only)];
                        for (slot, title, names, unset) in [(ctl::WIFI_POWER_SAVE, tr(Msg::PowerSave), &save[..], 3), (ctl::WIFI_BAND, tr(Msg::Band), &band[..], 0)] {
                            let now = if c[slot as usize] == ctl::UNSET { unset } else { c[slot as usize] };
                            label(b, &mut y, title);
                            radios(self, b, &mut y, names, now as usize, &|v| Choice::KnobSet(k as u8, slot as u8, v as u8));
                        }
                        notes(b, &mut y, tr(Msg::BandNote));
                    }
                    _ => {
                        header(b, &mut y, tr(Msg::Settings));
                        row(self, b, &mut y, small, grey(), tr(Msg::NothingToSetYet), None);
                    }
                }
            }
            "clock" => {
                // The clock (docs/RADIO-CONTROLS.md): the time here and at UTC in the device's base, the zone and its knob, and where the time comes from.
                let f = ferros_sys::numbers(Style::Glyphs);
                let zone = ferros_sys::zone();
                match ferros_sys::eagle_known() {
                    Some(eagle) => {
                        let mut l = Line::new();
                        let _ = ferros_sys::date_time(&mut l, f, eagle, zone);
                        b.text(cx, y, (uu(3, 2)) as u16, white(), 1, l.as_str());
                        y += uu(3, 1);
                        let mut l = Line::new();
                        let _ = ferros_sys::date_time(&mut l, f, eagle, 0);
                        fact(b, &mut y, tr(Msg::AtUtc), l.as_str());
                    }
                    None => {
                        fact(b, &mut y, tr(Msg::Time), tr(Msg::NotReadYet));
                    }
                }
                // An offset as the page writes it: UTC, then how far east (+) or west (-), in the device's base.
                let utc = |l: &mut Line, s: i64| {
                    l.s("UTC");
                    if s != 0 {
                        l.s(if s < 0 { " - " } else { " + " });
                        let _ = tatau::duration_ns(l, f, s.unsigned_abs() * 1_000_000_000, 1);
                    }
                };
                let st = ferros_sys::zone::state();
                // The zone picker while it is open (Choice::ZonePicker): it alone under the time, the regions then a region's places (tzdata's names, which stay). Taken out of the map while the page is laid out, put back after.
                if let Some(pk) = self.zone_pick.take() {
                    let ruling = st.map(|s| s.ruling().1);
                    row(self, b, &mut y, small, white(), match pk.region {
                        None => tr(Msg::ChooseAZone),
                        Some(r) => pk.region(r),
                    }, None);
                    button(self, b, &mut y, tr(Msg::Back), false, Some(Choice::ZoneBack));
                    // A row of the list: drawn and tappable only on the page's band (a region holds over a hundred places, past the batch's room and the page's 64 tappable rows), its place on the page kept either way.
                    // The list one card: a row out of the band keeps its place on it (the card opened at the list's first row, its hairlines after its last) and sends nothing.
                    split(b, &mut y);
                    let item = |m: &mut Map, b: &mut Batch, y: &mut i64, t: &str, on: bool, what: Choice| {
                        if *y + uu(2, 1) > top && *y - uu(2, 1) < bottom {
                            sh.row(b, *y);
                            b.text(gut, *y, small as u16, if on { white() } else { sh.look.note }, 0, t);
                            sh.tap(m, *y - uu(2, 1), *y + uu(1, 1), what);
                        } else {
                            sh.more(b, *y);
                            sh.at(*y);
                        }
                        *y += uu(3, 1);
                    };
                    match pk.region {
                        None => {
                            item(self, b, &mut y, tr(Msg::NoneFixedOffset), ruling.is_some_and(|r| r.is_none()), Choice::ZoneNone);
                            for r in 0..pk.regions.len() {
                                let on = ruling.is_some_and(|z| z.as_str().split('/').next() == Some(pk.region(r)));
                                item(self, b, &mut y, pk.region(r), on, Choice::ZoneRegion(r as u16));
                            }
                        }
                        Some(r) => {
                            for k in pk.places(r) {
                                let mut l = Line::new();
                                zone_words(&mut l, pk.id(k), false);
                                item(self, b, &mut y, l.as_str(), ruling.is_some_and(|z| z.as_str() == pk.id(k)), Choice::ZoneCity(k as u16));
                            }
                        }
                    }
                    self.zone_pick = Some(pk);
                } else {
                    let (standard, legal) = ferros_sys::zone_offsets();
                    match st {
                        None => fact(b, &mut y, tr(Msg::Zone), tr(Msg::NoZonesInKernel)),
                        Some(st) => {
                            // The zone in effect, its two offsets (arabic shows the legal one, dozenal and hex the standard one all year), and where it comes from.
                            let mut l = Line::new();
                            if st.effective.is_none() {
                                utc(&mut l, standard);
                            } else {
                                zone_words(&mut l, st.effective.as_str(), true);
                            }
                            fact(b, &mut y, tr(Msg::Zone), l.as_str());
                            if !st.effective.is_none() {
                                let mut l = Line::new();
                                utc(&mut l, standard);
                                fact(b, &mut y, tr(Msg::Standard), l.as_str());
                                let mut l = Line::new();
                                utc(&mut l, legal);
                                let l = if legal != standard { say(Say::DaylightTime(l.as_str())) } else { l };
                                fact(b, &mut y, tr(Msg::Legal), l.as_str());
                            }
                            fact(b, &mut y, tr(Msg::From), tr(match st.from {
                                ferros_sys::zone::FROM_NETWORK => Msg::FromNetwork,
                                ferros_sys::zone::FROM_POSITION => Msg::FromPosition,
                                ferros_sys::zone::FROM_HAND => Msg::FromHand,
                                _ => Msg::FromOffset,
                            }));
                            if st.from == ferros_sys::zone::FROM_POSITION {
                                notes(b, &mut y, tr(Msg::NearestPlaceNote));
                            }
                            split(b, &mut y);
                            // Whose choice rules (owner, 2026-11-10: "it's per identity, you can uncheck and set per device tho"): the identity's, the same on all the person's devices that follow it, or this device's own.
                            mark(self, b, &mut y, 50, tr(Msg::FollowMyIdentity), st.follow, Some(Choice::ZoneFollow));
                            let says = match (st.follow, st.identity) {
                                (false, _) => Msg::ZoneOwn,
                                (true, ferros_sys::zone::IDENTITY_NONE) => Msg::ZoneIdentityNone,
                                (true, _) => Msg::SetHereAllFollow,
                            };
                            notes(b, &mut y, tr(says));
                            let (auto, id) = st.ruling();
                            radios(self, b, &mut y, &[tr(Msg::Automatic), tr(Msg::ByHand)], if auto { 0 } else { 1 }, &|v| Choice::ZoneAuto(v == 0));
                            if auto {
                                notes(b, &mut y, tr(if matches!(st.from, ferros_sys::zone::FROM_HAND | ferros_sys::zone::FROM_OFFSET) { Msg::ZoneAutoNothingFound } else { Msg::ZoneAutoStandsIn }));
                            }
                            let mut l = Line::new();
                            if id.is_none() {
                                l.s(tr(Msg::NoneFixedOffset));
                            } else {
                                zone_words(&mut l, id.as_str(), true);
                            }
                            row(self, b, &mut y, small, white(), l.as_str(), None);
                            button(self, b, &mut y, tr(Msg::ChooseAZone), false, Some(Choice::ZonePicker));
                            if id.is_none() {
                                button(self, b, &mut y, tr(Msg::QuarterHourEast), false, Some(Choice::Zone(1)));
                                button(self, b, &mut y, tr(Msg::QuarterHourWest), false, Some(Choice::Zone(-1)));
                            }
                        }
                    }
                    if let Some(t) = self.zone_note {
                        row(self, b, &mut y, note, white(), tr(t), None);
                    }
                    label(b, &mut y, tr(Msg::Sources));
                    fact(b, &mut y, tr(Msg::From), tr(Msg::ThePmicClock));
                    fact(b, &mut y, tr(Msg::Read), tr(Msg::AtStartThenHourly));
                    // The network's word on the zone (NITZ and its country), as the kernel heard it; its time is not used yet.
                    let l = match st.filter(|s| s.mcc != 0) {
                        Some(s) => {
                            let mut mcc = Line::new();
                            let _ = tatau::count(&mut mcc, f, s.mcc as u64, 1);
                            match s.country {
                                Some(c) => say(Say::HeardMccIn { mcc: mcc.as_str(), country: core::str::from_utf8(&c).unwrap_or("?") }),
                                None => say(Say::HeardMcc(mcc.as_str())),
                            }
                        }
                        None => {
                            let mut l = Line::new();
                            l.s(tr(Msg::NotHeardYet));
                            l
                        }
                    };
                    fact(b, &mut y, tr(Msg::NetworkZone), l.as_str());
                    fact(b, &mut y, tr(Msg::NetworkTime), tr(Msg::NotUsedYet));
                    fact(b, &mut y, tr(Msg::GpsTime), tr(Msg::NotUsedYet));
                    fact(b, &mut y, tr(Msg::PageUnits), base_name(ferros_sys::device_base()));
                }
            }
            "language" => {
                // The language (SETTINGS.md), as the zone: whose choice rules (the identity's, the same on all the person's devices that follow it, or this device's own), then every language the display can draw, each named in itself (Photon's picker: autonyms, in its order), the one in effect chosen. A pick is the identity's while following it (payloads/fgtw op 23), else this device's (SYS_LANG op 0).
                let follows = ferros_sys::lang::follows();
                mark(self, b, &mut y, 50, tr(Msg::FollowMyIdentity), follows, Some(Choice::LangFollow));
                let says = match (follows, ferros_sys::lang::identity()) {
                    (false, _) => Msg::LangOwn,
                    (true, None) => Msg::LangIdentityNone,
                    (true, Some(_)) => Msg::SetHereAllFollow,
                };
                notes(b, &mut y, tr(says));
                // The one shown chosen is the language in effect (English while none is, or one the display cannot draw is).
                let now = ferros_lang::current();
                let langs: Vec<Lang> = languages().collect();
                let names: Vec<&str> = langs.iter().map(|l| l.autonym()).collect();
                let at = langs.iter().position(|&l| l == now).unwrap_or(usize::MAX);
                split(b, &mut y);
                radios(self, b, &mut y, &names, at, &|v| Choice::Lang(langs[v].index()));
                notes(b, &mut y, tr(Msg::MoreLanguagesNeedFace));
                if let Some(t) = self.zone_note {
                    row(self, b, &mut y, note, white(), tr(t), None);
                }
            }
            "battery" => {
                // The battery (owner, 2026-11-11: "might have to build a battery page"), the console's battery circle's page: what the kernel's gauge reads every two seconds (facts 1-4, the MAX77759 fuel gauge), each in the person's base, drawn again at the facts' bell. The charge, then the current's way, the cell's voltage, the current, their product and the temperature. The gauge's health (full capacity against design, cycles) is not read by the kernel yet.
                let f = ferros_sys::numbers(Style::Glyphs);
                let facts = ferros_sys::facts();
                // A whole count in the base with its unit, signed.
                let num = |n: i64, unit: &str| {
                    let mut l = Line::new();
                    if n < 0 {
                        l.s("-");
                    }
                    if let Ok(tatau::Out::Nothing) = tatau::count(&mut l, f, n.unsigned_abs(), 1) {
                        l.s("0");
                    }
                    l.s(unit);
                    l
                };
                let not_read = || {
                    let mut l = Line::new();
                    l.s(tr(Msg::NotRead));
                    l
                };
                let charge = match facts.battery_pct() {
                    Some(p) => {
                        let mut l = Line::new();
                        let _ = tatau::share(&mut l, f, p, 100, 2);
                        l
                    }
                    None => not_read(),
                };
                b.text(cx, y, (uu(3, 1)) as u16, white(), 1, charge.as_str());
                y += uu(3, 1);
                let (uv, ua) = (facts.cell_uv(), facts.battery_ua());
                if let Some(ua) = ua {
                    row(self, b, &mut y, small, grey(), tr(if ua > 0 { Msg::Charging } else { Msg::Discharging }), None);
                }
                fact(b, &mut y, tr(Msg::Charge), charge.as_str());
                fact(b, &mut y, tr(Msg::Voltage), uv.map_or_else(not_read, |v| num((v / 1000) as i64, " mV")).as_str());
                fact(b, &mut y, tr(Msg::Current), ua.map_or_else(not_read, |a| num(a / 1000, " mA")).as_str());
                let power = match (uv, ua) {
                    (Some(v), Some(a)) => num((v as i64 / 1000) * (a / 1000) / 1000, " mW"),
                    _ => not_read(),
                };
                fact(b, &mut y, tr(Msg::PowerDraw), power.as_str());
                fact(b, &mut y, tr(Msg::Temperature), facts.battery_temp_cc().map_or_else(not_read, |c| num(c / 100, " °C")).as_str());
                // The charge voltage cap (charge.rs; owner, 2026-11-24: "for daily use, I'd set it to 4.2 v by default and allow the user to set it above"): the voltage with its rough share of a full charge, the slider (the value under a finger as it moves), what it does, why the default, and above the default what wear costs; a card under the gauge's.
                split(b, &mut y);
                let mv = match self.slide {
                    Some((Choice::ChargeCap, t)) => charge::mv_at(t),
                    _ => charge::now_mv(),
                };
                let volts = num(mv as i64, " mV");
                let mut pct = Line::new();
                let _ = tatau::share(&mut pct, f, charge::share_pct(mv), 100, 2);
                fact_wrap(b, &mut y, tr(Msg::ChargeCap), say(Say::ChargeCapAt { mv: volts.as_str(), share: pct.as_str() }).as_str());
                slider(self, b, &mut y, Choice::ChargeCap);
                notes(b, &mut y, tr(Msg::ChargeCapNote));
                // Its "require attest" guard beside it (owner, 2026-11-24): on, the cap changes only by an approve on the attest screen.
                y += uu(1, 2);
                let guarded = self.guard_on(ahau_core::approve::guard::CHARGE_CAP);
                mark(self, b, &mut y, 50, tr(Msg::RequireAttest), guarded, Some(Choice::Guard(ahau_core::approve::guard::CHARGE_CAP)));
                notes(b, &mut y, tr(Msg::RequireAttestNote));
                y += uu(1, 2);
                let default = num(ferros_sys::control::CHARGE_CV_DEFAULT as i64, " mV");
                row(self, b, &mut y, note, dim(), say(Say::ChargeCapDefault(default.as_str())).as_str(), None);
                if mv > ferros_sys::control::CHARGE_CV_DEFAULT {
                    let mut cycles = Line::new();
                    let _ = tatau::share(&mut cycles, f, charge::cycles_share(mv), charge::CYCLES_WHOLE, 2);
                    row(self, b, &mut y, small, white(), say(Say::ChargeCapCycles { share: cycles.as_str(), mv: default.as_str() }).as_str(), None);
                    rows(self, b, &mut y, note, dim(), tr(Msg::ChargeCapWear));
                }
            }
            "sound" => {
                // Sound (owner, 2026-11-24: "Not sure why that's under developer options and not sound", then "yes, add a sound page"): the speaker, microphone and buzz tests, moved here from Developer, between the battery and the torch.
                // The speaker test (owner, 2026-11-22: "Just throw a mic and speaker test in the ferros settings and I can test it"; devtest.rs): a 1 kHz tone while a button is held, at the slider's level, which the service never lets past its ceiling (no speaker protection yet, said here); the amplifiers' state after each answer, as numbers (their registers' bits, so in the developer's G#).
                // The volume first (owner, 2026-11-28): the device's one gain, a typed setting (typed.rs `VOLUME`), live under the finger and kept at the lift, its level said as the speaker test says its own.
                typed_row(self, b, &mut y, typed::VOLUME);
                let vol = match self.slide {
                    Some((Choice::Typed(i), t)) if i as usize == typed::VOLUME => typed::ALL[typed::VOLUME].value(t),
                    _ => typed::ALL[typed::VOLUME].now(),
                };
                row(self, b, &mut y, small, grey(), say(Say::UnderFullScale(devtest::level_under(vol))).as_str(), None);
                // The level tree (2026-11-29, docs/AUDIO.md "The level tree"; sound.rs): each class a card, its level under the volume (a slider, live under the finger, kept at the lift), where it plays, and whether it plays in silent and in do not disturb (the rule per class); then the alert that follows the music; then every kist that has played, its dial and its mute.
                // Whose choices the levels under the volume, the rules and the kists' dials are (docs/SETTINGS.md "What follows the person"): the identity's, the same on all the person's devices that follow it, or this device's own. The volume above is this device's, the moment's level. A kernel from before 2026-12-11 has no such choice and shows none.
                if let Some(on) = follow_group_on("sound") {
                    split(b, &mut y);
                    mark(self, b, &mut y, 50, tr(Msg::FollowMyIdentity), on, Some(Choice::FollowIdentity));
                    if on {
                        notes(b, &mut y, tr(Msg::SetHereAllFollow));
                    }
                }
                let k = sound::knobs();
                label(b, &mut y, tr(Msg::SoundLevels));
                for (class, name) in [(ferros_sys::audio::MEDIA, Msg::ClassMedia), (ferros_sys::audio::ALERT, Msg::ClassAlert), (ferros_sys::audio::ALARM, Msg::ClassAlarm), (ferros_sys::audio::VOICE, Msg::ClassVoice)] {
                    let what = Choice::ClassLevel(class);
                    let down = match self.slide {
                        Some((c, t)) if c == what => sound::down_at(t),
                        _ => k.down[class as usize],
                    };
                    fact(b, &mut y, tr(name), say(Say::UnderVolume(sound::db(down))).as_str());
                    slider(self, b, &mut y, what);
                    // Where it plays (owner: "if my device rings, it should ring ... my Tesla should keep playing music"): media on the sink chosen (this device's speakers, the one there is), alerts and alarms always on this device's speakers, a call's voice on the earpiece or the speakers.
                    if class == ferros_sys::audio::VOICE {
                        row(self, b, &mut y, note, grey(), tr(Msg::PlaysOn), None);
                        let names = [tr(Msg::Earpiece), tr(Msg::Speakers)];
                        let now = (k.voice_sink == ferros_sys::audio::SINK_SPEAKERS) as usize;
                        radios(self, b, &mut y, &names, now, &|v| Choice::KnobSet(ferros_sys::control::SOUND as u8, ferros_sys::control::SOUND_VOICE_SINK as u8, v as u8));
                    } else {
                        row(self, b, &mut y, note, grey(), tr(Msg::OnSpeakers), None);
                    }
                    let bit = ferros_sys::audio::class_bit(class);
                    mark(self, b, &mut y, 50, tr(Msg::WhenSilent), k.silent & bit != 0, Some(Choice::SoundRule(ferros_sys::control::SOUND_SILENT as u8, class)));
                    mark(self, b, &mut y, 50, tr(Msg::InDnd), k.sleep & bit != 0, Some(Choice::SoundRule(ferros_sys::control::SOUND_SLEEP as u8, class)));
                    split(b, &mut y);
                }
                mark(self, b, &mut y, 50, tr(Msg::AlertsFollow), k.follow, Some(Choice::SoundFollow));
                notes(b, &mut y, tr(Msg::AlertsFollowNote));
                // The kists that have played (the kernel's nodes), each a rotary dial on its row (a drag across the row turns it, live, kept at the lift) with its name beside it, and a mute under it; a live one's dial carries what it is playing at now as its inner arc.
                label(b, &mut y, tr(Msg::KistsPlayed));
                match sound::nodes(cap(self.grants, S_SETTINGS)) {
                    None => {
                        self.sound_nodes.clear();
                        row(self, b, &mut y, small, grey(), tr(Msg::KistLevelsNeedKernel), None);
                    }
                    Some(ns) if ns.is_empty() => {
                        self.sound_nodes.clear();
                        row(self, b, &mut y, small, grey(), tr(Msg::NoKistPlayed), None);
                    }
                    Some(ns) => {
                        self.sound_nodes = ns;
                        let rd = uu(2, 1);
                        let mut list = [0u8; ferros_puck::LIST_MAX];
                        for i in 0..self.sound_nodes.len() {
                            let mut n = self.sound_nodes[i];
                            let what = Choice::KistLevel(i as u8);
                            // A dial under a finger shows where the finger has it (the kernel has the same, set live).
                            if let Some((c, t)) = self.slide {
                                if c == what {
                                    n.down = sound::down_at(t);
                                }
                            }
                            // The page asked to open at this kist's dial: the scroll that puts it a third of the way down the band, once.
                            if self.sound_focus == Some(n.thing) && live {
                                self.sound_focus = None;
                                let (_, top, bottom) = self.bands();
                                let want = y - y0 - (bottom - top) / 3;
                                // WHY the bounds: the dial may sit near the page's top (no scroll needed) or its end (no further than the page scrolls).
                                if want > 0 {
                                    self.scroll = want.min(self.scroll_max(p));
                                    self.again = true;
                                }
                            }
                            sh.row(b, y);
                            let words = if n.muted { devtest::line(tr(Msg::Muted)) } else { say(Say::Decibels(sound::db(n.down))) };
                            let len = sound::dial(&n, sound::level(&n.thing), words.as_str(), &mut list);
                            b.dial(gut + rd, y - uu(1, 2), rd, &list[..len]);
                            let name = sound::name(&self.kists, &n.thing);
                            b.text(gut + 2 * rd + uu(1, 1), y, small as u16, white(), 0, name.as_str());
                            sh.tap(self, y - rd - uu(1, 1), y + rd, what);
                            sh.at(y + rd - uu(1, 2));
                            y += rd + uu(2, 1);
                            mark(self, b, &mut y, 50, tr(Msg::Muted), n.muted, Some(Choice::KistMute(i as u8)));
                        }
                    }
                }
                y += uu(1, 1);
                label(b, &mut y, tr(Msg::SpeakerTest));
                rows(self, b, &mut y, note, grey(), tr(Msg::NoSpeakerProtection));
                let lv = match self.slide {
                    Some((Choice::TestLevel, t)) => devtest::level_of(t),
                    _ => self.tests.level,
                };
                row(self, b, &mut y, small, grey(), say(Say::UnderFullScale(devtest::level_under(lv))).as_str(), None);
                slider(self, b, &mut y, Choice::TestLevel);
                row(self, b, &mut y, note, grey(), tr(Msg::HoldToPlay), None);
                for (m, name) in [(ferros_sys::audio::LEFT, Msg::Left), (ferros_sys::audio::RIGHT, Msg::Right), (ferros_sys::audio::LEFT | ferros_sys::audio::RIGHT, Msg::Both)] {
                    button(self, b, &mut y, tr(name), false, Some(Choice::SpeakerHold(m)));
                }
                let (spk, amps) = devtest::speaker();
                let said = match spk {
                    devtest::Spk::None => None,
                    devtest::Spk::Playing => Some(Msg::Playing),
                    devtest::Spk::Stopped => Some(Msg::ToneStopped),
                    devtest::Spk::Refused => Some(Msg::AudioRefused),
                    devtest::Spk::NoAnswer => Some(Msg::AudioNotAnswering),
                    devtest::Spk::Fault => Some(Msg::AmpFault),
                    devtest::Spk::NoRight => Some(Msg::NoAudioRight),
                };
                if let Some(m) = said {
                    row(self, b, &mut y, small, white(), tr(m), None);
                }
                if amps.iter().any(|&(s1, s3)| s1 | s3 != 0) {
                    for (k, side) in [Msg::Left, Msg::Right].into_iter().enumerate() {
                        let (s1, s3) = amps[k];
                        let mut e = Line::new();
                        let _ = write!(e, "G#{:X}", s1 & ferros_sys::audio::ERRORS);
                        let l = say(Say::AmpState { side: tr(side), pup: (s1 & ferros_sys::audio::PUP_DONE != 0) as u64, pll: (s3 & ferros_sys::audio::PLL_LOCK != 0) as u64, errors: e.as_str() });
                        row(self, b, &mut y, note, grey(), l.as_str(), None);
                    }
                }
                y += uu(1, 1);
                // The microphone test (devtest.rs): a live level per microphone while "listen" is checked (the audio service answers as the microphones send), each as decibels under full scale and on a meter (the slider's track, not touchable); then a recording of the chosen microphone, played back on the speaker at the level above.
                label(b, &mut y, tr(Msg::MicTest));
                mark(self, b, &mut y, 50, tr(Msg::Listen), self.tests.listening, Some(Choice::MicListen));
                match self.tests.listen_why {
                    1 => row(self, b, &mut y, note, grey(), tr(Msg::AudioNotAnswering), None),
                    2 => row(self, b, &mut y, note, grey(), tr(Msg::MicsWouldNotStart), None),
                    3 => row(self, b, &mut y, note, grey(), tr(Msg::NoAudioRight), None),
                    _ => {}
                }
                if self.tests.listening {
                    let peaks = devtest::levels();
                    let (a, z) = self.track(cx);
                    let kr = uq >> 1;
                    for k in 0..ferros_sys::audio::MICS {
                        let p = peaks.map_or(0, |p| p[k]);
                        let under = devtest::under(p);
                        let l = match under {
                            Some(d) => say(Say::MicLevel { mic: k as u64, under: d }),
                            None => say(Say::MicQuiet(k as u64)),
                        };
                        row(self, b, &mut y, note, grey(), l.as_str(), None);
                        // The meter: 0 at silence, then the 16-bit range's 96 dB across the track. A peak of 1 is 90 dB under (t about 0.06) and full scale 0 (t 1), so t stays inside the track for every peak a sample can have, with nothing held to it.
                        let t = under.map_or(0., |d| 1. - d as f64 / 96.);
                        b.slider(a, z, y, kr >> 2, kr, t, sh.look.accent, 0, white());
                        sh.at(y + uu(1, 2));
                        y += uu(3, 1);
                    }
                }
                let mic_names: [Line; ferros_sys::audio::MICS] = core::array::from_fn(|k| say(Say::MicName(k as u64)));
                let names: [&str; ferros_sys::audio::MICS] = core::array::from_fn(|k| mic_names[k].as_str());
                radios(self, b, &mut y, &names, self.tests.mic as usize, &|v| Choice::MicPick(v as u8));
                let (rec, peak) = devtest::recorded();
                button(self, b, &mut y, tr(Msg::RecordPlayBack), rec == devtest::Rec::Recording, Some(Choice::RecordPlay));
                let rec_said = match rec {
                    devtest::Rec::None => None,
                    devtest::Rec::Recording => Some(devtest::line(tr(Msg::Recording))),
                    devtest::Rec::Played => Some(match devtest::under(peak) {
                        Some(d) => say(Say::PlayingBack(d)),
                        None => devtest::line(tr(Msg::MicGaveSilence)),
                    }),
                    devtest::Rec::Silent => Some(devtest::line(tr(Msg::MicGaveSilence))),
                    devtest::Rec::MicsWouldNotStart => Some(devtest::line(tr(Msg::MicsWouldNotStart))),
                    devtest::Rec::NoAnswer => Some(devtest::line(tr(Msg::AudioNotAnswering))),
                    devtest::Rec::SpeakerWouldNotStart => Some(devtest::line(tr(Msg::SpeakerWouldNotStart))),
                    devtest::Rec::Refused => Some(devtest::line(tr(Msg::AudioRefused))),
                    devtest::Rec::NoRight => Some(devtest::line(tr(Msg::NoAudioRight))),
                };
                if let Some(l) = rec_said {
                    rows(self, b, &mut y, note, grey(), l.as_str());
                }
                y += uu(1, 1);
                // The buzz test (owner: "sound and buzz, why not"; devtest.rs): one ROM waveform of the vibration motor, by number (the ROM's are unnamed; 1 is the notes' tap).
                label(b, &mut y, tr(Msg::BuzzTest));
                let wv = match self.slide {
                    Some((Choice::BuzzWave, t)) => devtest::wave_of(t),
                    _ => self.tests.wave,
                };
                row(self, b, &mut y, small, grey(), say(Say::RomWaveform(wv as u64)).as_str(), None);
                slider(self, b, &mut y, Choice::BuzzWave);
                button(self, b, &mut y, tr(Msg::Buzz), false, Some(Choice::Buzz));
                if devtest::buzzed() == Some(false) {
                    rows(self, b, &mut y, note, grey(), tr(Msg::MotorDidNotPlay));
                }
            }
            "torch" => {
                // Whose choices these are (docs/SETTINGS.md "What follows the person"): the identity's, the same on all the person's devices that follow it, or this device's own. A kernel from before 2026-12-11 has no such choice and shows none.
                if let Some(on) = follow_group_on("torch") {
                    mark(self, b, &mut y, 50, tr(Msg::FollowMyIdentity), on, Some(Choice::FollowIdentity));
                    if on {
                        notes(b, &mut y, tr(Msg::SetHereAllFollow));
                    }
                    split(b, &mut y);
                }
                // The torch (docs/TORCH.md "Settings"; owner, 2026-11-11: "like flashlight we may want to control the brightness and strobe frequency and duty cycle and timeout"), its quick circle's page (QUICK.md "Quick pages"): on and off as the circle's tap, then each of its typed settings (typed.rs), its name with its value in words, its slider under it, the value under a finger as it moves. Set with the torch dark, they wait for its next light.
                let lit = quick::torch_now().is_some_and(|l| l > 0);
                mark(self, b, &mut y, 50, tr(Msg::On), lit, Some(Choice::TorchOn));
                for i in typed::TORCH {
                    typed_row(self, b, &mut y, i);
                }
            }
            "about" => {
                let f = ferros_sys::numbers(Style::Glyphs);
                let facts = ferros_sys::facts();
                b.text(cx, y, (uu(2, 1)) as u16, white(), 1, "ferros");
                y += uu(3, 1);
                // The system processes the kernel started again (or stopped starting), as their notes said: seen here (notes.rs `notices_take`), each a line under the name.
                self.notices_take();
                for w in self.notices_shown.clone() {
                    row(self, b, &mut y, note, white(), &w, None);
                }
                row(self, b, &mut y, small, grey(), tr(if DEV { Msg::VersionDev } else { Msg::Version }), Some(Choice::Version));
                // Developer mode's "require attest" guard (owner, 2026-11-24), on a release build while it is not on yet: on, the version line's twelfth tap asks for an approve on the attest screen. A development build is in developer mode from the start, so it has none.
                if !DEV && !self.dev {
                    let guarded = self.guard_on(ahau_core::approve::guard::DEVELOPER);
                    mark(self, b, &mut y, 50, tr(Msg::RequireAttest), guarded, Some(Choice::Guard(ahau_core::approve::guard::DEVELOPER)));
                }
                // The hint from the fourth tap on, counting down to Developer; it stays until the next tap changes it (no timers).
                if self.taps >= DEV_HINT {
                    let l = if DEV || self.dev {
                        let mut l = Line::new();
                        l.s(tr(Msg::DeveloperAlready));
                        l
                    } else {
                        say(Say::TapsToDeveloper((DEV_TAPS - self.taps) as u64))
                    };
                    row(self, b, &mut y, note, white(), l.as_str(), None);
                }
                split(b, &mut y);
                let v = match facts.battery_pct() {
                    Some(p) => {
                        let mut pct = Line::new();
                        let _ = tatau::share(&mut pct, f, p, 100, 2);
                        match facts.battery_ua() {
                            Some(ua) if ua > 0 => say(Say::Charging(pct.as_str())),
                            Some(_) => say(Say::OnBattery(pct.as_str())),
                            None => pct,
                        }
                    }
                    None => {
                        let mut v = Line::new();
                        v.s(tr(Msg::NotRead));
                        v
                    }
                };
                fact(b, &mut y, tr(Msg::Battery), v.as_str());
                let mut v = Line::new();
                match facts.boot_us() {
                    Some(us) => {
                        let _ = tatau::duration_ns(&mut v, f, us * 1000, 1);
                    }
                    None => {
                        v.s("-");
                    }
                }
                fact(b, &mut y, tr(Msg::PressToReady), v.as_str());
                let mut v = Line::new();
                // The counter runs from the SoC's reset: power on, near enough (the bootloader's seconds included).
                let (t, hz) = (now(), freq());
                let _ = tatau::duration_ns(&mut v, f, t / hz * 1_000_000_000 + t % hz * 1_000_000_000 / hz, 1);
                fact(b, &mut y, tr(Msg::SincePowerOn), v.as_str());
                let mut v = Line::new();
                if let Some(n) = facts.processes() {
                    let _ = tatau::count(&mut v, f, n, 1);
                }
                fact(b, &mut y, tr(Msg::Processes), v.as_str());
                let mut v = Line::new();
                if let Some(n) = facts.vault_keys() {
                    let _ = tatau::count(&mut v, f, n, 1);
                }
                fact(b, &mut y, tr(Msg::InTheVault), v.as_str());
                // The hottest part of the SoC as the kernel last read it, and whether the kernel has the big core's clock down for it.
                let mut v = Line::new();
                match facts.soc_temp_c() {
                    Some(c) => {
                        let _ = tatau::count(&mut v, f, c, 1);
                        v.s(" °C");
                        if facts.throttled() == Some(true) {
                            v = say(Say::Throttled(v.as_str()));
                        }
                    }
                    None => {
                        v.s("-");
                    }
                }
                fact(b, &mut y, tr(Msg::Chip), v.as_str());
                // The bootloader's lock state as ABL told this boot (fact 87; FLASHER.md step 7; owner, 2026-11-13: leaving it unlocked is a known choice, shown, never a nag). Unlocked, the device class is anyone's who holds the device (its ira has no papers), and with attest at boot on that includes the kept seed, so the sentence says so.
                split(b, &mut y);
                let lock = match facts.boot_lock() {
                    Some(ferros_sys::BootLock::Unlocked) if ferros_sys::pref(ferros_sys::PREF_UNLOCK_AT_BOOT) == 1 => Msg::BootloaderUnlockedAttest,
                    Some(ferros_sys::BootLock::Unlocked) => Msg::BootloaderUnlocked,
                    Some(ferros_sys::BootLock::LockedOwnKey) => Msg::BootloaderLockedFerros,
                    Some(ferros_sys::BootLock::LockedMakersKey) => Msg::BootloaderLockedMaker,
                    None => Msg::BootloaderNotRead,
                };
                row(self, b, &mut y, note, grey(), tr(lock), None);
                // The system update (docs/FLASHER.md "Updating while locked" (a), docs/SETTINGS.md "About"): the running kernel's commit and the release's as the kernel holds them (SYS_UNLOCK op 24), the fetch on a tap (the stower, which hands the release and the image to the kernel as they come), the approve on the attest screen once the kernel has checked the image, the restart once it is written. The kernel's own words under a refusal (its reason, in the ledger's English).
                split(b, &mut y);
                label(b, &mut y, tr(Msg::SystemUpdate));
                let st = ferros_sys::update::state(cap(self.grants, S_SETTINGS));
                let commit = |c: &[u8; 20]| {
                    let mut l = Line::new();
                    let _ = write!(l, "G#{:02X}{:02X}{:02X}{:02X}", c[0], c[1], c[2], c[3]);
                    l
                };
                let size = |bytes: u64| {
                    let mut l = Line::new();
                    let _ = tatau::size_bits(&mut l, f, bytes << 3, 1);
                    l
                };
                use ferros_sys::update as up;
                match &st {
                    Some(st) if st.running != [0; 20] => row(self, b, &mut y, small, white(), say(Say::UpdateRunning(commit(&st.running).as_str())).as_str(), None),
                    _ => row(self, b, &mut y, small, white(), tr(Msg::UpdateDevBuild), None),
                }
                if let Some(st) = st.as_ref().filter(|st| st.release != [0; 20]) {
                    row(self, b, &mut y, small, white(), say(Say::UpdateRelease(commit(&st.release).as_str())).as_str(), None);
                }
                match st.as_ref().map(|st| st.phase) {
                    Some(up::STAGING) => {
                        let st = st.as_ref().unwrap();
                        row(self, b, &mut y, small, grey(), say(Say::FetchingOf { name: "ferros", got: size(st.got).as_str(), total: size(st.size).as_str() }).as_str(), None);
                    }
                    Some(up::CHECKING) => row(self, b, &mut y, small, grey(), tr(Msg::UpdateChecking), None),
                    Some(up::READY) => {
                        let arg = st.as_ref().unwrap().arg;
                        button(self, b, &mut y, tr(Msg::UpdateInstall), false, Some(Choice::UpdateInstall(arg)));
                        notes(b, &mut y, tr(Msg::AllowUnlockingAsks));
                    }
                    Some(up::WRITING) => row(self, b, &mut y, small, grey(), tr(Msg::UpdateWriting), None),
                    Some(up::DONE) => {
                        row(self, b, &mut y, small, white(), tr(Msg::UpdateWritten), None);
                        button(self, b, &mut y, tr(Msg::UpdateRestart), false, Some(Choice::UpdateRestart));
                    }
                    Some(up::REFUSED) => {
                        let st = st.as_ref().unwrap();
                        row(self, b, &mut y, small, white(), tr(Msg::UpdateNotInstalled), None);
                        rows(self, b, &mut y, note, dim(), st.words());
                        button(self, b, &mut y, tr(Msg::UpdateFetch), false, Some(Choice::UpdateFetch));
                    }
                    _ => button(self, b, &mut y, tr(Msg::UpdateFetch), false, Some(Choice::UpdateFetch)),
                }
                notes(b, &mut y, tr(Msg::UpdateNote));
            }
            // The device as its kernel counts it (owner, 2026-12-09; device.rs, docs/DEVICE-PAGE.md).
            "device" => device::draw(self, b, sh, &mut y, p),
            "log" => {
                // The kernel's console as it keeps it (owner, 2026-12-03: "we do need to show the log in settings"; what `diag console kept` shows), the newest line last, each line wrapped as a row's words are, a line's height apart, on one card of its own.
                // Drawn only where it falls within a reach of the band: the lines above and below are counted for the page's height and cost the display nothing.
                // The card is drawn by hand, not thru `row`, so its ground can be bounded the same way while the page's height stays the text's (`log_height` measures this layout).
                // WHY the bounds: the display rasterises a ground whole, and one the ring's length tall took it 33 ms a pass, 10 frames a second (2026-12-03). PROOF: the band is what the page shows, so nothing a reach beyond it is ever seen.
                self.log_take();
                let px = note;
                let (_, top, bottom) = self.bands();
                let fits = ((edge - gut) * 8 / (px * 5)) as usize;
                let (step, reach) = (uu(3, 2), uu(8, 1));
                let text = core::mem::take(&mut self.log);
                let first = y;
                for line in Self::log_lines(&text) {
                    let line = alloc::string::String::from_utf8_lossy(line);
                    let mut rest = line.trim_end();
                    loop {
                        let cut = Self::log_cut(rest, fits);
                        if y + reach >= top && y - reach <= bottom {
                            b.text(gut, y, px as u16, sh.look.note, 0, rest[..cut].trim_end());
                        }
                        rest = rest[cut..].trim_start();
                        y += step;
                        if rest.is_empty() {
                            break;
                        }
                    }
                }
                let last = y - step;
                // The ground after the rows (it lies behind them), from two units over the first to a unit and a half under the last, within the reach either side of the band.
                let within = |v: i64| if v < top - reach { top - reach } else if v > bottom + reach { bottom + reach } else { v };
                sh.ground(b, within(first - uu(2, 1)), within(last + uu(3, 2)), false, None);
                y += uu(3, 1);
                self.log = text;
            }
            "deck" => {
                // Everything on the deck, each row opening its card (`card`): what it is, who made it, its rights as switches (owner, 2026-11-08: per kist, its rights; a tap changes the answer for every device of the person's, and a kist running is killed and started again with the answers as they now stand), stop, update and unstow.
                let ks = self.kists.kists.clone();
                // The stower's (stower.rs): the directory and the jobs under way. Sizes in the person's number base.
                let inst = self.stower.clone();
                let f = ferros_sys::numbers(Style::Glyphs);
                // A job's bar (fluor's slider track, op 48, its knob no wider than the track) and its stage in words under it; a finished job's words alone.
                let progress = |m: &mut Map, b: &mut Batch, y: &mut i64, j: &stower::Job| {
                    if j.stage < stower::DONE {
                        sh.more(b, *y);
                        let (a, z) = m.track(cx);
                        let tr = uq >> 3;
                        b.slider(a, z, *y, tr, tr, stower::share(j), sh.look.accent, dim(), white());
                        sh.at(*y);
                        *y += uu(3, 2);
                    }
                    let l = stower::words(j, f);
                    row(m, b, y, note, if j.stage == stower::FAILED { white() } else { grey() }, l.as_str(), None);
                };
                // The page as cards (owner, 2026-11-24, on the Pro: "the deck list ... is really hard to tell what's going on. Can we add icons, spacers, buttons, stuff to make it more intuitive?"): every thing a card led by its own picture with its state's glow, sections under headings, the actions as pills, a disabled one drawn dim.
                // Sizes in the page's unit (`uq`, the global app scale's), so the page scales and themes with every other: a card 6.5 units tall (a 4-unit tier with the picture, the name and a line under it, then a 2.5-unit tier of pills), half a unit between cards, a unit of margin either side.
                // Only the cards that meet the page's band are sent (their room still taken), so a list of any length costs a screen's ops.
                let u = uu(1, 1);
                let (cl, cr) = (cx - half + u, cx + half - u);
                let card_h = uu(13, 2);
                let gap = uu(1, 2);
                let plain = ferros_sys::theme::current().button[0];
                let shows = |y0: i64, h: i64| y0 + h + u > top && y0 - u < bottom;
                // A card's ground (sheet.rs `ground`, the generic pages' own): fluor's pill with no label in the family's card colour and two-tone edge (on the Pro, the page's own ground inside the edge read as no card at all), in the control colour while a finger is down on it, its light edge the running glow's 500 nm while the thing runs (`light`, as its circle carries it); sent after what is on it (what is sent first is in front), its tap after theirs (the first place holding a point wins).
                let card = |m: &mut Map, b: &mut Batch, y0: i64, h: i64, what: Option<Choice>, light: Option<u32>| {
                    let down = what.is_some() && m.pressed == what;
                    sh.ground(b, y0, y0 + h, down, light);
                    if let (true, Some(c)) = (hit, what) {
                        m.push_row(cl, cr, y0, y0 + h, c);
                    }
                };
                // A pill from x0 to x1 centred on y, on its card: 0 the action (the family's control colour; the theme's plain fill while pressed), 1 a quiet one (the page's ground inside the edge, the control colour while pressed), 2 disabled (the card's own fill, a dim edge and label, no tap).
                let pill = |m: &mut Map, b: &mut Batch, x0: i64, x1: i64, y: i64, t: &str, style: u8, what: Option<Choice>| {
                    let down = style != 2 && what.is_some() && m.pressed == what;
                    let look = match style {
                        0 => [if down { plain } else { sh.look.control }, sh.look.rim, sh.look.ground, white()],
                        1 => [if down { sh.look.control } else { sh.look.ground }, sh.look.control, sh.look.card, white()],
                        _ => [sh.look.card, dim(), dim(), dim()],
                    };
                    let h = uu(7, 4);
                    b.button((x0 + x1) / 2, y, x1 - x0, h, note, look, t);
                    if let (true, Some(c)) = (hit && style != 2, what) {
                        m.push_row(x0, x1, y - h / 2, y + h / 2, c);
                    }
                };
                // Pills sharing the text column of a card whose top is y0, half a unit apart on the action tier, each as wide as its share of the characters (four more each for its rounded ends), so a long label in one language takes room from a short one beside it rather than running into it.
                let pills = |m: &mut Map, b: &mut Batch, y0: i64, ps: &[(&str, u8, Option<Choice>)]| {
                    let n = ps.len() as i64;
                    let (x0, x1) = (cl + uu(4, 1), cr - u);
                    let weight = |t: &str| t.chars().count() as i64 + 4;
                    let all: i64 = ps.iter().map(|p| weight(p.0)).sum();
                    let room = x1 - x0 - gap * (n - 1);
                    let mut a = x0;
                    for &(t, style, what) in ps {
                        let w = room * weight(t) / all;
                        pill(m, b, a, a + w, y0 + uu(5, 1), t, style, what);
                        a += w + gap;
                    }
                };
                // A thing's picture (display op 77's longer form): scene circle `index` (G#FF none), radius r, with the state its glow says and its loading pie, so the page's bytes change when they do.
                // `icon`: for a card that is no circle of the deck (index G#FF), the icon the display holds for it, named by its `hp` (the op's longest form); the op carries it only once the display holds it (`pandok_held`), so the op's bytes change when the icon arrives and the card is drawn again.
                let picture = |b: &mut Batch, x: i64, y: i64, r: i64, index: u8, glow: (ferros_glow::Glow, u16), pie: ferros_glow::pie::Shares, icon: Option<ferros_thing::Hp>| {
                    let mut m = [0u8; 49];
                    m[0] = 77;
                    // Only cards meeting the band are drawn (`shows`), so x and y are on the screen, inside the fields.
                    // The row carries the band's scroll as every op of a scroll band does (`scroll_band`, `dy`): until 2026-12-08 this op alone was sent in the glass's rows, so the display, which draws a band's ops at their row less the scroll, moved the pictures twice as far as their cards (the owner, on the Pro: "The icons next to each item in the deck settings page scroll too fast and then go under other content").
                    // No overflow: `dy` is under 2^14 and y is on the glass, so the sum is inside the field.
                    m[1..3].copy_from_slice(&(x as i16).to_le_bytes());
                    m[3..5].copy_from_slice(&((y + b.dy) as i16).to_le_bytes());
                    m[5..7].copy_from_slice(&(r as u16).to_le_bytes());
                    m[7] = index;
                    m[8] = glow.0 as u8;
                    m[9..11].copy_from_slice(&glow.1.to_le_bytes());
                    m[11..17].copy_from_slice(&pie.bytes());
                    match icon {
                        Some(hp) => {
                            m[17..49].copy_from_slice(hp.as_bytes());
                            b.op(&m);
                        }
                        None => b.op(&m[..17]),
                    }
                };
                // A line cut to what fits `width` at `px`, by the face's average advance as `row` judges it (five eighths of the size), an ellipsis where it was cut (the Pro, 2026-11-24: Photon's about ran past its card).
                let cut = |t: &str, width: i64, px: i64| -> Line {
                    let fits = (width * 8 / (px * 5)) as usize;
                    let mut l = Line::new();
                    if t.chars().count() <= fits {
                        l.s(t);
                    } else {
                        // WHY the test: a column narrower than one character (fits 0) keeps no character, only the ellipsis; fits - 1 would wrap. Past it the line has more than `fits` characters, so the (fits - 1)th exists.
                        let end = if fits == 0 { 0 } else { t.char_indices().nth(fits - 1).map_or(t.len(), |(k, _)| k) };
                        l.s(t[..end].trim_end());
                        l.s("\u{2026}");
                    }
                    l
                };
                // A card's message lines: the line under its name and a stower's words, wrapped to their column, each line past the first a step lower and the card that much taller (`grown`).
                let step = uu(3, 2);
                let column = cr - uu(5, 2) - (cl + uu(4, 1));
                let words_width = cr - u - (cl + uu(4, 1));
                let grown = |t: &str, width: i64| (wrap_lines(t, width, note).len() as i64 - 1) * step;
                // A card's top tier: its picture, its name cut to the column left of the chevron, the line under it (dim or grey) wrapped to that column, and the chevron saying it opens (when it does).
                let face = |b: &mut Batch, y0: i64, index: u8, glow: (ferros_glow::Glow, u16), pie: ferros_glow::pie::Shares, icon: Option<ferros_thing::Hp>, name: &str, under: &str, under_colour: u32, opens: bool| {
                    picture(b, cl + uu(2, 1), y0 + uu(2, 1), uu(3, 2), index, glow, pie, icon);
                    b.text(cl + uu(4, 1), y0 + uu(7, 4), small as u16, white(), 0, cut(name, column, small).as_str());
                    // The faint colour on the card is the family's note colour, as on every page's cards.
                    let under_colour = if under_colour == dim() { sh.look.note } else { under_colour };
                    for (k, line) in wrap_lines(under, column, note).iter().enumerate() {
                        b.text(cl + uu(4, 1), y0 + uu(25, 8) + k as i64 * step, note as u16, under_colour, 0, line);
                    }
                    if opens {
                        b.text(cr - u, y0 + uu(9, 4), uu(3, 2) as u16, sh.look.note, 2, "\u{203A}");
                    }
                };
                // A section's heading: its words and how many under it, grey, at the cards' left, two units above; a card of the generic rows open over it closed first (the cards below are this page's own, laid out by hand).
                let heading = |b: &mut Batch, y: &mut i64, t: &str, count: Option<usize>| {
                    sh.close(b, y);
                    *y += uu(2, 1);
                    let mut l = Line::new();
                    l.s(t);
                    if let Some(c) = count {
                        l.s(" \u{B7} ");
                        let _ = tatau::count(&mut l, f, c as u64, 1);
                    }
                    b.text(cl + uu(1, 2), *y, u as u16, grey(), 0, l.as_str());
                    *y += u;
                };
                // A kist offered over USB (docs/KISTS.md "Stowing"; owner, 2026-11-11: "the proper term for installing a kist is stow"), a card of its own above everything.
                // Being checked: its pie on a plain picture and the stage under its name. Checked: what it is, who made it, its version and size, plainly whether its code is unchecked (a development build's native code), what it asks for and why, then Stow and Cancel. Nothing is in the person's list before Stow.
                // Once stowed it is a card in the kists below, so a finished offer is not shown here (until 2026-11-24 each one stayed at the top as its name and "stowed", sixteen of them on the Pro pushing the list off the screen); one that failed shows how, while it is the newest offer.
                let last_offer = inst.jobs.iter().rev().find(|j| j.kind == stower::KIND_OFFER).map(|j| j.capsule);
                for j in inst.jobs.iter().filter(|j| j.kind == stower::KIND_OFFER) {
                    sh.close(b, &mut y);
                    match (j.stage, inst.offer.as_ref().filter(|o| o.capsule == j.capsule)) {
                        (stower::ASKING, Some(o)) => {
                            let y0 = y;
                            let x = cl + uu(4, 1);
                            let width = cr - u - x;
                            // Left-aligned lines in the text column, wrapped at spaces by the face's average advance as `row` wraps (`wrap_lines`).
                            let lines = |b: &mut Batch, y: &mut i64, px: i64, colour: u32, t: &str| {
                                for line in wrap_lines(t, width, px) {
                                    b.text(x, *y, px as u16, colour, 0, line);
                                    *y += uu(3, 2);
                                }
                            };
                            let mut t = Line::new();
                            let _ = write!(t, "{} ", o.name);
                            let _ = ferros_kist::write_version(&mut t, f, &o.version.0);
                            picture(b, cl + uu(2, 1), y0 + uu(2, 1), uu(3, 2), 0xFF, (ferros_glow::Glow::None, 0), ferros_glow::pie::Shares::DONE, None);
                            let mut yy = y0 + uu(5, 4);
                            lines(b, &mut yy, note, grey(), tr(Msg::OfferedOverUsb));
                            lines(b, &mut yy, small, white(), t.as_str());
                            // Its developer by the name the capsule gives (the person's pin keeps the same), else its key's first bytes; its size.
                            let mut d = Line::new();
                            if o.developer_name.is_empty() {
                                short_key(&mut d, &o.developer);
                            } else {
                                d.s(&o.developer_name);
                            }
                            let mut by = say(Say::ByDeveloper(d.as_str()));
                            by.s(" \u{B7} ");
                            let _ = tatau::size_bits(&mut by, f, o.size << 3, 1);
                            lines(b, &mut yy, note, grey(), by.as_str());
                            if o.native {
                                lines(b, &mut yy, note, white(), tr(Msg::UncheckedDevOnly));
                            }
                            // Only what its first start will ask: the implicit set (ferros_kist::IMPLICIT) is every kist's, never asked, so an older capsule's declaration of it is not shown.
                            if !o.wants.iter().any(|w| !ferros_kist::implicit(w.0)) {
                                lines(b, &mut yy, note, dim(), tr(Msg::AsksForNothing));
                            } else {
                                lines(b, &mut yy, note, grey(), tr(Msg::AsksAtFirstStart));
                                for (right, reason) in o.wants.iter().filter(|w| !ferros_kist::implicit(w.0)) {
                                    lines(b, &mut yy, note, white(), right_name(*right as usize));
                                    lines(b, &mut yy, note, dim(), reason);
                                }
                            }
                            // Stow and Cancel on the card's last tier.
                            let h = yy - y0 + uu(5, 2);
                            pills(self, b, yy - uu(9, 2), &[(tr(Msg::Stow), 0, Some(Choice::Stow(true))), (tr(Msg::Cancel), 1, Some(Choice::Stow(false)))]);
                            card(self, b, y0, h, None, None);
                            y += h + gap;
                        }
                        // Under way: its pie on a plain picture (G#FF, the stower's shares), its stage under its name.
                        (s, _) if s < stower::DONE || (s == stower::FAILED && last_offer == Some(j.capsule)) => {
                            if shows(y, uu(4, 1)) {
                                let pie = if s < stower::DONE { stower::pie(j).unwrap_or(ferros_glow::pie::Shares::DONE) } else { ferros_glow::pie::Shares::DONE };
                                let words = stower::words(j, f);
                                face(b, y, 0xFF, (ferros_glow::Glow::None, 0), pie, None, if j.name.is_empty() { tr(Msg::OfferedOverUsb) } else { &j.name }, words.as_str(), if s == stower::FAILED { white() } else { grey() }, false);
                                card(self, b, y, uu(4, 1), None, None);
                            }
                            y += uu(4, 1) + gap;
                        }
                        // Stowed: a card in the kists below.
                        _ => {}
                    }
                }
                // A thing's card (owner, 2026-11-12, of four ways to see a kist's info: "just 4", the Deck's row opening its card): the only place its info shows, in place of the list while it is open, Back above it. One gone meanwhile (unstowed, here or on another device of theirs) closes it.
                let open = self.card.and_then(|c| ks.iter().position(|k| k.capsule == c));
                if open.is_none() {
                    self.card = None;
                }
                if self.sheet.is_some_and(|s| Some(s.capsule) != self.card) {
                    self.sheet = None;
                }
                if self.clear_armed.is_some() && self.clear_armed != self.card {
                    self.clear_armed = None;
                }
                // The unstow sheet, in the card's place (docs/KISTS.md "The unstow sheet"; owner, 2026-11-12: "ask if the user wants to clear data? and if so, what categories?"): each kind of thing the kist leaves, a tick to keep it, what it comes to; where it goes from; then Unstow, the second of the two taps. What is not kept is erased at once: no bin.
                if let (Some(ki), Some(sh)) = (open, self.sheet) {
                    let k = &ks[ki];
                    button(self, b, &mut y, tr(Msg::Back), false, Some(Choice::UnstowCancel));
                    row(self, b, &mut y, uu(3, 2), white(), &k.name, None);
                    y -= uu(3, 4);
                    row(self, b, &mut y, note, grey(), tr(Msg::UnstowWhatToKeep), None);
                    // What it kept for itself: its own domain (caches, downloaded areas, its settings), with its size as the vault counts it; cleared by default (useless without it, and the bulk).
                    mark(self, b, &mut y, 50, tr(Msg::KeptForItself), sh.keep_data, Some(Choice::UnstowKeep(SHEET_DATA)));
                    y -= uu(3, 4);
                    let l = match self.sheet_size.filter(|s| s.0 == sh.capsule).and_then(|s| s.1) {
                        // Seen on the 8a, 2026-11-12: "nothing yet, of no use without it" says more than there is.
                        Some((_, 0)) => {
                            let mut l = Line::new();
                            l.s(tr(Msg::NothingYet));
                            l
                        }
                        Some((bytes, _)) => {
                            let mut s = Line::new();
                            let _ = tatau::size_bits(&mut s, f, bytes << 3, 1);
                            say(Say::KeptForItself(s.as_str()))
                        }
                        // Not counted yet, or the vault did not say: its size is left out.
                        None => {
                            let mut l = Line::new();
                            l.s(tr(Msg::UselessWithoutIt));
                            l
                        }
                    };
                    row(self, b, &mut y, note, dim(), l.as_str(), None);
                    // What it made for the person (items in the hold, docs/STORE.md): kept by default, theirs. The hold is not built, so the row shows only when there is something (`hold_items`).
                    if hold_items(&k.developer, &k.option) > 0 {
                        mark(self, b, &mut y, 50, tr(Msg::ThingsMadeForYou), sh.keep_made, Some(Choice::UnstowKeep(SHEET_MADE)));
                        y -= uu(3, 4);
                        row(self, b, &mut y, note, dim(), tr(Msg::ThingsMadeYours), None);
                    }
                    // The person's answers: kept by default, so a stow again asks nothing. They are the person's on every device, so from this device only they stay, ticked and fixed.
                    if sh.here_only {
                        mark(self, b, &mut y, 50, tr(Msg::YourAnswers), true, None);
                        y -= uu(3, 4);
                        row(self, b, &mut y, note, dim(), tr(Msg::AnswersOtherDevices), None);
                    } else {
                        mark(self, b, &mut y, 50, tr(Msg::YourAnswers), sh.keep_answers, Some(Choice::UnstowKeep(SHEET_ANSWERS)));
                        y -= uu(3, 4);
                        row(self, b, &mut y, note, dim(), tr(if sh.keep_answers { Msg::AnswersAskNothing } else { Msg::AnswersAskAgain }), None);
                    }
                    // Its notes, always: nothing would be left to open them.
                    row(self, b, &mut y, note, dim(), tr(Msg::NotesGoWithIt), None);
                    y += uu(1, 2);
                    row(self, b, &mut y, note, grey(), tr(Msg::UnstowFrom), None);
                    radios(self, b, &mut y, &[tr(Msg::AllYourDevices), tr(Msg::ThisDeviceOnly)], sh.here_only as usize, &|v| Choice::UnstowFrom(v == 1));
                    row(self, b, &mut y, note, dim(), tr(Msg::GoneMeansGone), None);
                    button(self, b, &mut y, tr(Msg::Unstow), false, Some(Choice::UnstowGo));
                    button(self, b, &mut y, tr(Msg::Cancel), false, Some(Choice::UnstowCancel));
                    split(b, &mut y);
                    self.page_h[p] = y - uu(2, 1) - y0;
                    return;
                }
                if let Some(ki) = open {
                    let k = &ks[ki];
                    let puck = puck_icon(&ks, ki);
                    button(self, b, &mut y, tr(Msg::Back), false, Some(Choice::CardBack));
                    // Back a card of its own; its picture and name on the page's ground under it.
                    split(b, &mut y);
                    // Its picture over its name, larger, with its state's glow and its loading pie, as on its card in the list.
                    let i = ki + 1;
                    picture(b, cx, y + u, uu(2, 1), scene_byte(i), self.state(i), self.pie_of(i), None);
                    y += uu(9, 2);
                    row(self, b, &mut y, uu(3, 2), white(), &k.name, None);
                    y -= uu(3, 4);
                    row(self, b, &mut y, note, grey(), tr(if puck.is_some() { Msg::KindPuck } else { Msg::KindKist }), None);
                    let st = self.kist_state(&k.capsule);
                    // Who made it, a kist or a puck: the developer's name as their first kist here gave it (the person's pin), and always their key's first bytes, which is who they are.
                    {
                        let mut d = Line::new();
                        if let Some(n) = self.kists.pins.iter().find(|q| q.developer == k.developer).and_then(|q| q.name.as_ref()) {
                            let _ = write!(d, "{n} ");
                        }
                        short_key(&mut d, &k.developer);
                        fact_wrap(b, &mut y, tr(Msg::MadeBy), d.as_str());
                        // The key again as six words of the voca list (ferros_keyface; owner, 2026-12-29, of a development build stowed beside its release: "signature words from our wordlist"): two kists of one name signed by two keys read differently here.
                        let mut w = Line::new();
                        for (i, word) in ferros_keyface::words(&k.developer).iter().enumerate() {
                            let _ = write!(w, "{}{word}", if i == 0 { "" } else { " " });
                        }
                        y -= uu(3, 4);
                        let words_at = y;
                        row(self, b, &mut y, note, dim(), w.as_str(), None);
                        // The key once more as its picture (keymark.rs: the attest mark's renderer in the signer's look, the owner's choice of 2026-12-29), an orb under its words on the same card; its place is the card's own colour until its first square is drawn.
                        let side = uu(6, 1);
                        let top = words_at + uu(1, 1);
                        keymark::show(b, cx - side / 2, top, side, &k.developer);
                        sh.at(top + side - uu(1, 2));
                        y = top + side + uu(2, 1);
                    }
                    if puck.is_some() {
                        // A puck: its rights and its remove. It is never opened, so it has no state to stop.
                    } else {
                        // Its version as its signed declaration writes it, in the person's base, leading zero parts left out.
                        let mut v = Line::new();
                        match k.version.as_ref() {
                            Some(ver) => {
                                let _ = ferros_kist::write_version(&mut v, f, &ver.0);
                            }
                            None => {
                                v.s("-");
                            }
                        }
                        // A development build says so beside its version (its capsule's signed channel, docs/KISTS.md "The development channel").
                        if k.channel == ferros_kist::channel::DEVELOPMENT {
                            let _ = write!(v, " \u{B7} {}", tr(Msg::DevelopmentBuild));
                        }
                        fact(b, &mut y, tr(Msg::FactVersion), v.as_str());
                        // Its capsule's size where it is known: the pandok listing this very capsule, else the job that brought it while the stower still holds it. The person's list keeps no size, and the map holds no right to `capsules.`.
                        let size = inst.dir.iter().find(|e| e.capsule == k.capsule).map(|e| e.size).or_else(|| inst.job_for(&k.capsule).map(|j| j.total).filter(|&t| t != 0));
                        let mut s = Line::new();
                        match size {
                            Some(z) => {
                                let _ = tatau::size_bits(&mut s, f, z << 3, 1);
                            }
                            None => {
                                s.s("-");
                            }
                        }
                        fact(b, &mut y, tr(Msg::Size), s.as_str());
                        // Its identity (KISTS.md: its developer and option, what its answers and its domain are kept by, unchanged by an update), each shortened to its first bytes.
                        let mut id = Line::new();
                        short_key(&mut id, &k.developer);
                        id.s(" ");
                        short_key(&mut id, &k.option);
                        fact_wrap(b, &mut y, tr(Msg::Identity), id.as_str());
                        // Its state as its glow says it, a stop's reason under it; "-" before the kernel has said which kists are alive.
                        fact(b, &mut y, tr(Msg::State), st.map_or("-", |s| tr(s.0)));
                        if let Some((_, Some(why))) = st {
                            row(self, b, &mut y, note, dim(), tr(why_words(why)), None);
                        }
                        // What it keeps: its own domain (the vault under the person's key and its identity). Its size is not told to the map yet; the hold (STORE.md) is later.
                        fact(b, &mut y, tr(Msg::Keeps), tr(Msg::OwnDomain));
                    }
                    // Its rights, each a switch (asked once, ever, per person, per kist, per right: the person's answer, kept for all their devices; switched off, the right is taken back, the kist killed and started again without it), the developer's reason under each, "using now" while it holds a claim on it (only GPS is claimed today). Only the asked ones: the implicit set (ferros_kist::IMPLICIT) is every kist's and has no switch (owner, 2026-11-12, "Yes on the implicit set").
                    y += uu(1, 2);
                    label(b, &mut y, tr(Msg::PagePermissions));
                    if !k.wants.iter().any(|w| w.asked()) {
                        row(self, b, &mut y, note, dim(), tr(Msg::AsksForNothing), None);
                    }
                    let gps = ferros_sys::claim::GPS;
                    let using = if k.wants.iter().any(|w| w.right as u64 == gps) { self.users(gps) } else { Vec::new() };
                    for (j, w) in k.wants.iter().enumerate().filter(|(_, w)| w.asked()) {
                        let right = right_name(w.right as usize);
                        // In use now: the for-you bead's 400 nm mark at the row's edge (owner, 2026-11-28: in place of the words "using now").
                        let used = w.answer.is_some() && w.right as u64 == gps && using.iter().any(|u| u.as_ref() == Some(&k.capsule));
                        let l = if w.answer.is_none() {
                            say(Say::NotAskedYet(right))
                        } else {
                            let mut l = Line::new();
                            l.s(right);
                            l
                        };
                        mark_used(self, b, &mut y, 50, l.as_str(), w.answer.is_some_and(|a| a.0), Some(Choice::Answer(ki as u8, j as u8)), used);
                        y -= uu(3, 4);
                        row(self, b, &mut y, note, dim(), &w.reason, None);
                        // Its people, once granted (docs/FACETS.md "People": "all, or the ones you choose"): all of them, or the chosen, each of the person's people a checkbox; kept in the person's space, so every device knows the same choice. As the identity service last said (`people_thread`, asked when the card opened).
                        if w.right == ferros_kist::PEOPLE && w.answer.is_some_and(|a| a.0) {
                            let cp = card_people();
                            if cp.kist[..32] == k.developer && cp.kist[32..] == k.option {
                                radios(self, b, &mut y, &[tr(Msg::PeopleAll), tr(Msg::PeopleChosen)], (!cp.all) as usize, &|v| Choice::PeopleAll(ki as u8, v == 0));
                                if !cp.all {
                                    if cp.n() == 0 {
                                        row(self, b, &mut y, note, dim(), tr(Msg::NoPeopleYet), None);
                                    }
                                    for i in 0..cp.n() {
                                        mark(self, b, &mut y, 50, cp.shown(i), cp.rows[i].picked, Some(Choice::PersonPick(ki as u8, i as u32)));
                                    }
                                }
                            }
                        }
                    }
                    // Whether it may ask again for a right the person refused (owner, 2026-12-11: "requesting permissions repeatedly, no limit. Do put an option in to disable permission requests"; ferros_kist `ask`): on while they never chose; off, a refused right stays refused with nothing asked. The person's, for all their devices, as the answers above. Only where there is a right to ask for.
                    if k.wants.iter().any(|w| w.asked()) {
                        mark(self, b, &mut y, 50, tr(Msg::MayAskAgain), k.asks_again(), Some(Choice::AskAgain(ki as u8)));
                    }
                    split(b, &mut y);
                    // Its actions, a card of their own. A restore or an unstow of it under way, or one that failed, first; while one is under way, no unstow.
                    let job = inst.job_for(&k.capsule).filter(|j| j.stage != stower::DONE);
                    if let Some(j) = job {
                        progress(self, b, &mut y, j);
                    }
                    let busy = job.is_some_and(|j| j.stage < stower::DONE);
                    // Stop, while it runs: one shot dead (init's OP_STOP), no record kept (the person's own act), so it goes to not running.
                    if st.is_some_and(|s| s.0 == Msg::Running) && puck.is_none() {
                        button(self, b, &mut y, tr(Msg::Stop), false, Some(Choice::Stop(ki as u8)));
                    }
                    // Follow development builds (docs/KISTS.md "The development channel"), a kist's own switch shown while Developer mode is on: on, the newer of its release and its development build is offered; off, its release, the way back from a development build even when older.
                    if (DEV || self.dev) && puck.is_none() {
                        let on = self.follows(k);
                        mark(self, b, &mut y, 50, tr(Msg::FollowDevelopment), on, Some(Choice::Follow(ki as u8)));
                    }
                    // Update, when the pandok lists a newer version of the same kist in the channel this device takes for it (its identity; stower.rs `update_for`, ferros_kist `update_of`; one stowed before versions takes any listed one), its update's bar while it runs.
                    let newer = self.update_for(k);
                    if let Some(di) = newer {
                        let e = &inst.dir[di];
                        let up = inst.job_for(&e.capsule).filter(|j| j.stage != stower::DONE);
                        if let Some(j) = up {
                            progress(self, b, &mut y, j);
                        }
                        if !up.is_some_and(|j| j.stage < stower::DONE) {
                            let mut l = Line::new();
                            let _ = write!(l, "{}, ", tr(Msg::Update));
                            let _ = tatau::size_bits(&mut l, f, e.size << 3, 1);
                            button(self, b, &mut y, l.as_str(), false, Some(Choice::StowListed(di as u8)));
                        }
                    }
                    // Unstow in two taps: the first opens the unstow sheet (what is kept, from where), whose Unstow is the second. A puck's too since 2026-12-30 (the owner, of the Satellite puck's card: "that whole box ticking at unstow is absent. No option to clear data"): until then a puck's was armed and done with nothing asked, from when a puck kept nothing of its own, and its domain stayed in the vault.
                    if inst.here && !busy {
                        button(self, b, &mut y, tr(Msg::Unstow), false, Some(Choice::Unstow(ki as u8)));
                    }
                    // Clear, without an unstow (owner, 2026-12-30: "clear data should mark free and kill the process. Up to them if they want to start it again. Same for pucks and kists"): what it kept for itself with its size as the vault counts it, erased in two taps; it stays stowed and is not started again.
                    if inst.here && !busy {
                        match self.sheet_size.filter(|s| s.0 == k.capsule).and_then(|s| s.1) {
                            // Nothing kept: nothing to clear, and the card says so.
                            Some((_, 0)) => {
                                let mut l = Line::new();
                                let _ = write!(l, "{}: {}", tr(Msg::KeptForItself), tr(Msg::NothingYet));
                                row(self, b, &mut y, note, grey(), l.as_str(), None);
                            }
                            kept => {
                                let armed = self.clear_armed == Some(k.capsule);
                                button(self, b, &mut y, tr(if armed { Msg::TapAgainClear } else { Msg::ClearWhatItKept }), armed, Some(Choice::Clear(ki as u8)));
                                // Not counted yet, or the vault did not say: its size is left out.
                                if let Some((bytes, _)) = kept {
                                    let mut l = Line::new();
                                    let _ = tatau::size_bits(&mut l, f, bytes << 3, 1);
                                    row(self, b, &mut y, note, grey(), l.as_str(), None);
                                }
                            }
                        }
                    }
                    // The rest of the page is the list's; the card is all of it while open.
                    split(b, &mut y);
                    self.page_h[p] = y - uu(2, 1) - y0;
                    return;
                }
                // Everything on the deck as a circle, by kind (owner, 2026-11-12: "make sure the settings/items page lists kists and pucks. we may add more stuff to the home screen like contacts"): the kists first, then the pucks (a puck: a live circle never opened, docs/PUCKS.md), each kind a section under its heading, room for more kinds (contacts) as more sections.
                // A card: its picture with its state's glow (the deck's: running, stopped, not running, for you) and its loading pie while a restore, an update or an unstow brings it; its name; its state in words and its version; and its actions, Stop (dim while it is not running), Update with its size when the pandok lists a newer one, and Unstow (a kist's asked on its card, a puck's two taps there). The card itself opens the thing's card (About).
                // A job of its own under way: its stage in words in place of the pills, its pie on the picture; one that failed: its words in white over the pills' tier, the pills back.
                let pucks_n = (0..ks.len()).filter(|&ki| puck_icon(&ks, ki).is_some()).count();
                // The pandok is a page of its own under the Deck (owner, 2026-12-29): open, it stands in the list's place under a Back; closed, the list ends in one row that opens it.
                let pandok = self.pandok_open && inst.here;
                if pandok {
                    button(self, b, &mut y, tr(Msg::Back), false, Some(Choice::PandokBack));
                    split(b, &mut y);
                }
                if ks.is_empty() && !pandok {
                    heading(b, &mut y, tr(Msg::DeckKists), None);
                    row(self, b, &mut y, small, grey(), tr(Msg::NothingStowed), None);
                }
                for puck in [false, true] {
                    let n = if puck { pucks_n } else { ks.len() - pucks_n };
                    if n == 0 || pandok {
                        continue;
                    }
                    heading(b, &mut y, tr(if puck { Msg::DeckPucks } else { Msg::DeckKists }), Some(n));
                    for (ki, k) in ks.iter().enumerate().filter(|(ki, _)| puck_icon(&ks, *ki).is_some() == puck) {
                        let y0 = y;
                        let what = Some(Choice::Card(ki as u8));
                        let running = if puck { self.pucks_up.contains(&k.capsule) && !self.pucks_held.contains(&k.capsule) } else { self.kist_state(&k.capsule).is_some_and(|s| s.0 == Msg::Running) };
                        // Its state in words as its glow says it ("-" before the kernel has said which kists are alive), then its version in the person's base.
                        let mut l = Line::new();
                        if puck {
                            l.s(tr(if running { Msg::Running } else { Msg::NotRunning }));
                        } else {
                            l.s(self.kist_state(&k.capsule).map_or("-", |s| tr(s.0)));
                        }
                        if let Some(v) = k.version.as_ref() {
                            l.s(" \u{B7} ");
                            let _ = ferros_kist::write_version(&mut l, f, &v.0);
                        }
                        // A restore or an unstow of it under way, or an update of it (the newer capsule's job, in the channel this device takes for it), or one that failed (its words in white in place of the line under its name).
                        let newer = self.update_for(k);
                        let job = inst.job_for(&k.capsule).or_else(|| newer.and_then(|di| inst.job_for(&inst.dir[di].capsule))).filter(|j| j.stage != stower::DONE);
                        let failed = job.filter(|j| j.stage == stower::FAILED).map(|j| stower::words(j, f));
                        let under = failed.as_ref().map_or(l.as_str(), |w| w.as_str());
                        let doing = job.filter(|j| j.stage < stower::DONE).map(|j| stower::words(j, f));
                        // The card as tall as its wrapped words (`grown`), the tier under the message moved down by the message's extra lines.
                        let lift = grown(under, column);
                        let h = card_h + lift + doing.as_ref().map_or(0, |w| grown(w.as_str(), words_width));
                        y += h + gap;
                        if !shows(y0, h) {
                            continue;
                        }
                        let i = ki + 1;
                        face(b, y0, scene_byte(i), self.state(i), self.pie_of(i), None, &k.name, under, if failed.is_some() { white() } else { grey() }, true);
                        match &doing {
                            Some(w) => {
                                for (kk, line) in wrap_lines(w.as_str(), words_width, note).iter().enumerate() {
                                    b.text(cl + uu(4, 1), y0 + lift + uu(41, 8) + kk as i64 * step, note as u16, grey(), 0, line);
                                }
                            }
                            None => {
                                let mut up = Line::new();
                                let mut ps: Vec<(&str, u8, Option<Choice>)> = Vec::with_capacity(3);
                                ps.push((tr(Msg::Stop), if running { 1 } else { 2 }, Some(Choice::Stop(ki as u8))));
                                if let Some(di) = newer {
                                    let _ = write!(up, "{} \u{B7} ", tr(Msg::Update));
                                    let _ = tatau::size_bits(&mut up, f, inst.dir[di].size << 3, 1);
                                    ps.push((up.as_str(), 0, Some(Choice::StowListed(di as u8))));
                                }
                                ps.push((tr(Msg::Unstow), if inst.here { 1 } else { 2 }, Some(Choice::UnstowAsk(ki as u8))));
                                pills(self, b, y0 + lift, &ps);
                            }
                        }
                        card(self, b, y0, h, what, running.then(|| look::glow(ferros_glow::Glow::Running)));
                    }
                }
                // The pandok (the directory, kists.fgtw.org; owner, 2026-11-11: "pandok is the place with the things"), under the deck: each kist it lists that is not on the deck, or is at an older version there, a card with Stow or Update and its size.
                // A kist on the deck at the newest listed version is not listed again (owner, 2026-11-24: fold them); one line says so.
                // Two listed under one name by different developers each show their developer's key's first bytes (`G#…`), so the two can be told apart.
                if inst.here && !pandok {
                    sh.close(b, &mut y);
                    y += uu(2, 1);
                    row(self, b, &mut y, small, white(), tr(Msg::Pandok), Some(Choice::PandokOpen));
                }
                if pandok {
                    heading(b, &mut y, tr(Msg::Pandok), None);
                    match inst.dir_state {
                        0 | 1 => row(self, b, &mut y, note, grey(), tr(Msg::PandokReading), None),
                        3 => row(self, b, &mut y, note, grey(), tr(Msg::PandokUnreachable), None),
                        _ if inst.dir.is_empty() => row(self, b, &mut y, note, grey(), tr(Msg::PandokEmpty), None),
                        _ => {}
                    }
                    if inst.dir_state == 2 && !inst.dir_checked {
                        row(self, b, &mut y, note, dim(), tr(Msg::PandokUnchecked), None);
                    }
                    let mut folded = false;
                    for (di, e) in inst.dir.iter().enumerate() {
                        let mine = ks.iter().position(|k| k.developer == e.developer && k.option == e.option);
                        // Listed here: for a kist on the deck, the row its update would be (stower.rs `update_for`: its channel as this device follows it, newer than what is stowed, or the release again when a development build is stowed and not followed); for any other, its release (a development build is offered only to a device following it, from the kist's card).
                        let offered = match mine {
                            Some(ki) => self.update_for(&ks[ki]) == Some(di),
                            None => e.channel == ferros_kist::channel::RELEASE,
                        };
                        let job = inst.job_for(&e.capsule).filter(|j| j.stage != stower::DONE);
                        if !offered && job.is_none() {
                            // Current on the deck, in a channel this device takes for it: folded into the line below. A development build not followed is simply not this device's.
                            folded |= mine.is_some_and(|ki| e.channel == ferros_kist::channel::RELEASE || self.follows(&ks[ki]));
                            continue;
                        }
                        sh.close(b, &mut y);
                        let y0 = y;
                        let mut t = Line::new();
                        let _ = write!(t, "{} ", e.name);
                        let _ = ferros_kist::write_version(&mut t, f, &e.version.0);
                        let mut a = Line::new();
                        if inst.dir.iter().any(|o| o.name == e.name && o.developer != e.developer) {
                            short_key(&mut a, &e.developer);
                            a.s(" \u{B7} ");
                        }
                        // A development build says so first (its signed channel).
                        if e.channel == ferros_kist::channel::DEVELOPMENT {
                            a.s(tr(Msg::DevelopmentBuild));
                            a.s(" \u{B7} ");
                        }
                        a.s(&e.about);
                        // Its picture: the deck's circle when it is there (an update), its pie with it; else a plain one, with the stow's pie while it runs.
                        let (index, glow, pie) = match mine {
                            Some(ki) => (scene_byte(ki + 1), self.state(ki + 1), self.pie_of(ki + 1)),
                            None => (0xFF, (ferros_glow::Glow::None, 0), job.and_then(stower::pie).unwrap_or(ferros_glow::pie::Shares::DONE)),
                        };
                        let failed = job.filter(|j| j.stage == stower::FAILED).map(|j| stower::words(j, f));
                        let under = failed.as_ref().map_or(a.as_str(), |w| w.as_str());
                        let doing = job.filter(|j| j.stage < stower::DONE).map(|j| stower::words(j, f));
                        // As a deck card's: as tall as its wrapped words.
                        let lift = grown(under, column);
                        let h = card_h + lift + doing.as_ref().map_or(0, |w| grown(w.as_str(), words_width));
                        y += h + gap;
                        if !shows(y0, h) {
                            continue;
                        }
                        // Its own icon where it is not on the deck, once the display holds it (`pandok_icons`).
                        let icon = e.icon.filter(|hp| mine.is_none() && self.pandok_held.contains(hp));
                        face(b, y0, index, glow, pie, icon, t.as_str(), under, if failed.is_some() { white() } else { dim() }, mine.is_some());
                        match &doing {
                            Some(w) => {
                                for (kk, line) in wrap_lines(w.as_str(), words_width, note).iter().enumerate() {
                                    b.text(cl + uu(4, 1), y0 + lift + uu(41, 8) + kk as i64 * step, note as u16, grey(), 0, line);
                                }
                            }
                            None => {
                                let mut l = Line::new();
                                let _ = write!(l, "{} \u{B7} ", tr(if mine.is_some() { Msg::Update } else { Msg::Stow }));
                                let _ = tatau::size_bits(&mut l, f, e.size << 3, 1);
                                pills(self, b, y0 + lift, &[(l.as_str(), 0, Some(Choice::StowListed(di as u8)))]);
                            }
                        }
                        card(self, b, y0, h, mine.map(|ki| Choice::Card(ki as u8)), None);
                    }
                    if folded {
                        row(self, b, &mut y, note, dim(), tr(Msg::PandokRestOnDeck), None);
                    }
                }
            }
            "permissions" => {
                // First what is using a right now and what was used since the person last looked (owner, 2026-11-26: "easily see what is holding the permission open"), from the kernel's table: its own marks (a camera, the microphones, a Bluetooth scan) and the claims (docs/KERNEL.md "Rights in use"); each row a kist's card when the list names it.
                let settings = cap(self.grants, S_SETTINGS);
                // The visit's first settled look takes the kernel's log and tells it the person looked (op 7), which also clears the indicators' dimmed slots; the page keeps what it took for the visit (`perm_snap`).
                if live && hit && self.perm_snap.is_none() {
                    let mut buf = [0u8; ferros_sys::claim::LOG_REC << 5];
                    let n = ferros_sys::claim::log(settings, &mut buf).unwrap_or(0);
                    // WHY the min: the count is every record the kernel keeps; the buffer holds 2^5, the newest first.
                    self.perm_snap = Some(buf.chunks_exact(ferros_sys::claim::LOG_REC).take(n.min(1 << 5)).map(|r| r.try_into().unwrap()).collect());
                    ferros_sys::claim::seen(settings);
                }
                // A record's holder: a kist's capsule, None for a system process.
                let holder = |r: &[u8]| (r[1] == 1).then(|| <[u8; 32]>::try_from(&r[2..34]).unwrap());
                let mut buf = [0u8; ferros_sys::claim::LIVE_REC << 5];
                let n = ferros_sys::claim::live(settings, &mut buf).unwrap_or(0);
                // WHY the min: as the log's.
                let now: alloc::vec::Vec<[u8; ferros_sys::claim::LIVE_REC]> = buf.chunks_exact(ferros_sys::claim::LIVE_REC).take(n.min(1 << 5)).map(|r| r.try_into().unwrap()).collect();
                let snap = self.perm_snap.clone().unwrap_or_default();
                for (heading, recs) in [(Msg::InUseNow, now.iter().map(|r| &r[..]).collect::<alloc::vec::Vec<_>>()), (Msg::SinceYouLooked, snap.iter().map(|r| &r[..]).collect())] {
                    if recs.is_empty() {
                        continue;
                    }
                    // Each list a card under its label, a row a holder and its right (a kist's opening its card, its chevron saying so).
                    label(b, &mut y, tr(heading));
                    for r in recs {
                        let who = holder(r);
                        let mut l = Line::new();
                        self.user_name(&who, &mut l);
                        let _ = write!(l, " \u{B7} {}", right_name(r[0] as usize));
                        // A kist making sound opens the Sound page at its dial (owner, 2026-11-28: the sound bead's tap "opens that kist's dial"); any other row its card.
                        let at = who.and_then(|c| self.kists.kists.iter().position(|k| k.capsule == c));
                        let card = at.map(|ki| if r[0] == ferros_kist::AUDIO { Choice::SoundAt(ki as u8) } else { Choice::Card(ki as u8) });
                        row(self, b, &mut y, uu(5, 4), white(), l.as_str(), card);
                    }
                    split(b, &mut y);
                }
                // Then each right the other way round (owner, 2026-11-08: "who has GPS", "who has the network"), with the person's default for every new kist first: what its switch starts at in a first-launch question (out of the box, off).
                let ks = self.kists.kists.clone();
                // And who is using each right now (owner, 2026-11-10: "we need to be able to see what kists are using each permission"): a kist holding a claim on it says so by its name (`users`). GPS is claimed, and since 2026-11-26 the kernel marks the cameras, the microphones and Bluetooth's scans itself; a right nothing marks the use of lists no one as using it.
                // Only the asked rights: the implicit set (ferros_kist::IMPLICIT) is every kist's, with no default and no answer to turn (owner, 2026-11-12, "Yes on the implicit set").
                // Each right a card (owner, 2026-11-28): its name the card's head, the for-you bead's 400 nm mark at its edge while anything uses it; its rule, "new kists start on"; then each kist that wants it, a switch with the mark while that kist uses it.
                for r in (0..ferros_kist::RIGHTS.len()).filter(|&r| ferros_kist::asked_right(r as u8)) {
                    // Every right the kernel marks or a process claims: the mark beside the kist (since 2026-11-26 the cameras, the microphones and Bluetooth's scans as well as GPS).
                    let using = self.users(r as u64);
                    sh.row(b, y);
                    b.text(gut, y, uu(11, 8) as u16, white(), 0, right_name(r));
                    if !using.is_empty() {
                        sh.bead(b, y);
                    }
                    y += uu(3, 1);
                    let on = self.kists.defaults >> r & 1 == 1;
                    mark(self, b, &mut y, 50, tr(Msg::NewKistsStartOn), on, Some(Choice::Default(r as u8)));
                    for (ki, k) in ks.iter().enumerate() {
                        if let Some(j) = k.wants.iter().position(|w| w.right as usize == r) {
                            let (l, used) = self.want_label(k, j, &using);
                            mark_used(self, b, &mut y, 50, l.as_str(), k.wants[j].answer.is_some_and(|a| a.0), Some(Choice::Answer(ki as u8, j as u8)), used);
                        }
                    }
                    split(b, &mut y);
                }
            }
            _ => {
                // Developer: the panel's and the sensors' knobs (the temporal dither moved to Appearance, 2026-11-12); the light scope's channel a radio group.
                // The display's hit map in every fourth frame (owner, 2026-11-11: "a debug/devel checkbox for toggling on/off the hitmap on the fourth frame"); since 2026-11-18 its one switch (the two-finger slide is the screenshot), wherever this page is: every development build, and a release build after the twelve taps.
                let on = self.hit_view;
                mark(self, b, &mut y, 50, tr(Msg::HitMap), on, Some(Choice::HitMap));
                // The display's fade view beside it (owner, 2026-12-11: "a debug option next to the hitmap view toggle to do a .saturating_sub(1) for every time we show that phase so I see redraws come up bright and anything not redrawn slowly clips off to black").
                let on = self.fade_view;
                mark(self, b, &mut y, 50, tr(Msg::FadeView), on, Some(Choice::FadeView));
                if DEV {
                    // The panel's channels (owner, 2026-11-11: "a channel picker in debug that enables/disables red/green/blue of the panel output so I can look at channels"): a checkbox each, all on until a reboot unless changed here; an off channel is code 0 on every pixel the panel gets (display op 63).
                    label(b, &mut y, tr(Msg::PanelChannels));
                    for (c, name) in [Msg::ScopeRed, Msg::ScopeGreen, Msg::ScopeBlue].into_iter().enumerate() {
                        let on = self.channels >> c & 1 == 1;
                        mark(self, b, &mut y, 50, tr(name), on, Some(Choice::Channel(c as u8)));
                    }
                    // The release look (owner, same day: "a good spot for the release look, we can have it always be off and show orange, upon tap in UI it goes black and stays until a reboot"): off in the development look, its box and its label in the development orange; one tap and the display (and this map's hairlines) take the release look until a reboot (display op 64), the box checked from then on and taking no more taps. Never stored.
                    if DEV_LOOK && LOOK.load(Ordering::Relaxed) {
                        sh.row(b, y);
                        let (sw, colours, _) = mark_look(uu(5, 4), sh.look.accent);
                        b.mark(50, gut, y - uu(1, 2), uu(5, 4), uu(1, 1), sw, 4, [DEV_ORANGE, colours[1], DEV_ORANGE, colours[3]], tr(Msg::ReleaseLook));
                        sh.tap(self, y - uu(2, 1), y + uu(1, 1), Choice::ReleaseLook);
                        y += uu(3, 1);
                    } else {
                        mark(self, b, &mut y, 50, tr(Msg::ReleaseLook), true, None);
                    }
                    row(self, b, &mut y, note, grey(), tr(Msg::UntilReboot), None);
                }
                // The frame counter (owner, 2026-11-13: "can we get a fps counter?"): the display's frames a second for what is in front and its time a frame, in the console's USB circle while checked (display op 72).
                // On every build that has this page, off at every start, never stored, as the development views above.
                split(b, &mut y);
                let on = self.frames_on;
                mark(self, b, &mut y, 50, tr(Msg::FrameCounter), on, Some(Choice::FrameCounter));
                let sc = ferros_sys::pref(ferros_sys::PREF_SCOPE);
                label(b, &mut y, tr(Msg::LightScope));
                radios(self, b, &mut y, &[tr(Msg::Off), tr(Msg::ScopeRed), tr(Msg::ScopeVisible), tr(Msg::ScopeBlue), tr(Msg::ScopeGreen), "IR", tr(Msg::ScopeClear)], sc as usize, &|v| Choice::ScopeSet(v as u8));
            }
        }
        // The last card closed; the page's height to a unit under it.
        split(b, &mut y);
        self.page_h[p] = y - uu(2, 1) - y0;
    }

    /// A slider's track on a page centred on x = `cx`: its ends. Three quarters of the screen's width at the circle's arrived size, growing and shrinking with it through a flight, and not with the UI scale: the scale's own slider keeps its ends under the finger while the page grows round it.
    fn track(&self, cx: i64) -> (i64, i64) {
        let (_, _, r, _) = self.page_frame();
        let (_, _, ar) = self.arrived();
        let half = self.w * r / ar * 3 >> 3;
        (cx - half, cx + half)
    }
    /// Where a slider's value puts its knob (0 to 1): a typed setting's by its kind (brightness's stops dimmest on the left), the scale from a half on the left to twice on the right (the pinch's or the drag's while one goes on).
    fn slider_rest(&self, what: Choice) -> f64 {
        match what {
            Choice::Scale => (self.scale_live.unwrap_or(ferros_sys::ui_scale() as f32) as f64 + 64.) / 128.,
            Choice::TestLevel => devtest::level_place(self.tests.level),
            Choice::BuzzWave => devtest::wave_place(self.tests.wave),
            Choice::Typed(i) => {
                let s = typed::ALL[i as usize];
                s.place(s.now())
            }
            Choice::ChargeCap => charge::place(charge::now_mv()),
            Choice::ClassLevel(c) => sound::place(sound::knobs().down[c as usize]),
            // WHY `get`: the place is the last draw's list, and a list taken since may be shorter (the kernel's document stored from the bridge).
            Choice::KistLevel(i) => self.sound_nodes.get(i as usize).map_or(1., |n| sound::place(n.down)),
            _ => 0.,
        }
    }
    /// Where a slider's knob is drawn now: under the finger dragging it, else at its value, off it by its spring's offset once let go between two values.
    fn slider_t(&self, what: Choice, cx: i64) -> f64 {
        if let Some((c, t)) = self.slide {
            if c == what {
                return t;
            }
        }
        let rest = self.slider_rest(what);
        match self.knob {
            Some((c, x0, v0, n)) if c == what => {
                let (a, b) = self.track(cx);
                rest + spring(x0, v0, n).0 / (b - a) as f64
            }
            _ => rest,
        }
    }
    /// A slider set from the finger at x (a drag across it, or a tap): the knob there, and the value written as it changes. A typed setting (brightness's 32nds of a stop among them) is written live thru the Settings capability each time its value changes; the scale follows the finger live (`scale_live`) and is kept when the finger lifts, as the pinch's is (every process lays itself out again on a scale change, so once, not every frame).
    fn slide_to(&mut self, what: Choice, x: i64) {
        let (a, b) = self.track(self.w / 2);
        let u = (x - a) as f64 / (b - a) as f64;
        // WHY the bounds: the finger runs past either end of the track, and the knob stays at the end it passed.
        // The charge cap's slider leans onto its ends with no clamp (the owner's C¹ rule for it, charge.rs `of_finger`); the others still clamp.
        let t = if what == Choice::ChargeCap { charge::of_finger(u) } else { u.clamp(0., 1.) };
        self.slide = Some((what, t));
        self.knob = None;
        match what {
            Choice::Scale => self.scale_live = Some((t * 128. - 64.) as f32),
            // The tests' sliders: their value in this map only, never stored (devtest.rs). A tone held while the level moves takes it at its next press.
            Choice::TestLevel => self.tests.level = devtest::level_of(t),
            Choice::BuzzWave => self.tests.wave = devtest::wave_of(t),
            // A typed setting: its byte applied live as it changes (`set_pref_live`), kept at the lift (`slide_done`; owner, 2026-11-08, of brightness: written into the vault at every 32nd of a stop, a commit under the kernel lock each, the settings ran at 20 fps). A kernel from before refuses the live call: then kept at once. The torch's: its level asked of it while it is lit (dark, the level waits for the next light), the rest read again by it (`torch_apply`, only while lit).
            // A class's level (2026-11-29, sound.rs): in effect as it changes, kept at the lift (`typed_kept`).
            Choice::ClassLevel(c) => {
                let d = sound::down_at(t);
                if d != sound::knobs().down[c as usize] {
                    ferros_sys::control_live(cap(self.grants, S_SETTINGS), ferros_sys::control::SOUND, ferros_sys::control::SOUND_DOWN + c as u64, d as u64);
                }
            }
            // A kist's dial: the kernel's node set live and the audio service told for the streams it plays (the worker), kept at the lift.
            // WHY `get_mut`: as `slider_rest`'s.
            Choice::KistLevel(i) => {
                let d = sound::down_at(t);
                if let Some(n) = self.sound_nodes.get_mut(i as usize).filter(|n| n.down != d) {
                    n.down = d;
                    ferros_sys::sound::set_live(cap(self.grants, S_SETTINGS), n);
                    sound::push();
                }
            }
            Choice::Typed(i) => {
                let s = typed::ALL[i as usize];
                let v = s.value(t);
                if v != ferros_sys::pref(s.pref) {
                    if ferros_sys::set_pref_live(cap(self.grants, S_SETTINGS), s.pref, v) == ferros_sys::ERR {
                        ferros_sys::set_pref(cap(self.grants, S_SETTINGS), s.pref, v);
                    }
                    if i as usize == typed::TORCH_LEVEL {
                        if quick::torch_now().is_some_and(|l| l > 0) {
                            quick::torch_ask(Some(v));
                        }
                    } else if typed::TORCH.contains(&(i as usize)) {
                        quick::torch_apply();
                    }
                }
            }
            _ => {}
        }
    }
    /// The finger left a slider: its knob goes from where the finger left it to its value's place on the spring, stepped in display frames.
    fn slide_done(&mut self) {
        let Some((what, t)) = self.slide.take() else { return };
        self.typed_kept(what);
        if what == Choice::ChargeCap {
            self.charge_keep(t);
        }
        let rest = match what {
            // The scale is kept rounded to its 64ths (the lift writes it).
            Choice::Scale => (libm::round(t * 128. - 64.) + 64.) / 128.,
            _ => self.slider_rest(what),
        };
        let (a, b) = self.track(self.w / 2);
        let off = (t - rest) * (b - a) as f64;
        self.knob = if off.abs() >= 0.5 { Some((what, off, 0., 0)) } else { None };
    }
    /// A zone choice made on the clock page (automatic, and the id by hand; empty: none, a fixed offset): the identity's while this device follows it, thru its identity service (payloads/fgtw op 22: into the person's space, then to every device that follows it, this one first); else this device's own, straight to the kernel. What did not take is said on the page.
    fn zone_choose(&mut self, auto: bool, id: &[u8]) {
        let Some(st) = ferros_sys::zone::state() else { return };
        if st.follow {
            let mut m = Vec::with_capacity(2 + id.len());
            m.push(22);
            m.push(auto as u8);
            m.extend_from_slice(id);
            choice_ask(&m);
        } else if !ferros_sys::zone::set_device(cap(self.grants, S_SETTINGS), auto, id) {
            self.zone_note = Some(Msg::KernelDidNotTake);
        }
    }

    /// A language chosen on the language page: the identity's while this device follows it, thru its identity service (payloads/fgtw op 23: into the person's space, then to every device that follows it, this one first); else this device's own, straight to the kernel (SYS_LANG op 0). What did not take is said on the page, as the zone's is.
    fn lang_choose(&mut self, l: Lang) {
        if ferros_sys::lang::follows() {
            let iso = l.iso();
            let m = [23, iso[0], iso[1], iso[2]];
            choice_ask(&m);
        } else if !ferros_sys::lang::set_device(cap(self.grants, S_SETTINGS), Some(l.iso())) {
            self.zone_note = Some(Msg::KernelDidNotTake);
        }
    }

    /// A number base chosen on the units page: the identity's while this device follows it, thru its identity service (payloads/fgtw op 35: into the person's space, then to every device that follows it, this one first); else this device's own, straight to the kernel (SYS_BASE op 0). A kernel from before SYS_BASE takes it as preference 0, as it always did. What did not take is said on the page, as the language's is.
    fn base_choose(&mut self, code: u8) {
        match ferros_sys::base::state() {
            Some(st) if st.follows => {
                choice_ask(&[35, code]);
            }
            Some(_) => {
                if !ferros_sys::base::set_device(cap(self.grants, S_SETTINGS), code) {
                    self.zone_note = Some(Msg::KernelDidNotTake);
                }
            }
            None => {
                ferros_sys::set_pref(cap(self.grants, S_SETTINGS), ferros_sys::PREF_BASE, code);
            }
        }
    }

    /// The charge cap as its slider left it (`t`, the knob's place): asked of the kernel, which checks it, keeps it in the vault and writes the charger's CV at once; nothing asked when it is the cap already.
    /// Under its "require attest" guard the cap is asked for by an approve on the attest screen instead (the kernel sets it at that unlock), and the knob goes back to the cap in effect.
    fn charge_keep(&self, t: f64) {
        let mv = charge::mv_at(t);
        if mv == charge::now_mv() {
            return;
        }
        if self.guard_on(ahau_core::approve::guard::CHARGE_CAP) {
            self.approve_ask(ahau_core::approve::CHARGE_CAP, mv);
        } else if !charge::set(cap(self.grants, S_SETTINGS), mv) {
            console(self.grants, b"map: the kernel did not take the charge cap\n");
        }
    }

    /// Ask the kernel for an approve on the attest screen (owner, 2026-11-24; ahau_core::approve; docs/AUTH.md "Approve on the attest screen"): it keeps the request and puts the attest screen up over everything, showing what is asked, with nothing locked (owner, 2026-12-08: "So back button needs to actually go back, not drop the user at the attest screen if they decide not to approve a change."; Back there, or the approve, leaves the person on this page as they were); the handle typed there applies exactly it. A request the kernel does not take is said on the console.
    /// The fleet's other members as the Security page shows them (fgtw::security::Other), from the Fleet page's copy (fgtw op 6): the map holds the first 8 bytes of each key, which is all a revoke's approve names (seven of them, ahau_core::approve::device_arg); the rest are zero.
    fn sec_others(&self) -> ([fgtw::security::Other; 16], usize) {
        let mut o = [fgtw::security::Other { key: [0; 32], revoked: false }; 16];
        let mut n = 0;
        for i in 0..self.fleet.n {
            if self.fleet.me[i] {
                continue;
            }
            o[n].key[..8].copy_from_slice(&self.fleet.keys[i]);
            o[n].revoked = self.fleet.revoked[i];
            n += 1;
        }
        (o, n)
    }

    /// What the page knows: a person is present (the map runs only then), a member (fgtw state 2 or 3), holding the fleet key, leaving (state 8, or a departure just sent).
    fn sec_facts<'a>(&self, others: &'a [fgtw::security::Other]) -> fgtw::security::Facts<'a> {
        let f = &self.fleet;
        fgtw::security::Facts { present: true, member: matches!(f.state, Some(2 | 3)), fleet_key: f.holds_key, leaving: f.state == Some(8) || f.sent, others }
    }

    /// The identity service's line (op 41) as fgtw::security's status, with the name of the device it names.
    fn sec_status(&self) -> Option<(fgtw::security::Status, Line)> {
        let (phase, kind, dev) = self.fleet.sec;
        let phase = match phase {
            2 => fgtw::security::Phase::Running,
            3 => fgtw::security::Phase::Done,
            4 => fgtw::security::Phase::Failed,
            _ => return None,
        };
        let mut key = [0u8; 32];
        key[..8].copy_from_slice(&dev);
        let act = match kind {
            ahau_core::approve::REVOKE => fgtw::security::Act::Revoke(key),
            ahau_core::approve::REINSTATE => fgtw::security::Act::Reinstate(key),
            ahau_core::approve::SHRED => fgtw::security::Act::Shred,
            _ => return None,
        };
        let mut name = Line::new();
        if let Some(i) = (0..self.fleet.n).find(|&i| self.fleet.keys[i] == dev) {
            name.s(core::str::from_utf8(&self.fleet.names[i][..self.fleet.names_n[i] as usize]).unwrap_or(""));
        }
        if name.as_str().is_empty() {
            let _ = write!(name, "{}", fleet(FleetMsg::ADevice).as_str());
        }
        Some((fgtw::security::Status { act, phase }, name))
    }

    /// A press on the Security page, through fgtw::security's page (the same one Photon's draws): a lock at once, an identity act as the approve on the attest screen (which comes up over this page with nothing locked, since 2026-12-08; the handle typed there applies exactly this act, and Back there leaves the page as it was). The kernel holds the approve and the identity service carries out the act, so the page's own state keeps no act asked (the line comes back from op 41).
    fn sec_press(&mut self, c: Choice) {
        let (others, n) = self.sec_others();
        let rows = fgtw::security::rows(&self.sec_facts(&others[..n]));
        let key = |i: u8| {
            let mut k = [0u8; 32];
            k[..8].copy_from_slice(&self.fleet.keys[i as usize]);
            k
        };
        let act = match c {
            Choice::SecLock => fgtw::security::Act::Lock,
            Choice::SecRevoke(i) => fgtw::security::Act::Revoke(key(i)),
            Choice::SecReinstate(i) => fgtw::security::Act::Reinstate(key(i)),
            Choice::SecShred => fgtw::security::Act::Shred,
            _ => fgtw::security::Act::Unbind,
        };
        let mut page = fgtw::security::Page::new();
        match page.press(&rows, act) {
            fgtw::security::Do::Carry(fgtw::security::Act::Lock) => {
                if !ferros_sys::approve::lock(cap(self.grants, S_SETTINGS)) {
                    console(self.grants, b"map: the kernel did not lock (nobody present, or a kernel before 2026-11-24)\n");
                }
            }
            fgtw::security::Do::Confirm(a) => match a {
                fgtw::security::Act::Revoke(k) => self.approve_ask(ahau_core::approve::REVOKE, ahau_core::approve::device_arg(&k)),
                fgtw::security::Act::Reinstate(k) => self.approve_ask(ahau_core::approve::REINSTATE, ahau_core::approve::device_arg(&k)),
                fgtw::security::Act::Shred => self.approve_ask(ahau_core::approve::SHRED, 0),
                fgtw::security::Act::Unbind => self.approve_ask(ahau_core::approve::REMOVE_DEVICE, 0),
                _ => {}
            },
            _ => {}
        }
    }

    fn approve_ask(&self, kind: u8, arg: u64) {
        let Some(r) = ahau_core::approve::Request::new(kind, arg) else { return };
        if !ferros_sys::approve::ask(cap(self.grants, S_SETTINGS), r.word()) {
            console(self.grants, b"map: the kernel did not take the approve (nobody present, the device not bound, or one asked already)\n");
        }
    }

    /// Whether guard `g` is on (the kernel's word, read as it is needed).
    fn guard_on(&self, g: u8) -> bool {
        ferros_sys::approve::guards(cap(self.grants, S_SETTINGS)).is_some_and(|b| ahau_core::approve::guard::on(b, g))
    }

    /// Developer mode on: Developer is a page from now on, kept in the vault, and said to the stower at once (auto-stow, docs/KISTS.md "Stowing"); one not serving yet hears it from the watcher.
    fn developer_on(&mut self) {
        self.dev = true;
        if !ferros_kept::map::developer(true, ferros_sys::eagle_now()).is_some_and(|doc| ferros_sys::store_set(cap(self.grants, S_STORE), b"dev", &doc)) {
            console(self.grants, b"map: the vault did not take Developer\n");
        }
        stower::DEVELOPER.store(true, core::sync::atomic::Ordering::Release);
        let _ = stower::tell_developer(self.grants);
    }

    /// Whether this device follows a kist's development builds (docs/KISTS.md "The development channel"): its card's switch, which holds only while Developer mode is on (a development build, or the twelve taps).
    fn follows(&self, k: &ferros_kist::Kist) -> bool {
        (DEV || self.dev) && self.follow.contains(&k.thing())
    }

    /// The directory's row to offer as a stowed kist's update, as this device follows it (stower.rs `update_for`).
    fn update_for(&self, k: &ferros_kist::Kist) -> Option<usize> {
        stower::update_for(&self.stower.dir, k, self.follows(k))
    }

    /// The kists followed, from the vault's `map.follow` (ferros_kept::map `read_follow`), read whole whatever its length: none when absent, and none (said on the console) when it is no document this build reads.
    fn read_follow(&self) -> Vec<ferros_thing::Ht> {
        let c = cap(self.grants, S_STORE);
        let mut b = alloc::vec![0u8; 1 << 8];
        let n = ferros_sys::store_read_at(c, ferros_kept::map::FOLLOW_KEY, 0, &mut b);
        if n == ferros_sys::NOTHING || n == ferros_sys::ERR {
            return Vec::new();
        }
        // WHY: the vault says the whole length and copies at most the buffer; a longer value is read again whole.
        if n as usize > b.len() {
            b = alloc::vec![0u8; n as usize];
            if ferros_sys::store_read_at(c, ferros_kept::map::FOLLOW_KEY, 0, &mut b) != n {
                return Vec::new();
            }
        }
        b.truncate(n as usize);
        ferros_kept::map::read_follow(&b).unwrap_or_else(|| {
            console(self.grants, b"map: map.follow is no document this build reads: no kist's development builds followed\n");
            Vec::new()
        })
    }
    /// A typed setting as its slider left it, kept in the vault (the drag applied it live); anything else, nothing.
    fn typed_kept(&self, what: Choice) {
        let settings = cap(self.grants, S_SETTINGS);
        match what {
            Choice::Typed(i) => {
                let p = typed::ALL[i as usize].pref;
                ferros_sys::set_pref(settings, p, ferros_sys::pref(p));
                follow_tell_pref(p, ferros_sys::pref(p));
            }
            // The sound's sliders (2026-11-29): what the drag left in effect, kept.
            Choice::ClassLevel(c) => {
                let d = sound::knobs().down[c as usize] as u64;
                ferros_sys::control(settings, ferros_sys::control::SOUND, ferros_sys::control::SOUND_DOWN + c as u64, d);
                follow_tell(ahau_core::follow::SOUND_DOWN + c, d);
            }
            Choice::KistLevel(i) => {
                // WHY `get`: as `slider_rest`'s.
                if let Some(n) = self.sound_nodes.get(i as usize) {
                    ferros_sys::sound::set(settings, n);
                    follow_tell_kist(n);
                }
            }
            _ => {}
        }
    }
    /// The settings' row under a panel point, as the last frame laid them out.
    fn row_at(&self, sx: i64, sy: i64) -> Option<Choice> {
        self.rows.iter().find(|r| sx >= r.0 && sx < r.1 && sy >= r.2 && sy < r.3).map(|r| r.4)
    }

    fn push_row(&mut self, x0: i64, x1: i64, top: i64, bottom: i64, what: Choice) {
        self.rows.push((x0, x1, top, bottom, what));
    }

    /// One pass of the fingers on the open settings (docs/SHELL.md "Fingers and the content"; owner, 2026-12-12: "Should always track the release, not jump when you raise a finger."), every pass from the landing on: the fingers of `set` at `cur`, at `prev` the pass before, `moved` once one has gone past the slop, and `span` the shown frames since the pass before.
    /// The page follows the fingers from a reference taken again whenever one lands or lifts (gesture.rs `Hold::pass`, the page as `Content` below), so a finger landing or lifting moves nothing; the centroid's travel this pass is kept for the speed at the lift.
    /// Until 2026-12-12 the page was set from one finger's travel since that finger landed, with one finger down only: a second finger lifted left the page measured from where the other had landed, a step of all that finger had moved meanwhile.
    fn page_fingers(&mut self, prev: &[gesture::Spot; gesture::SLOTS], cur: &[gesture::Spot; gesture::SLOTS], set: u16, moved: bool, ticks: u64) {
        self.dragging = moved;
        let was = self.drift;
        let mut hold = self.hold;
        hold.pass(self, prev, cur, set);
        self.hold = hold;
        self.speed.push(self.drift.0 - was.0, self.drift.1 - was.1, ticks);
    }

    /// One frame of the strip on its way to its page (`page_dx` to 0; `release_settings` picked the page). The page is a detent and the strip a mass on a critically damped spring to it (`spring`; owner, 2026-11-06: "it's clunky ... just needs some ease"), from the offset and the speed it started with, t in display frames. One curve for every case and smooth in every derivative: it leaves at the finger's speed (from rest, easing in), slides into the page with every derivative going to 0, and momentum heading away coasts out and comes back on the same curve; a flick that would pass the page swings past it once, a little, as a detent does. ω is the halving's rate, ln 2 a frame. Computed from the closed form at each frame count, so a missed frame skips a sample, never the motion. A strip left off its page with no spring (a title tapped, a snap caught and let go) starts one from rest.
    fn step_strip(&mut self) {
        let (x0, v0, t, w) = match self.spring {
            Some(s) => s,
            None if self.page_dx != 0 => (self.page_dx as f64, 0., 0, SPRING * frame()),
            None => return,
        };
        let t = t + 1;
        let (x, v) = spring_at(x0, v0, t, w);
        // At rest on the page once both the offset and the speed are under half a pixel: nothing more would show.
        if x.abs() < 0.5 && v.abs() < 0.5 {
            self.page_dx = 0;
            self.spring = None;
        } else {
            self.page_dx = libm::round(x) as i64;
            self.spring = Some((x0, v0, t, w));
        }
    }

    /// The last finger lifted from a drag on the settings. Up and down, the page goes on at the speed it had under the fingers (`speed`: their travel over the loop's last passes, a shown frame; until 2026-12-12 the largest of the last three passes' movements, owner, 2026-11-05, taken as a frame's whatever the pass took), losing a pixel a frame.
    /// Across, the same momentum decides the page (owner, 2026-11-06: a quick swipe from 0 to 49 % must roll on to the next page; "strict first principles physics"). Losing a pixel a frame, speed v goes v + (v − 1) + … + 1 = v(v + 1)/2 pixels before it rests, v in the frames the motions were tuned in (`frame`; until 2026-12-12 in panel frames, a quarter of the reach on a 120 Hz panel); the page is the one nearest that resting point. `page` moves there now and `page_dx` becomes the strip's offset from it; the spring (`step_strip`) takes it there, starting at the fingers' speed.
    fn release_settings(&mut self) {
        let (vx, vy) = self.speed.get(frame_ticks());
        if self.swipe == 1 {
            let m = vx.abs() / frame();
            let rest = self.page_dx as f64 + libm::copysign(m * (m + 1.) / 2., vx);
            // The page nearest the resting point, k pages back (positive `page_dx` brings the page before in), and never more than one: left, right or this one (owner, 2026-11-08: "clamp it to one page, no doubles, otherwise it starts to get weird"; a hard fling reached several).
            let k = if rest.abs() >= (self.w / 2) as f64 { libm::copysign(1., rest) as i64 } else { 0 };
            if k != 0 {
                self.page = self.wrap(self.page as isize - k as isize);
                self.page_dx -= k * self.w;
                self.scroll = 0;
            }
            // The spring's rate: the halving's, or, when the strip is already heading for its page faster than that rate would bring it (v0 toward the page above w·|x0|), the rate at which it arrives exactly at the finger's speed: x(t) = (x0 + (v0 + w·x0)·t)·e^(−w·t) crosses the page only where v0 + w·x0 has the opposite sign to x0, so w = −v0/x0 makes the approach a plain decay, never past the page, its speed at release the finger's (owner, 2026-11-08: "it could overshoot when you combine the two and settle").
            let (x0, v0) = (self.page_dx as f64, vx);
            let w = if x0 * v0 < 0. { (SPRING * frame()).max(-v0 / x0) } else { SPRING * frame() };
            self.spring = if self.page_dx != 0 || vx != 0. { Some((x0, v0, 0, w)) } else { None };
        }
        if self.swipe == 2 {
            self.fling = -vy;
        }
        if self.swipe == 3 {
            self.slide_done();
        }
        self.swipe = 0;
        self.settling = self.page_dx != 0 || self.fling != 0. || self.spring.is_some() || self.knob.is_some();
    }

    /// The trail said and emptied (`trail_at`): a line of how many frames and the gaps between them, then a line a frame, its microseconds since the frame before and every circle's centre in panel pixels, in the deck's order.
    fn trail_say(&mut self) {
        let n = self.trail_n;
        let us = |a: u64, b: u64| b.wrapping_sub(a) * 1_000_000 / ferros_sys::freq();
        if self.trail_at.len() >= 2 && n > 0 {
            let (first, last) = (self.trail_at[0], self.trail_at[self.trail_at.len() - 1]);
            let (mut short, mut long) = (u64::MAX, 0u64);
            for (k, w) in self.trail_at.windows(2).enumerate() {
                // A frame alike to the one before it ends a still run, however long: its gap is no frame's.
                if self.trail_xy[k * n..(k + 1) * n] == self.trail_xy[(k + 1) * n..(k + 2) * n] {
                    continue;
                }
                let g = us(w[0], w[1]);
                if g < short {
                    short = g;
                }
                if g > long {
                    long = g;
                }
            }
            let mut l = alloc::string::String::new();
            let _ = write!(l, "map: trail: {} frames of {} circles in {} us, the gaps between them {} us shortest and {} longest (a still run kept as its two ends, its gap left out)\n", self.trail_at.len(), n, us(first, last), if short == u64::MAX { 0 } else { short }, long);
            console(self.grants, l.as_bytes());
            l.clear();
            let take = |a: &core::sync::atomic::AtomicU64| a.swap(0, core::sync::atomic::Ordering::Relaxed);
            let (calls, moves, push, draws) = (take(&MOVE_CALLS), take(&MOVE_TICKS), take(&PUSH_TICKS), take(&DRAW_TICKS));
            let _ = write!(l, "map: trail: of that, {} us in {} calls telling the display a circle moved, {} us in thrown circles' steps (their calls among them), {} us in the deck's draws after the lift\n", us(0, moves), calls, us(0, push), us(0, draws));
            console(self.grants, l.as_bytes());
            l.clear();
            let _ = write!(l, "map: trail: {} of those calls waited a 1024th of a second or more, {} us together, the longest {} us\n", take(&SLOW_CALLS), us(0, take(&SLOW_TICKS)), us(0, take(&SLOW_MOST)));
            console(self.grants, l.as_bytes());
            for (k, row) in self.trail_xy.chunks_exact(n).enumerate() {
                l.clear();
                let _ = write!(l, "map: trail {} +{}:", k, if k == 0 { 0 } else { us(self.trail_at[k - 1], self.trail_at[k]) });
                for &(x, y) in row {
                    let _ = write!(l, " {:.1},{:.1}", x, y);
                }
                l.push('\n');
                console(self.grants, l.as_bytes());
            }
        }
        self.trail_at.clear();
        self.trail_xy.clear();
    }

    /// The plane moved as the points on it moved since the last pass (`ps` to `cs`, panel pixels, the same point at the same place in both; fingers down and fingers that lifted and go on, alike): one point, the plane follows it; two or more, their best-fit move, zoom and turn (gesture.rs `fit`) about their centroid, so what is under the fingers stays under them.
    /// Whether the plane was moved: not while several points stand within eight pixels of each other, where their spread says nothing of a zoom or a turn.
    fn plane_follow(&mut self, ps: &[(i64, i64)], cs: &[(i64, i64)]) -> bool {
        let (w, h) = (self.w, self.h);
        if ps.len() == 1 {
            let (dx, dy) = self.cam.delta(cs[0].0 - ps[0].0, cs[0].1 - ps[0].1);
            self.cam.x -= dx;
            self.cam.y -= dy;
            self.keep_on_screen();
            return true;
        }
        let f = gesture::fit(ps, cs);
        if f.d0 <= 8 * 16 || f.d1 <= 8 * 16 {
            return false;
        }
        // WHY the floor of 1 under the turn's length: it divides, and offsets that cancel in the sums (three fingers turned against each other) leave it 0.
        // PROOF: without it that pass divides by 0 and the map panics under the person's fingers.
        let (dot, cross, ab) = (f.dot, f.cross, f.len.max(1));
        let ((m0x, m0y), (m1x, m1y)) = (f.from, f.to);
        let (wx, wy) = self.cam.world(w, h, m0x, m0y);
        let (lo, hi) = self.zoom_limits();
        self.cam.z = (self.cam.z * f.d1 / f.d0).clamp(lo, hi);
        // The twist of the points about their centroid, as (cos, sin) = (dot, cross) / their length, composed onto the camera's own turn and brought back to unit length.
        let (c, s) = ((self.cam.c * dot - self.cam.s * cross) / ab, (self.cam.s * dot + self.cam.c * cross) / ab);
        let len = isqrt(c * c + s * s).max(1);
        self.cam.c = c * ONE / len;
        self.cam.s = s * ONE / len;
        let (dx, dy) = self.cam.delta(m1x - w / 2, m1y - h / 2);
        self.cam.x = wx - dx;
        self.cam.y = wy - dy;
        self.keep_on_screen();
        true
    }

    /// One display frame of the motion after a finger lifted or a tap (owner, 2026-11-05: frame-counted): the camera's flight (`step_cam`), the settings' strip on its spring (`step_strip`), and the flings — a page's scroll and the plane's pan — carried by their speed under `coast`'s friction, whole pixels moved and the fraction kept for the next frame. Returns whether anything is still moving.
    fn step(&mut self) -> bool {
        self.step_strip();
        // A slider's knob let go between two values: to its value's place on the same spring as the strip, at rest once both its offset and its speed are under half a pixel.
        if let Some((c, x0, v0, t)) = self.knob {
            let (x, v) = spring(x0, v0, t + 1);
            self.knob = if x.abs() < 0.5 && v.abs() < 0.5 { None } else { Some((c, x0, v0, t + 1)) };
        }
        if self.fling != 0. {
            let max = self.vscroll_max();
            let (d, v) = coast(self.fling);
            self.fling_res += d;
            let whole = libm::trunc(self.fling_res);
            self.fling_res -= whole;
            let mut s = self.vscroll() + whole as i64;
            self.fling = v;
            // WHY: the page's (or the list's) ends stop the fling; past them there is nothing to show.
            if s < 0 || s > max {
                s = s.clamp(0, max);
                self.fling = 0.;
            }
            self.set_vscroll(s);
        }
        // The fingers that lifted, with none down: each loses the fling's friction to rest, and the plane follows them all as it followed the fingers; one that has stopped stays as the others' still point until the last has.
        if !self.touching && self.ghosts.iter().any(Option::is_some) {
            let (mut ps, mut cs) = ([(0i64, 0i64); gesture::SLOTS], [(0i64, 0i64); gesture::SLOTS]);
            let (mut n, mut going) = (0usize, false);
            for g in self.ghosts.iter_mut().flatten() {
                ps[n] = (libm::floor(g.x) as i64, libm::floor(g.y) as i64);
                going |= g.step(0., 0., 1., frame() * frame());
                cs[n] = (libm::floor(g.x) as i64, libm::floor(g.y) as i64);
                n += 1;
            }
            self.plane_follow(&ps[..n], &cs[..n]);
            if !going {
                self.ghosts = [None; gesture::SLOTS];
            }
        }
        // Circles thrown: each loses the fling's friction, the same pixels a frame each frame on the glass whatever its size, and moves at what is left; then those that meet are set apart and trade momentum by their sizes (gesture.rs `knock`).
        // No edge stops one (owner, 2026-12-23, as a drag's): it goes as far as its speed takes it, and the pack brings the deck back into the screen. A deck rebuilt meanwhile with another count of circles ends the throw.
        if !self.thrown.is_empty() && !self.touching {
            let mut v = core::mem::take(&mut self.thrown);
            let n = self.deck.n();
            if v.len() == n {
                let t = ferros_sys::now();
                // World units ×256 to a pixel under this camera (`Cam::delta`).
                let k = libm::sqrt((self.cam.c * self.cam.c + self.cam.s * self.cam.s) as f64) * 1024. / self.cam.z as f64;
                let cut = frame() * frame() * k;
                let mut moved = alloc::vec![false; n];
                for i in 0..n {
                    let m = libm::sqrt(v[i].0 * v[i].0 + v[i].1 * v[i].1);
                    // WHY: friction ends at rest; past it the circle would be pushed backward and never settle (as `Ghost::step`).
                    v[i] = if m > cut { (v[i].0 * (m - cut) / m, v[i].1 * (m - cut) / m) } else { (0., 0.) };
                    let (dx, dy) = (floor_i64(v[i].0), floor_i64(v[i].1));
                    if v[i] == (0., 0.) {
                        continue;
                    }
                    self.deck.circles[i].at.x += dx;
                    self.deck.circles[i].at.y += dy;
                    moved[i] = true;
                }
                let mut p: Vec<(f64, f64)> = self.deck.circles.iter().map(|c| (c.at.x as f64, c.at.y as f64)).collect();
                let r: Vec<f64> = self.deck.circles.iter().map(|c| (c.r << 8) as f64).collect();
                let mut hit = alloc::vec![false; n];
                // The air between two rims is the push's own, four world units.
                gesture::knock(&mut p, &mut v, &r, (4 << 8) as f64, &mut hit);
                for i in 0..n {
                    if hit[i] {
                        self.deck.circles[i].at.x = floor_i64(p[i].0);
                        self.deck.circles[i].at.y = floor_i64(p[i].1);
                    }
                    if hit[i] || moved[i] {
                        self.deck.circles[i].arranged = true;
                        self.send_move(i);
                    }
                }
                PUSH_TICKS.fetch_add(ferros_sys::now().wrapping_sub(t), core::sync::atomic::Ordering::Relaxed);
                if v.iter().any(|w| *w != (0., 0.)) {
                    self.thrown = v;
                }
            }
        }
        let flying = self.step_cam();
        let travelling = self.step_travel();
        // The WiFi network's view on its way up above the keyboard, or back down (wifi.rs).
        let lifting = self.wifi.lift_step();
        self.page_dx != 0 || self.fling != 0. || self.spring.is_some() || self.ghosts.iter().any(Option::is_some) || !self.thrown.is_empty() || self.knob.is_some() || flying || travelling || lifting
    }

    /// A screenshot (owner, 2026-11-18: "screenshot is the two finger slide"; WINDOWS.md "Screenshot"): the display takes the screen as it is and keeps it as the offer, the clipboard's one held item (display op 84, the system's alone). Acknowledged on the glass at once: both helm buttons lit full while the fingers stay, and faded by the display from the lift (`helm_draw` halves the light each pass), no timer. Said on the console.
    fn shot(&mut self) {
        let mut r = [0u8; 4];
        let taken = call(self.display, &[84], &mut r) >= 1 && r[0] == 0;
        if taken {
            self.helm_light(8, 1.0);
            self.helm_light(9, 1.0);
        }
        console(self.grants, if taken { b"map: screenshot asked (the helm's two-finger slide)\n" } else { b"map: screenshot refused by the display\n" });
    }

    /// The display's hit map in every fourth frame switched (display op 58, toggle), from the Developer page's switch (alone since 2026-11-18, when the two-finger slide became the screenshot): the display's answer kept for the switch, and said on the console.
    fn hit_view_toggle(&mut self) {
        let mut r = [0u8; 4];
        if call(self.display, &[58, 2], &mut r) >= 2 && r[0] == 0 {
            self.hit_view = r[1] == 1;
            console(self.grants, if self.hit_view { b"map: hit map on (every fourth frame)\n" } else { b"map: hit map off\n" });
        }
    }

    /// The display's fade view switched (display op 101, toggle), from the Developer page's switch: the display's answer kept for the switch, and said on the console.
    fn fade_view_toggle(&mut self) {
        let mut r = [0u8; 4];
        if call(self.display, &[101, 2], &mut r) >= 2 && r[0] == 0 {
            self.fade_view = r[1] == 1;
            console(self.grants, if self.fade_view { b"map: fade view on (what is not drawn again darkens)\n" } else { b"map: fade view off\n" });
        }
    }

    /// The display's frame counter switched (display op 72, toggle), from the Developer page's checkbox: the display's answer kept for the checkbox, and said on the console.
    fn frames_toggle(&mut self) {
        let mut r = [0u8; 4];
        if call(self.display, &[72, 2], &mut r) >= 2 && r[0] == 0 {
            self.frames_on = r[1] == 1;
            console(self.grants, if self.frames_on { b"map: frame counter on (the USB circle)\n" } else { b"map: frame counter off\n" });
        }
    }

    /// One of the panel's channels switched (display op 63; development builds), from the Developer page's checkboxes: `c` 0 red, 1 green, 2 blue; the display's answer kept for the checkboxes.
    fn channel_toggle(&mut self, c: u8) {
        let mut r = [0u8; 4];
        if call(self.display, &[63, self.channels ^ 1 << c], &mut r) >= 2 && r[0] == 0 {
            self.channels = r[1];
        }
    }

    /// The release look until a reboot (display op 64; development builds), from the Developer page's row: one way, so the row stays checked and takes no more taps.
    fn release_look(&mut self) {
        let mut r = [0u8; 4];
        if call(self.display, &[64, 1], &mut r) >= 2 && r[0] == 0 && r[1] == 1 {
            LOOK.store(false, Ordering::Relaxed);
            console(self.grants, b"map: the release look until a reboot\n");
        }
    }

    /// A helm button's light (display op 54): `corner` 8 deck or 9 back, `level` 0 to 1.
    fn helm_light(&self, corner: u8, level: f32) {
        let q = ((level * 65535.0) as u16).to_le_bytes();
        let mut r = [0u8; 4];
        let _ = call(self.display, &[54, corner, q[0], q[1]], &mut r);
    }

    /// The back corner, one level at a time (owner, 2026-11-09: "pressing back ... should stop me trying to leave and go to the regular fleet page, then back again goes to the list of all the categories, then back again should go to the home screen"): on the Fleet page a departure under way is given up (fgtw op 20), the remove row's armed confirm disarmed, an add flow closed; then a settings page goes to the page picker; then the picker, or a kist's page, closes to every circle. What it did, for the console.
    fn back_step(&mut self) -> &'static str {
        if self.view == View::Open(0) && PAGES[self.page] == "fleet" {
            let svc = cap(self.grants, S_FGTW);
            if self.fleet.state == Some(8) {
                let mut r = [0u8; 4];
                let _ = ferros_sys::call_live(svc, &[20], &mut r);
                self.fleet.confirm = false;
                self.fleet.leave_result = None;
                self.fleet.sent = false;
                self.draw();
                return "map: back: the departure given up";
            }
            if self.fleet.confirm {
                self.fleet.confirm = false;
                self.draw();
                return "map: back: the remove row disarmed";
            }
            // Held closed for the visit; the main loop tells fgtw (`FLEET_PAGE`).
            if self.fleet.add != 0 && !self.fleet_hold {
                self.fleet_hold = true;
                self.draw();
                return "map: back: the add flow closed";
            }
        }
        // The WiFi page's passphrase field with focus (wifi.rs): Back's first tap leaves the field, the system keyboard going down and what was typed zeroed; the next is the view's.
        if self.wifi.focused() {
            self.wifi.back(self.display);
            self.draw();
            return "map: back: the WiFi passphrase field left, the keyboard down";
        }
        // The WiFi page's view of one network (wifi.rs): back to its lists, as the view's own Back.
        if self.view == View::Open(0) && !self.picker && PAGES[self.page] == "WiFi" && self.wifi_detail() {
            self.wifi_tap(wifi::Act::Back);
            self.draw();
            return "map: back: the WiFi network's view closed";
        }
        // The Deck page's levels, innermost first, as the WiFi page's: the unstow sheet back to the card it stands over, then a kist's card back to the list of them (owner, 2026-12-09: Back on the deck page "does not go to the main menu... The literal 'back' button up top does").
        // Until then the helm's Back skipped both and went to the page picker, and only the buttons drawn on them went a level.
        if self.view == View::Open(0) && !self.picker && PAGES[self.page] == "deck" && self.sheet.is_some() {
            self.sheet = None;
            self.scroll = 0;
            self.draw();
            return "map: back: the unstow sheet closed";
        }
        if self.view == View::Open(0) && !self.picker && PAGES[self.page] == "deck" && self.card.is_some() {
            self.card = None;
            self.scroll = 0;
            self.draw();
            return "map: back: the kist's card closed";
        }
        if self.view == View::Open(0) && !self.picker && PAGES[self.page] == "deck" && self.pandok_open {
            self.pandok_open = false;
            self.scroll = 0;
            self.draw();
            return "map: back: the pandok closed";
        }
        if self.view == View::Open(0) && !self.picker {
            self.picker = true;
            self.draw();
            return "map: back: the page picker";
        }
        // An open circle closes on the way, as a tap outside it does: the view is the plane once the camera lands (`step_cam`).
        if matches!(self.view, View::Open(_)) {
            self.back = None;
            self.leaving = true;
        }
        // The camera goes elsewhere: Deck no longer goes back to a view before a centred puck.
        self.puck_view = None;
        let to = self.deck_fit();
        self.fly(to);
        self.draw();
        "map: back: zoomed out to every circle"
    }

    /// The deck's circles packed into the screen (owner, 2026-11-21: "zoomed in as possible to fit all pieces but do a dense pack, not a cluster, then a fit, like a pack into screen instead of bunch"), from where they stand (`jam::pack`).
    /// The walls are the deck's fit's (`deck_fit_at`): the screen's left and right edges, and the big circle (ferros_sys::active_circle), whose top arc sits under the camera's knockout and whose bottom arc on the screen's bottom; at the camera's own turn.
    /// The circles keep their radii: the pack is a camera (the zoom found, the room's centre showing the fit's centre) and a world place for each, on whole world units as the display's scene holds them.
    /// Each travels there on the glass while the camera flies there (`Travel`); the pack is a gesture, so the deck as it stood before it is the step Back's tap goes back to (undo.rs; until 2026-12-04 a scatter of its own, `scatter_back`).
    /// Nothing is marked as arranged by hand, as with the cluster before it (2026-11-18): the places are kept once the pack lands (`step_travel`), and as the world goes back to zoom one every circle is kept (`renormalise`).
    fn pack_deck(&mut self) -> &'static str {
        let n = self.deck.n();
        let (c, s) = (self.cam.c as f64, self.cam.s as f64);
        let l = libm::sqrt(c * c + s * s);
        let (uc, us) = (c / l, s / l);
        let (ax, ay, ar) = ferros_sys::active_circle(self.w as usize, self.h as usize);
        let room = camera::Room { half_w: self.w as f64 * 0.5, radius: ar as f64 };
        // The room's centre on the glass, from the panel's centre.
        let (gx, gy) = (ax as f64 - (self.w / 2) as f64, ay as f64 - (self.h / 2) as f64);
        let discs: Vec<camera::Disc> = self.deck.circles.iter().map(|d| (d.at.x as f64, d.at.y as f64, (d.r << 8) as f64)).collect();
        // The start: the fit, every circle inside the walls; each centre in glass pixels from the room's centre, in the turned frame.
        let (wx, wy, z0) = camera::fit_at(&discs, uc, us, room);
        let k0 = z0 / (1u64 << 24) as f64;
        let (cu, cv) = (uc * wx - us * wy, us * wx + uc * wy);
        let r: Vec<f64> = discs.iter().map(|d| d.2).collect();
        let mut p: Vec<(f64, f64)> = discs.iter().map(|&(x, y, _)| (k0 * (uc * x - us * y - cu), k0 * (us * x + uc * y - cv))).collect();
        let t0 = now();
        let got = jam::pack(&r, &mut p, k0, room, &mut alloc::vec![(0., 0.); 2 * n]);
        // The camera: the zoom found (the turn's Q14 length taken out, as the display turns by it as it is), floored so no circle shows larger than the pack; centred so the room's centre shows the fit's centre.
        let mut cam = Cam { x: 0, y: 0, z: libm::floor(got.k * ((1u64 << 24) as f64) * ONE as f64 / l) as i64, c: self.cam.c, s: self.cam.s };
        let (dx, dy) = cam.unglass_dir(gx, gy);
        cam.x = libm::round(wx - dx) as i64;
        cam.y = libm::round(wy - dy) as i64;
        // Each place on whole world units, as the display draws it: of the four whole units round its exact place, the one nearest touching without overlapping anything (the circles before it as they landed, the ones after it where the pack put them, the walls; under `TOUCH` counts as touching), else the one overlapping least, in order. Measured on the 8a's deck (2026-11-21), the nearest unit alone left 13 sixteenths of a pixel of overlap (a unit is 1.4 pixels there).
        let k = l * cam.z as f64 / ((1u64 << 24) as f64 * ONE as f64);
        let mut land = alloc::vec![(0i64, 0i64); n];
        let mut q = p.clone();
        for i in 0..n {
            let (x, y) = cam.unglass(p[i].0 + gx, p[i].1 + gy);
            let (fx, fy) = (libm::floor(x / 256.) as i64, libm::floor(y / 256.) as i64);
            let mut best = (0f64, (0i64, 0i64), (0f64, 0f64));
            for (c, (ux, uy)) in [(fx, fy), (fx + 1, fy), (fx, fy + 1), (fx + 1, fy + 1)].into_iter().enumerate() {
                let g = cam.glass((ux * 256) as f64, (uy * 256) as f64);
                q[i] = (g.0 - gx, g.1 - gy);
                let clear = jam::gap(&r, &q, k, room, i);
                let better = |b: f64| if (clear >= -TOUCH) != (b >= -TOUCH) { clear >= -TOUCH } else if clear >= -TOUCH { clear < b } else { clear > b };
                if c == 0 || better(best.0) {
                    best = (clear, (ux * 256, uy * 256), q[i]);
                }
            }
            land[i] = best.1;
            q[i] = best.2;
        }
        let took = ferros_sys::us_since(t0);
        // A gesture, its step a pack (undo.rs): what the deck was at its last rest is what Back's tap goes back to.
        self.undo.gesture = true;
        self.undo.pack = true;
        // The camera goes to the pack: Deck no longer goes back to a view before a centred puck.
        self.puck_view = None;
        let size: Vec<(i64, deck::Turn)> = self.deck.circles.iter().map(|c| (c.r, c.turn)).collect();
        self.travel_to(&land, &size, cam, "packed");
        self.fly(cam);
        // The pack as the glass will show it, its places on whole world units: the largest overlap there and the most any circle stands off everything (the display draws a circle at its whole world units).
        let over = jam::overlap(&r, &q, k, room);
        let apart = (0..n).map(|i| jam::gap(&r, &q, k, room, i)).fold(0f64, f64::max);
        let fit_z = z0 * ONE as f64 / l;
        let said = alloc::format!(
            "map: deck: packed in A#{took} us: zoom G#{:X} (the fit's G#{:X}, A#{} per mille of it), A#{} zooms tried, A#{} sweeps, pressure at the jam A#{} 1024ths of a pixel, A#{} loose moved; on whole world units the most overlap A#{} and the most apart A#{} 16ths of a pixel\n",
            cam.z,
            fit_z as i64,
            libm::round(cam.z as f64 / fit_z * 1000.) as i64,
            got.trials,
            got.sweeps,
            libm::round(got.pressure * 1024.) as i64,
            got.loose,
            libm::round(over * 16.) as i64,
            libm::round(apart * 16.) as i64
        );
        console(self.grants, said.as_bytes());
        // Development builds: where each lands (world ×256 x and y, the radius) and the camera, so a pack can be replayed on the host (tools/deck-fit).
        if DEV {
            let mut s = alloc::format!("map: deck: packed under x A#{} y A#{} zoom G#{:X} turn A#{} A#{}; circles", cam.x, cam.y, cam.z, cam.c, cam.s);
            for i in 0..n {
                let _ = core::fmt::Write::write_fmt(&mut s, format_args!(" A#{},A#{},A#{}", land[i].0, land[i].1, self.deck.circles[i].r));
            }
            s.push('\n');
            console(self.grants, s.as_bytes());
        }
        self.draw();
        "map: deck: the circles packed into the screen"
    }

    /// The circles set travelling (`Travel`) to `land` (world ×256) under the camera `cam`, each to its radius and own turn in `size`: each from where it shows now, at the speed it has on a travel under way (one turned round keeps its speed, so no jolt), else from rest.
    fn travel_to(&mut self, land: &[(i64, i64)], size: &[(i64, deck::Turn)], cam: Cam, what: &'static str) {
        // WHY the least: the callers hand a place for every circle on the deck now, but the least keeps the travel to the circles all three lists know should a caller ever hand fewer; the rest stay.
        let n = land.len().min(size.len()).min(self.deck.n());
        let land = land[..n].to_vec();
        let size = size[..n].to_vec();
        let to: Vec<(f64, f64)> = land.iter().map(|l| cam.glass(l.0 as f64, l.1 as f64)).collect();
        let off = (0..n).map(|i| { let at = self.cam.glass(self.deck.circles[i].at.x as f64, self.deck.circles[i].at.y as f64); (at.0 - to[i].0, at.1 - to[i].1) }).collect();
        let vel = (0..n).map(|i| self.travel_speed(i)).collect();
        // The radius's offset in world units and the turn's the short way round, in radians.
        let size_off = (0..n).map(|i| { let c = &self.deck.circles[i]; ((c.r - size[i].0) as f64, turn_between(size[i].1, c.turn)) }).collect();
        let size_vel = (0..n).map(|i| self.travel_size_speed(i)).collect();
        let t = Travel { n, land, cam, to, off, vel, t: 0, glass: true, size, size_off, size_vel, what, trace: [0.; 5] };
        self.travel = Some(t);
        self.settling = true;
    }

    /// Circle `i`'s radius and turn speed (world units and radians a shown frame) on the travel under way; none at rest.
    fn travel_size_speed(&self, i: usize) -> (f64, f64) {
        let Some(t) = &self.travel else { return (0., 0.) };
        // WHY: a circle stowed since the travel began is not on it.
        if i >= t.n {
            return (0., 0.);
        }
        (spring(t.size_off[i].0, t.size_vel[i].0, t.t).1, spring(t.size_off[i].1, t.size_vel[i].1, t.t).1)
    }

    /// Circle `i`'s speed on the glass (pixels a shown frame) on the travel under way; none at rest.
    fn travel_speed(&self, i: usize) -> (f64, f64) {
        let Some(t) = &self.travel else { return (0., 0.) };
        // WHY: a circle stowed since the travel began is not on it.
        if i >= t.n {
            return (0., 0.);
        }
        let (vx, vy) = (spring(t.off[i].0, t.vel[i].0, t.t).1, spring(t.off[i].1, t.vel[i].1, t.t).1);
        if t.glass { (vx, vy) } else { self.cam.glass_dir(vx, vy) }
    }

    /// One shown frame of the circles on their way (`Travel`), each sent to the display (op 17): its glass place on its spring, and its world place what the camera now shows there. Whether any still moves: until every circle is within half a pixel of its place at under half a pixel a frame, and the camera has landed; then each stands exactly on its place.
    fn step_travel(&mut self) -> bool {
        let Some(mut tr) = self.travel.take() else { return false };
        let n = tr.n.min(self.deck.n());
        let ours = self.target == Some(tr.cam) || (self.target.is_none() && self.cam == tr.cam);
        if tr.glass && !ours {
            // The camera taken elsewhere (a tap's flight, a pan): the rest of the way in the world, from where each stands, at the speed it has.
            for i in 0..n {
                let v = (spring(tr.off[i].0, tr.vel[i].0, tr.t).1, spring(tr.off[i].1, tr.vel[i].1, tr.t).1);
                tr.off[i] = ((self.deck.circles[i].at.x - tr.land[i].0) as f64, (self.deck.circles[i].at.y - tr.land[i].1) as f64);
                tr.vel[i] = self.cam.unglass_dir(v.0, v.1);
            }
            tr.glass = false;
            tr.t = 0;
        }
        tr.t += 1;
        // A unit of the offsets on the glass: a pixel, or on the world's way world ×256 at 16.16 pixels a unit, as `step_cam` measures.
        let px = if tr.glass { 1. } else { self.cam.z as f64 / (1u64 << 24) as f64 };
        // A radius in pixels on the glass: world units at 16.16 pixels a unit.
        let rpx = self.cam.z as f64 / Z_ONE as f64;
        let mut still = false;
        for i in 0..n {
            let (x, vx) = spring(tr.off[i].0, tr.vel[i].0, tr.t);
            let (y, vy) = spring(tr.off[i].1, tr.vel[i].1, tr.t);
            let (wx, wy) = if tr.glass { self.cam.unglass(tr.to[i].0 + x, tr.to[i].1 + y) } else { (tr.land[i].0 as f64 + x, tr.land[i].1 as f64 + y) };
            // Floored once, to the 256th of a world unit the place is held and sent at (owner, 2026-12-14: "I hate rounding").
            self.deck.circles[i].at.x = floor_i64(wx);
            self.deck.circles[i].at.y = floor_i64(wy);
            if DEV && tr.glass {
                // Measuring: how far off the spring's place on the glass the circle is shown, as it is sent and as the whole unit alone would have shown it, in pixels: the most over every circle and frame, and the sum for the mean.
                let off = |ax: i64, ay: i64| {
                    let g = self.cam.glass(ax as f64, ay as f64);
                    let (ex, ey) = (g.0 - (tr.to[i].0 + x), g.1 - (tr.to[i].1 + y));
                    libm::sqrt(ex * ex + ey * ey)
                };
                let (a, c) = (self.deck.circles[i].at, off(self.deck.circles[i].at.x & !255, self.deck.circles[i].at.y & !255));
                let s = off(a.x, a.y);
                tr.trace = [tr.trace[0].max(s), tr.trace[1] + s, tr.trace[2].max(c), tr.trace[3] + c, tr.trace[4] + 1.];
            }
            still |= [x, y, vx, vy].iter().any(|v| v.abs() * px >= 0.5);
            let mut fr = 0u8;
            // The radius and the own turn, only where they travel: a pack's stand still, untouched (a turn made again from its angle could come back a Q14 unit off).
            if tr.size_off[i] != (0., 0.) || tr.size_vel[i] != (0., 0.) {
                let (dr, vr) = spring(tr.size_off[i].0, tr.size_vel[i].0, tr.t);
                let (da, va) = spring(tr.size_off[i].1, tr.size_vel[i].1, tr.t);
                let (r, turn) = tr.size[i];
                // The radius floored to the whole unit the deck holds, the rest of it sent in 256ths.
                let rr = r as f64 + dr;
                self.deck.circles[i].r = floor_i64(rr);
                fr = floor_i64((rr - self.deck.circles[i].r as f64) * 256.) as u8;
                let a = libm::atan2(turn.s as f64, turn.c as f64) + da;
                self.deck.circles[i].turn = deck::Turn { c: libm::round(libm::cos(a) * ONE as f64) as i64, s: libm::round(libm::sin(a) * ONE as f64) as i64 };
                // The turn's offset as the circle's rim moves on the glass.
                let rim = r as f64 * rpx;
                still |= (dr.abs() + vr.abs()) * rpx >= 0.5 || (da.abs() + va.abs()) * rim >= 0.5;
            }
            self.send_move_fine(i, fr);
        }
        if still || (tr.glass && self.target == Some(tr.cam)) {
            self.travel = Some(tr);
            return true;
        }
        // Landed: each exactly on its place, radius and turn, and kept (`save_arranged` at the rest).
        for i in 0..n {
            (self.deck.circles[i].at.x, self.deck.circles[i].at.y) = tr.land[i];
            (self.deck.circles[i].r, self.deck.circles[i].turn) = tr.size[i];
            self.deck.circles[i].arranged = true;
            self.send_move(i);
        }
        if DEV {
            let l = alloc::format!("map: deck: the circles {} after A#{} shown frames{}\n", tr.what, tr.t, if tr.glass { "" } else { ", the last of the way in the world" });
            console(self.grants, l.as_bytes());
            if tr.trace[4] != 0. {
                // In 256ths of a pixel, floored.
                let q = |v: f64| libm::floor(v * 256.) as i64;
                let l = alloc::format!("map: deck: travel: shown off the spring's place by at most A#{} and A#{} in the mean, 256ths of a pixel, over A#{} places; cut to whole world units they would have been A#{} and A#{}\n", q(tr.trace[0]), q(tr.trace[1] / tr.trace[4]), tr.trace[4] as i64, q(tr.trace[2]), q(tr.trace[3] / tr.trace[4]));
                console(self.grants, l.as_bytes());
            }
        }
        false
    }

    /// Deck's swipe with an app in front (owner, 2026-11-11, on the Pro: "the swipe in on home whilist in a kist needs to show/hide controls"): the app in front full screen or not (display op 43, as the quick row's middle circle switches it), the kist staying in front. Full screen hides ferros's controls (the console, the helm, the app's circle); the helm's wedges stay the system's on the hit map, undrawn, so this same swipe brings them back, and the console's rows are the app's (owner, 2026-11-11, on the Pro: "helm should be functional but not visible in full screen, whilist console should be gone gone"; display hit.rs `row`), the quick row shut with them. The new state, or None with no app in front (the display's refusal, status 3: its word on what is in front, not the map's).
    fn full_switch(&mut self) -> Option<bool> {
        let mut r = [0u8; 4];
        let n = call(self.display, &[43], &mut r);
        (n >= 2 && n != ferros_sys::ERR && r[0] == 0).then_some(r[1] == 1)
    }

    /// Deck's swipe on the deck where the person chose the fit (PREF_HELM `DECK_SWIPE_DECK_FIT`; owner, 2026-11-11: "on the home screen it auto-fits"): the plane flies out to every circle at the camera's own turn (`deck_fit`), an open circle closing on the way as a tap outside it does.
    /// Until 2026-12-13 it turned to the turn that fitted them largest (`camera::best_turn`, still tested by tools/deck-fit); the owner that day: "do nix the rotate and fit and replace with the straight fit in view".
    fn deck_fly(&mut self) {
        if matches!(self.view, View::Open(_)) {
            self.back = None;
            self.leaving = true;
        }
        // The camera goes out to every circle: Deck no longer goes back to a view before a centred puck.
        self.puck_view = None;
        // A gesture (undo.rs): the view before the fit is what Back's tap goes back to.
        self.undo.gesture = true;
        let to = self.deck_fit();
        self.fly(to);
        self.draw();
    }

    /// A still tap on the helm (WINDOWS.md "The helm"; owner, 2026-11-11). Deck (8): the app in front behind, the map as it was left; with the map on the glass, an open circle closes, and on the deck itself every circle is fitted to the screen. Back (9): Escape to the app in front ("back should signal escape to the app and go up one page"; at its main page it does nothing more, never leaving the kist); with the map on the glass, a level back (`back_step`). Never a tap on what lies under the corner.
    fn helm_tap(&mut self, corner: u8) -> &'static str {
        if corner == 8 {
            // A system question waiting (its ring red): straight to it (docs/NOTIFY.md "System questions"), unless it is what the glass shows already.
            if self.question_open() {
                return "map: deck: the question waiting opened";
            }
            // A system process restarted (its note waiting, docs/KERNEL.md "Restarts"): the about page, which lists it.
            if self.notice_open() {
                return "map: deck: the restart notes opened (the about page)";
            }
            if self.send_behind(true) {
                return "map: deck: the app in front behind";
            }
            if matches!(self.view, View::Open(_)) {
                let to = self.back.take().unwrap_or_else(|| self.deck_fit());
                self.leaving = true;
                self.fly(to);
                self.draw();
                return "map: deck: the open circle closed";
            }
            // A launch flight with no window yet (the kist still loading, or alive with none): back to the deck as it stood.
            if self.launching.is_some_and(|l| !l.back) {
                self.launch_back("Deck pressed before its window");
                return "map: deck: the launch flight turned back";
            }
            // A puck centred by a tap (`centred`): back to the deck's view before it. After an open circle, one level at a time: a circle opened from the centred view closes to it first (its `back`), and the next Deck goes on out to the view before the puck.
            if let Some(to) = self.puck_view.take() {
                self.fly(to);
                self.draw();
                return "map: deck: back to the view before the puck was centred";
            }
            // On the deck already, nothing open and nothing centred: every circle fitted to the screen (owner, 2026-12-13: "pressing on the deck button should fit all to screen, not pack if already on deck."): the camera alone flies out to the fit at its own turn (`deck_fit`), no circle moved. A gesture (undo.rs): the view before it is what Back's tap goes back to.
            if self.view == View::Map {
                self.undo.gesture = true;
                let to = self.deck_fit();
                self.fly(to);
                self.draw();
                return "map: deck: on the deck already, every circle fitted to the screen";
            }
            return "map: deck: the map already";
        }
        // What was in front when the finger landed has the tap (ahau_core `back::goes`): a screen of the system acts on the same lift and goes, and read only now the glass would be the map's and the tap two levels.
        let front = self.landed_front || self.app_front;
        if front {
            // Out to the deck at the kist's top, when the person chose it (PREF_HELM `BACK_OUT`): the Escape sent last went unused (the display's count of them moved since, op 5 byte 13), so the kist was at its top already and this tap takes it behind. The first tap at the top is the kist's, the next one the deck's.
            let out = ferros_sys::pref(ferros_sys::PREF_HELM) & ferros_sys::helm::BACK_OUT != 0;
            if out && self.escape_sent.is_some_and(|c| self.escapes_unused() != Some(c)) {
                self.escape_sent = None;
                if self.send_behind(true) {
                    return "map: back: at the kist's top, out to the deck";
                }
            }
            self.escape_sent = self.escapes_unused();
        }
        match ahau_core::back::goes(front, front && ferros_sys::window::key(self.display, ferros_sys::window::KEY_ESCAPE).is_some()) {
            ahau_core::back::Back::App => return "map: back: Escape to the app in front",
            // No app window took it: a screen of the system is in front (the keyboard's process showing the words wanted), which reads this same tap as its own Back and goes; or the app ended. The map's page stays as it is either way (until 2026-12-07 it stepped back under the screen, which stayed up), and the loop's own look gives the map the glass once nothing is in front.
            ahau_core::back::Back::Screen => return "map: back: what is in front took no Escape (a screen of the system, whose own Back this is, or an app that ended)",
            ahau_core::back::Back::Deck => {}
        }
        // A puck centred by a tap (`centred`): Back goes up a level, to the deck's view before it, its place and its turn alike (owner, 2026-12-03: "when pressing back from a centered puck, it should resume the previous deck position AND rotation"), as the helm's Deck does.
        if self.view == View::Map {
            if let Some(to) = self.puck_view.take() {
                self.fly(to);
                self.draw();
                return "map: back: to the view before the puck was centred";
            }
        }
        // On the plane, the last gesture undone (undo.rs; owner, 2026-12-04: "back button def needs to reverse whatever just happened on the deck, zoom, rotate, move, whatever"): the circles and the camera back as they stood before it, a pack's scatter among them. With nothing to undo, a level back as before.
        if let Some(said) = self.undo_step() {
            return said;
        }
        self.back_step()
    }

    /// The display's count of the Escapes apps did not use (op 5 byte 13), or None from a display before it.
    fn escapes_unused(&self) -> Option<u8> {
        let mut r = [0u8; 16];
        let n = call(self.display, &[5], &mut r);
        (n >= 14 && n != ferros_sys::ERR).then_some(r[13])
    }

    /// A tap: one finger or two, at a panel point. Logged with what it did, so a session can be followed from `diag console`.
    fn tap(&mut self, fingers: usize, sx: i64, sy: i64) {
        let before = self.view;
        self.tap_inner(fingers, sx, sy);
        let mut l = Line::new();
        let name = |v: View| match v {
            View::Map => ("map", ""),
            View::Open(i) => ("open: ", self.label(i)),
        };
        let (a, b) = name(self.view);
        let _ = write!(l, "map: {fingers}-finger tap at {sx},{sy} -> {a}{b}{}\n", if before == self.view { " (no change)" } else { "" });
        console(self.grants, l.as_str().as_bytes());
    }

    /// While an app is in front: has it handed the screen back?
    fn app_done(&mut self) -> bool {
        let mut r = [0u8; 16];
        let n = call(self.display, &[5], &mut r);
        // No window up because the display started again (its frame count went down), not because the app ended: the restart's work, which brings the app back (2026-11-20, the Pro: read first as the app's end, it cleared the kist in front and nothing came back).
        if n >= 8 && self.display_seen(u32::from_le_bytes([r[4], r[5], r[6], r[7]])) {
            return false;
        }
        !(n >= 13 && r[12] == 1)
    }

    /// The display's frame count as op 5 just gave it: below the last one seen, the display started again, and the new one is handed what the map had given the last (WINDOWS.md "A display started again"): the scene, the icons and the pucks (`send_scene`), and the kist that was in front, launched again. It runs, so init answers with its surface and the display brings it to the front (op 59); its window comes with its next show, and the eight-a-second look then finds it in front, as for a kist just started (marked in front now, the next look at the window, none yet, would take the kist for ended). Whether it had started again.
    fn display_seen(&mut self, frames: u32) -> bool {
        let again = frames < self.display_frames;
        self.display_frames = frames;
        if !again {
            return false;
        }
        // The kist last brought to the front (home clears it, op 60), while it still runs (one that ended is not started by a restart).
        let front = self.front_kist.filter(|c| self.live.as_ref().is_some_and(|l| l.contains(c)));
        // Its window by surface and generation, as init knows it: a kist that runs is answered RUNNING with them and nothing is started.
        let mut at = (0u8, 0u8);
        if let Some(c) = front {
            let mut m = [0u8; 33];
            m[0] = ferros_kist::launch::OP_LAUNCH;
            m[1..].copy_from_slice(&c);
            let mut r = [ferros_kist::launch::REFUSED, 0, 0, 0];
            if call(cap(self.grants, S_LAUNCH), &m, &mut r) == 3 && r[0] == ferros_kist::launch::RUNNING {
                at = (r[1], r[2]);
            }
        }
        // Said before anything else to the new display: its apps' first watches wait for it (display op 80), so the one in front hears its frame is wanted again, never "behind" (Lumis ends on "behind"), and the rest hear "behind".
        let mut r = [0u8; 1];
        call(self.display, &[OP_WINDOWS_STOOD, at.0, at.1], &mut r);
        ferros_sys::console_flash(self.grants, alloc::format!("map: the display started again (frames A#{frames}); the window in front {}", if at.1 != 0 { alloc::format!("surface A#{} generation A#{}", at.0, at.1) } else { alloc::string::String::from("none") }).as_bytes());
        // Marked in front again by the eight-a-second look once its window shows (its show comes as it makes its frame again).
        self.app_front = false;
        // The new display holds no picture of the Device page's (device.rs): handed over again at the next draw.
        device::display_new();
        self.send_scene();
        self.draw();
        true
    }

    fn tap_inner(&mut self, fingers: usize, sx: i64, sy: i64) {
        let inside = {
            let (cx, cy, r) = self.arrived();
            let (dx, dy) = (sx - cx, sy - cy);
            dx * dx + dy * dy <= r * r
        };
        match (fingers, self.view) {
            (1, View::Map) => {
                // A kist stowed or removed since: its circle comes or goes before the tap is placed.
                self.refresh_circles();
                let hit = self.hit(sx, sy);
                if let Some(i) = hit {
                    // A kist circle: launched by init with the person's answers; a want never answered first opens the circle on the question (KISTS.md). The list is as `refresh_circles` read it with this tap (another of the person's devices may have answered meanwhile): a second read here, of the list alone, could find a kist gone that the deck still has a circle for (the Pro, 2026-11-21: the map panicked in `spec` after the owner unstowed four pucks, the list 9 kists, the deck more circles).
                    if i > 0 {
                        let Some(k) = self.kist(i) else { return };
                        let capsule = k.capsule;
                        // A puck answered (docs/PUCKS.md "What a tap does"; owner, 2026-11-18: "Tap/drag with one finger moves it, with two scales/rotates and a simple tap passes thru so we can make our dozenal calculator work too"): never opened; the tap goes to the puck itself when it is the centred one (display op 74, which knows where the circle was drawn and its face's turn), launched first if it is not up.
                        if k.is_puck() && !k.unanswered() {
                            // Its notes are seen with this tap (docs/NOTIFY.md "A tap": tapping a circle clears its for-you notes). A puck is never opened, so until 2026-12-29 nothing cleared them: every puck stowed with no tap kept the system's status note, and its 400 nm ring, for good (the owner, on the Pro: "a lot of 400nm rings that when tapped don't bring anything up").
                            // The kernel rings the notes' bell as they go, and the glow follows (`notes_rang`).
                            if self.waiting.iter().any(|w| w.0 == capsule && w.1 > 0) {
                                ferros_sys::notify::seen(cap(self.grants, S_SETTINGS), &capsule, ferros_sys::notify::ALL, false);
                            }
                            // A tap on a puck that is not up starts it (one that stopped on a fault included: the tap is the person asking again).
                            if !self.pucks_up.contains(&capsule) || self.live.as_ref().is_some_and(|l| !l.contains(&capsule)) {
                                self.stopped.retain(|s| s.0 != capsule);
                                self.pucks_up.retain(|c| *c != capsule);
                                self.pucks_held.retain(|c| *c != capsule);
                                self.launch(i);
                            }
                            // A puck the camera does not show centred takes no tap: the tap centres it, upright and tangent left and right (`centred`; owner, 2026-11-28: "I'm finding myself accidentally scaling the pucks"), still never opened, and the face draws larger as the display samples its square at the new size. Only the centred puck's face gets the tap (owner, 2026-12-15: "if not focused, we should probably not accept taps since it then focuses after the tap"; until then the tap went to the face as well, and pressed whatever key of basecalc's dial lay under the finger on the way).
                            // Judged by where the camera is going, not where it is: a second tap during the flight, or one on the puck already centred, is the face's tap.
                            let dest = self.target.unwrap_or(self.cam);
                            if !self.shows_centred(dest, i) {
                                // The view to come back to (the helm's Deck) is the one before the first puck was centred: a tap on another puck while one is centred keeps it.
                                if self.puck_view.is_none() {
                                    self.puck_view = Some(dest);
                                }
                                let to = self.centred(i);
                                self.fly(to);
                                self.draw();
                                return;
                            }
                            // WHY the casts: a tap that placed a finger on a circle is on the glass, so its pixel fits a u16.
                            // The tap passed to the puck is a gesture in it: its one ticket.
                            self.gesture(capsule);
                            let mut m = [0u8; 6];
                            m[0] = 74;
                            m[1] = i as u8;
                            m[2..4].copy_from_slice(&(sx as u16).to_le_bytes());
                            m[4..6].copy_from_slice(&(sy as u16).to_le_bytes());
                            let mut r = [0u8; 1];
                            call(self.display, &m, &mut r);
                            return;
                        }
                        // A stop it has not said yet (it crashed while the person was elsewhere, `stopped`): this tap opens the circle on that, once, and the next tap launches.
                        if let Some(s) = self.stopped.iter().position(|s| s.0 == capsule) {
                            let (c, why) = self.stopped.remove(s);
                            self.fault = Some((c, why, true));
                        } else {
                            let Some(k) = self.kist(i) else { return };
                            if !k.unanswered() {
                                // A puck has no window to wait for (docs/PUCKS.md: it is up or not, never in front), so it starts with no flight (2026-11-29: the Tide puck tapped flew the camera into its circle and the deck stayed there, zoomed all the way in, waiting for a window that never comes).
                                let puck = k.is_puck();
                                // A circle glowing for you opens its kist at its latest note (docs/NOTIFY.md "A tap").
                                self.opening = self.latest_note(&capsule);
                                // Launched first, so the kist's load starts at once; started, the flight into its circle shows the tap took while it loads (`launch_flight`). Running already, its window comes to the front (a cut); refused, nothing flies.
                                let t = now();
                                if self.launch(i) == ferros_kist::launch::STARTED && !self.app_front && !puck {
                                    self.launch_flight(i, capsule, t);
                                }
                                return;
                            }
                            // Each unanswered switch starts at the person's default for its right.
                            self.ask = k.wants.iter().enumerate().fold(0u64, |a, (j, w)| a | ((self.kists.defaults >> w.right & 1) as u64) << j);
                        }
                    }
                    let to = self.at(i);
                    // The Settings circle opens at its root, the list of every page (owner, 2026-11-22: "the settings page should open to the root, not the first screen"), its top first, never straight onto a page: not the first, not the one left open (the Fleet page among them, whose add flow then opens only as the person picks it). A page picked, the swipe goes round them as before, and Back comes back here.
                    if i == 0 {
                        self.picker = true;
                        self.pick_scroll = 0;
                        self.fling = 0.;
                    }
                    // The view to come back to when it closes.
                    self.back = Some(self.cam);
                    self.view = View::Open(i);
                    self.leaving = false;
                    self.fly(to);
                    self.draw();
                }
            }
            (1, View::Open(_)) => {
                // The live takeover is modal: a tap outside does not close it (Answer, Decline, the caller's end, or Deck do).
                if !inside && self.live_showing() {
                    return;
                }
                if !inside {
                    // Back to the plane: the page shrinks with the circle as the camera flies back to the view it was opened from (a circle open since the start has none: every circle in view), and the view is the plane once it lands (`step_cam`).
                    let to = self.back.take().unwrap_or_else(|| self.deck_fit());
                    self.leaving = true;
                    self.fly(to);
                    self.draw();
                    return;
                }
                let row = self.rows.iter().find(|r| sx >= r.0 && sx < r.1 && sy >= r.2 && sy < r.3).map(|r| r.4);
                // A tap that is not on the WiFi view's own rows leaves its passphrase field (wifi.rs `wifi_tap` does the same for the view's other rows): the keyboard goes down, what is typed stays.
                if self.wifi.focused() && !matches!(row, Some(Choice::Wifi(_))) {
                    self.wifi_blur();
                    self.draw();
                }
                // Any other tap starts the version count again.
                if row != Some(Choice::Version) {
                    self.taps = 0;
                }
                if row != Some(Choice::FleetRemove) {
                    self.fleet.confirm = false;
                }
                #[cfg(not(ferros_production))]
                if row != Some(Choice::AndroidNow) {
                    self.android_armed = false;
                }
                #[cfg(not(ferros_production))]
                if row != Some(Choice::RecoveryAllow) {
                    self.recovery_armed = false;
                }
                // The clock's (or the language's) word on a choice that did not take stays until the next tap.
                self.zone_note = None;
                // A preference set and kept, and, when it is one that follows the person and this device follows them, told to the identity service (`follow_tell`).
                let set = |m: &Map, pref: u64, v: u8| {
                    if ferros_sys::set_pref(cap(m.grants, S_SETTINGS), pref, v) == 0 {
                        follow_tell_pref(pref, v);
                    }
                };
                match row {
                    Some(Choice::Base(code)) => self.base_choose(code),
                    // A page's "follow my identity" row: every setting of the page's group turned over together (kernel follow.rs: told to follow again, each takes the identity's value at once).
                    Some(Choice::FollowIdentity) => {
                        let page = PAGES[self.page];
                        if let Some(on) = follow_group_on(page) {
                            for &s in follow_group(page) {
                                if !ferros_sys::follow::set_follow(cap(self.grants, S_SETTINGS), s, !on) {
                                    self.zone_note = Some(Msg::KernelDidNotTake);
                                }
                            }
                        }
                    }
                    Some(Choice::BaseFollow) => {
                        if let Some(st) = ferros_sys::base::state() {
                            if !ferros_sys::base::set_follow(cap(self.grants, S_SETTINGS), !st.follows) {
                                self.zone_note = Some(Msg::KernelDidNotTake);
                            }
                        }
                    }
                    // A slider tapped: its knob and its value there at once, as a drag would leave them; the scale is kept now (the lift that wrote a drag's has passed).
                    Some(c @ (Choice::Scale | Choice::Typed(_) | Choice::TestLevel | Choice::BuzzWave | Choice::ChargeCap | Choice::ClassLevel(_))) => {
                        self.slide_to(c, sx);
                        let t = self.slide.map(|s| s.1);
                        self.slide = None;
                        self.typed_kept(c);
                        if let (Choice::ChargeCap, Some(t)) = (c, t) {
                            self.charge_keep(t);
                        }
                        if let Some(s) = self.scale_live.take() {
                            set(self, ferros_sys::PREF_SCALE, libm::roundf(s) as i8 as u8);
                        }
                    }
                    // A link's value knob set to the choice tapped in its radio group.
                    Some(Choice::KnobSet(link, slot, v)) => {
                        if !ferros_sys::control(cap(self.grants, S_SETTINGS), link as u64, slot as u64, v as u64) {
                            console(self.grants, b"map: the kernel did not take the knob\n");
                        }
                    }
                    Some(Choice::ScopeSet(v)) => set(self, ferros_sys::PREF_SCOPE, v),
                    Some(Choice::PlaceDepth(d)) => set(self, ferros_sys::PREF_PLACE, d),
                    // The sound's rule per class (2026-11-29): a class in or out of silent's or do not disturb's rule, kept.
                    Some(Choice::SoundRule(slot, class)) => {
                        let k = sound::knobs();
                        let mask = if slot as u64 == ferros_sys::control::SOUND_SILENT { k.silent } else { k.sleep };
                        let new = (mask ^ ferros_sys::audio::class_bit(class)) as u64;
                        if !ferros_sys::control(cap(self.grants, S_SETTINGS), ferros_sys::control::SOUND, slot as u64, new) {
                            console(self.grants, b"map: the kernel did not take the sound's rule\n");
                        } else if let Some(s) = ahau_core::follow::of_knob(ferros_sys::control::SOUND, slot as u64) {
                            follow_tell(s, new);
                        }
                    }
                    Some(Choice::SoundFollow) => {
                        let on = sound::knobs().follow;
                        if !ferros_sys::control(cap(self.grants, S_SETTINGS), ferros_sys::control::SOUND, ferros_sys::control::SOUND_FOLLOW, !on as u64) {
                            console(self.grants, b"map: the kernel did not take the alerts' follow\n");
                        } else {
                            follow_tell(ahau_core::follow::SOUND_ALERT_MUSIC, !on as u64);
                        }
                    }
                    // A kist's mute, kept by the kernel and heard by the audio service at once (the worker).
                    // WHY `get_mut`: as `slider_rest`'s.
                    Some(Choice::KistMute(i)) => {
                        if let Some(n) = self.sound_nodes.get_mut(i as usize) {
                            n.muted = !n.muted;
                            ferros_sys::sound::set(cap(self.grants, S_SETTINGS), n);
                            follow_tell_kist(n);
                            sound::push();
                        }
                    }
                    // A sound row on the permissions page: the Sound page at that kist's dial.
                    // WHY `get`: the row's place is the last draw's list of the person's kists.
                    Some(Choice::SoundAt(ki)) => {
                        if let Some(k) = self.kists.kists.get(ki as usize) {
                            self.sound_focus = Some(*k.thing().as_bytes());
                            self.show_page("sound");
                            return;
                        }
                    }
                    // The torch on at its level (and its strobe and timeout, which it reads itself) or off (its quick circle's tap until 2026-11-12, which opens this page now); one not heard from yet is asked to light (its first call starts it).
                    Some(Choice::LiveAnswer) => {
                        self.live_answer(true);
                        return;
                    }
                    Some(Choice::LiveDecline) => {
                        self.live_answer(false);
                        return;
                    }
                    Some(Choice::TorchOn) => quick::torch_ask(Some(if quick::torch_now().is_some_and(|l| l > 0) { 0 } else { ferros_sys::torch::level() })),
                    Some(Choice::Theme(i)) => set(self, ferros_sys::PREF_THEME, i),
                    Some(Choice::Dither) => set(self, ferros_sys::PREF_DITHER, (ferros_sys::pref(ferros_sys::PREF_DITHER) != 1) as u8),
                    Some(Choice::Edges) => set(self, ferros_sys::PREF_EDGES, (ferros_sys::pref(ferros_sys::PREF_EDGES) != 1) as u8),
                    Some(Choice::Filter) => set(self, ferros_sys::PREF_FILTER, (ferros_sys::pref(ferros_sys::PREF_FILTER) != 1) as u8),
                    Some(Choice::HitMap) => self.hit_view_toggle(),
                    Some(Choice::FadeView) => self.fade_view_toggle(),
                    Some(Choice::FrameCounter) => self.frames_toggle(),
                    Some(Choice::Channel(c)) => self.channel_toggle(c),
                    Some(Choice::ReleaseLook) => self.release_look(),
                    // The tests (devtest.rs): the speaker's buttons act while held (`devtest::pass`), so their tap does nothing more.
                    Some(Choice::SpeakerHold(_)) => {}
                    // A kist's dial turns under a drag across its row; a tap leaves it as it is.
                    Some(Choice::KistLevel(_)) => {}
                    Some(Choice::Buzz) => devtest::buzz(self.tests.wave),
                    Some(Choice::MicListen) => {
                        self.tests.listening = !self.tests.listening;
                        self.tests.listen_why = 0;
                    }
                    Some(Choice::MicPick(k)) => self.tests.mic = k,
                    Some(Choice::RecordPlay) => {
                        if devtest::recorded().0 != devtest::Rec::Recording {
                            devtest::record(self.tests.mic, self.tests.level);
                        }
                    }
                    Some(Choice::Layout(i)) => set(self, ferros_sys::PREF_LAYOUT, i),
                    Some(Choice::White(i)) => {
                        // Leaving paper (owner, 2026-12-04: no step): the brightness slider set to the white the paper mode left, as the display has it (op 92, 32nds of a stop below the brightest), before the mode changes. A white dimmer than the slider reaches lands at its bottom by the cast (an f32 to a u8 holds at 255); a display without op 92 answers short and the slider stays.
                        if ferros_sys::pref(ferros_sys::PREF_WHITE) == ferros_sys::WHITE_PAPER && i != ferros_sys::WHITE_PAPER {
                            let mut r = [0u8; 5];
                            if call(self.display, &[92], &mut r) == 5 && r[0] == 0 {
                                let v = f32::from_le_bytes([r[1], r[2], r[3], r[4]]);
                                set(self, ferros_sys::PREF_BRIGHTNESS, (v + 0.5) as u8);
                            }
                        }
                        set(self, ferros_sys::PREF_WHITE, i);
                    }
                    Some(Choice::Helm(bit, on)) => {
                        let was = ferros_sys::pref(ferros_sys::PREF_HELM);
                        set(self, ferros_sys::PREF_HELM, if on { was | bit } else { was & !bit });
                    }
                    Some(Choice::ProxWake) => set(self, ferros_sys::PREF_PROX_WAKE, (ferros_sys::pref(ferros_sys::PREF_PROX_WAKE) != 1) as u8),
                    // On and off by an approve on the attest screen (owner, 2026-11-24: "it should immediately lock the device anyways and drop to the attest screen, pending success to apply the setting"): the attest screen comes up and asks for the handle (the lock at the ask ended on 2026-12-08, owner: "So back button needs to actually go back, not drop the user at the attest screen if they decide not to approve a change."); the kernel turns it over itself once the handle typed is the person's, and refuses this page's plain set of it. The checkbox follows the setting as it changes.
                    Some(Choice::UnlockAtBoot) => {
                        let on = ferros_sys::pref(ferros_sys::PREF_UNLOCK_AT_BOOT) == 1;
                        self.approve_ask(if on { ahau_core::approve::ATTEST_AT_BOOT_OFF } else { ahau_core::approve::ATTEST_AT_BOOT_ON }, 0);
                    }
                    // A "require attest" guard: on in one tap (tightening is always safe), off by an approve.
                    Some(Choice::Guard(g)) => {
                        // The person's guards follow them (ahau_core::follow `GUARD`): on is told to the identity service at once, off once the approve has turned it off here (the main loop, `GUARD_OFF_ASKED`).
                        if self.guard_on(g) {
                            self.approve_ask(ahau_core::approve::GUARD_OFF, g as u64);
                            GUARD_OFF_ASKED.fetch_or(1 << g, core::sync::atomic::Ordering::AcqRel);
                        } else if ferros_sys::approve::guard_on(cap(self.grants, S_SETTINGS), g).is_none() {
                            console(self.grants, b"map: the kernel did not take the guard\n");
                        } else {
                            GUARD_OFF_ASKED.fetch_and(!(1 << g), core::sync::atomic::Ordering::AcqRel);
                            // WHY `of_guard`: the guards' numbers have a gap (1, the start-into guard until 2026-12-12), so a guard's place in the table is looked up; every guard a page draws has one.
                            if let Some(s) = ahau_core::follow::of_guard(g) {
                                follow_tell(s, 1);
                            }
                        }
                    }
                    // The Android page (docs/BOOT.md "Android only by the identity's choice"). Start Android now, on the second tap: the kernel leaves the hv's gate its word and resets (the person present checked there again).
                    #[cfg(not(ferros_production))]
                    Some(Choice::AndroidNow) => {
                        if self.android_armed {
                            self.android_armed = false;
                            let _ = ferros_sys::android(cap(self.grants, S_SETTINGS), ferros_sys::Android::StartNow);
                        } else {
                            self.android_armed = true;
                        }
                    }
                    #[cfg(not(ferros_production))]
                    Some(Choice::AndroidOff) => {
                        let _ = ferros_sys::android(cap(self.grants, S_SETTINGS), ferros_sys::Android::Off);
                    }
                    // Android on, for a person who accepted the disclaimer before, and the disclaimer's agreement: an approve on the attest screen (owner, 2026-11-24), the kernel keeping the acceptance (once per person) and allowing Android at its unlock.
                    #[cfg(not(ferros_production))]
                    Some(Choice::AndroidOn | Choice::AndroidAgree) => self.approve_ask(ahau_core::approve::ANDROID_ON, 0),
                    // Android's recovery request: allow once on the second tap (the kernel checks the person and misc again, then resets into recovery with Android's own arguments), no in one (the kernel clears the command and arguments in misc; ferros stays).
                    #[cfg(not(ferros_production))]
                    Some(Choice::RecoveryAllow) => {
                        if self.recovery_armed {
                            self.recovery_armed = false;
                            let _ = ferros_sys::android(cap(self.grants, S_SETTINGS), ferros_sys::Android::RecoveryYes);
                        } else {
                            self.recovery_armed = true;
                        }
                    }
                    #[cfg(not(ferros_production))]
                    Some(Choice::RecoveryRefuse) => {
                        let _ = ferros_sys::android(cap(self.grants, S_SETTINGS), ferros_sys::Android::RecoveryNo);
                    }
                    // Remove this device: the first tap shows what goes with it, the second starts the departure (the words then show here).
                    // Adding a device (payloads/fgtw ops 8, 10, 12, 15): the flow opened and closed, a nearby device picked, a pick confirmed, the keyboard asked for the newcomer's words (1) or a leaver's (2), which the attest screen (ahau) hosts.
                    // The flow opened and closed thru the one state the main loop tells fgtw (`FLEET_PAGE`, op 8 from `fleet_page_thread` alone), so it is open only while the page is on the glass: "bind device" asks for an approve on the attest screen (nothing locks), and the main loop lifts the visit's hold once it is approved (`fleet_bind_asked`); Close (Done) holds it closed. No on a selected device is op 8 [1] itself (fgtw drops the pick; the flow, open, stays open).
                    Some(Choice::FleetAdd) if self.fleet.add == 3 => self.fleet.add_op(cap(self.grants, S_FGTW), &[8, 1]),
                    Some(Choice::FleetAdd) => {
                        self.fleet_bind_asked = true;
                        self.approve_ask(ahau_core::approve::FLEET_ADD, 0);
                    }
                    Some(Choice::FleetClose) => self.fleet_hold = true,
                    Some(Choice::FleetPick(i)) => {
                        let mut m = [0u8; 9];
                        m[0] = 10;
                        m[1..].copy_from_slice(&self.fleet.cand_key[i as usize]);
                        self.fleet.add_op(cap(self.grants, S_FGTW), &m);
                    }
                    Some(Choice::FleetConfirm) => self.fleet.add_op(cap(self.grants, S_FGTW), &[12]),
                    Some(Choice::FleetWords) => self.fleet.add_op(cap(self.grants, S_FGTW), &[15, 1]),
                    // Approve or Deny: the page says which at once (1 approving, 4 denying, the latter the page's own), then the service is asked; what it did comes back by the doorbell (owner, 2026-11-10: "tapping approve on the 8a doesn't seem to do much").
                    Some(Choice::FleetApprove) => {
                        self.fleet.depart = self.fleet.depart.map(|d| (d.0, 1));
                        self.fleet.left_n = 0;
                        self.draw();
                        self.fleet.add_op(cap(self.grants, S_FGTW), &[14, 1]);
                    }
                    Some(Choice::FleetDeny) => {
                        self.fleet.depart = self.fleet.depart.map(|d| (d.0, 4));
                        self.fleet.left_n = 0;
                        self.draw();
                        self.fleet.add_op(cap(self.grants, S_FGTW), &[14, 0]);
                    }
                    // Device remote control: an approve on the attest screen either way (the owner as relayed by the Photon session, 2026-12-08: "attest gated both ways"); the approve's screen comes up over this page, nothing locked, and the kernel applies it once the attest settles.
                    Some(Choice::RemoteControl(on)) => self.approve_ask(if on { ahau_core::approve::REMOTE_CONTROL_ON } else { ahau_core::approve::REMOTE_CONTROL_OFF }, 0),
                    Some(Choice::HostOff) => self.approve_ask(ahau_core::approve::HOST_OFF, 0),
                    Some(Choice::DeckSync) => {
                        let on = self.fleet.deck.is_some_and(|h| h.0);
                        self.fleet.add_op(cap(self.grants, S_FGTW), &[18, !on as u8]);
                    }
                    // Remove this device (owner, 2026-11-22: "press remove, type the handle, press unbind"; 2026-11-24: approved on the attest screen itself; docs/AUTH.md "Remove this device"): the approve's screen comes up (nothing locks; Back there gives it up), the handle typed on it approves it, and the attest screen has the identity service tell the fleet, then the kernel erase this identity's data here and power off (payloads/fgtw remove.rs). No second tap: the approve is the confirmation.
                    Some(Choice::FleetRemove) => self.approve_ask(ahau_core::approve::REMOVE_DEVICE, 0),
                    // The Security page (fgtw::security): its press against the rows as drawn; a lock is carried out at once (SYS_UNLOCK op 21), every other act asks for the approve on the attest screen, whose outcome the identity service reports (op 41).
                    Some(c @ (Choice::SecLock | Choice::SecRevoke(_) | Choice::SecReinstate(_) | Choice::SecShred | Choice::SecUnbind)) => self.sec_press(c),
                    // "Allow unlocking": the approve asked (the attest screen comes up and says what is asked, nothing locked); the kernel applies it itself as the approve settles, so nothing is held for the map to take (ahau_core::approve::Request::kernel), and the page follows op 23 in the main loop.
                    Some(Choice::AllowUnlocking(v)) => self.approve_ask(ahau_core::approve::ALLOW_UNLOCK, v as u64),
                    // The system update (the About page): the stower fetches (it serves once a person has attested), the approve names the checked image, the restart is the kernel's once the image is written.
                    Some(Choice::UpdateFetch) => {
                        if stower::ask(self.grants, &[9]) != Some(0) {
                            console(self.grants, b"map: update: the stower did not take the fetch (not serving yet, or refused)\n");
                        }
                    }
                    Some(Choice::UpdateInstall(arg)) => self.approve_ask(ahau_core::approve::UPDATE, arg),
                    Some(Choice::UpdateRestart) => {
                        if !ferros_sys::update::restart(cap(self.grants, S_SETTINGS)) {
                            console(self.grants, b"map: update: the kernel did not take the restart (no update written, or nobody present)\n");
                        }
                    }
                    Some(Choice::Version) => {
                        // WHY the stop at twelve: the count means nothing past it, and held there an endless run of taps cannot wrap the u8 back under the hint.
                        if self.taps < DEV_TAPS {
                            self.taps += 1;
                        }
                        // The twelfth tap on a release build: Developer is a page from now on, kept in the vault. Under its "require attest" guard, an approve on the attest screen first (`developer_on` once the kernel says it was approved).
                        if self.taps == DEV_TAPS && !DEV && !self.dev {
                            if self.guard_on(ahau_core::approve::guard::DEVELOPER) {
                                self.dev_asked = true;
                                self.approve_ask(ahau_core::approve::DEVELOPER, 0);
                            } else {
                                self.developer_on();
                            }
                        }
                    }
                    // Attest with a tag: an add started (the next tag held to the device is kept, `tag_add_thread`), or the one waiting cancelled.
                    Some(Choice::TagAdd) => {
                        if TAG_ADD.load(core::sync::atomic::Ordering::Acquire) != 0 {
                            self.tag_stop();
                        } else {
                            self.tag_adds += 1;
                            self.tag_said = 0;
                            TAG_ADD.store(self.tag_adds, core::sync::atomic::Ordering::Release);
                            ferros_sys::wake(&TAG_ADD, 1);
                        }
                    }
                    // A kept tag forgotten (one tap: nothing of the identity goes with it, and the tag can be kept again): the person's, from their list and so from every device of theirs; this device's own, here (`tag_list_thread`, fgtw op 44).
                    Some(Choice::TagRemove(i)) => {
                        // WHY `get`: the rows are `tag_list_thread`'s, read again between the draw that made this choice and the tap (an add or a forget on another device), so a row the tap names may be gone.
                        if let Some(t) = self.tag_rows.get(i as usize) {
                            tag_ask(Some((!t.mine as u8, t.name)));
                        }
                        self.tag_said = 0;
                    }
                    Some(Choice::Wifi(a)) => self.wifi_tap(a),
                    Some(Choice::Device(a)) => device::tap(a, sx, sy),
                    // A neighbour's title: that page, coming in from its side and settling as a swipe does.
                    Some(Choice::Link(k)) => {
                        // Connections' row: that link's own page, straight there.
                        self.show_page(LINKS[k as usize]);
                    }
                    Some(Choice::Switch(k)) => {
                        let off = ferros_sys::pref(ferros_sys::PREF_RADIOS_OFF) ^ (1 << k);
                        set(self, ferros_sys::PREF_RADIOS_OFF, off);
                    }
                    // A link's knob (docs/RADIO-CONTROLS.md): an action counts up, a value goes round its three choices (unset reads as the first).
                    Some(Choice::Knob(link, slot)) => {
                        use ferros_sys::control as ctl;
                        let cur = ferros_sys::controls(link as u64)[slot as usize];
                        let next = match (link as u64, slot as u64) {
                            // WHY the wrap: the driver acts on any change of the count, and from unset (all ones) it wraps to 0, which is a change too.
                            (ctl::CELLULAR, ctl::CELL_REREGISTER) => cur.wrapping_add(1),
                            _ => (if cur == ctl::UNSET { 0 } else { cur } + 1) % 3,
                        };
                        if !ferros_sys::control(cap(self.grants, S_SETTINGS), link as u64, slot as u64, next) {
                            console(self.grants, b"map: the kernel did not take the knob\n");
                        }
                    }
                    // The zone a quarter hour either way (zones are set in quarter hours).
                    Some(Choice::Zone(d)) => {
                        use ferros_sys::control as ctl;
                        let z = ferros_sys::zone() + d as i64 * 900;
                        // WHY the range: no zone lies west of UTC - 12 h or east of UTC + 14 h; a tap past either end does nothing.
                        if (-12 * 3600..=14 * 3600).contains(&z) && !ferros_sys::control(cap(self.grants, S_SETTINGS), ctl::CLOCK, ctl::CLOCK_ZONE, z as u64) {
                            console(self.grants, b"map: the kernel did not take the zone\n");
                        }
                    }
                    // The zone (docs/TIME.md): who rules, automatic or by hand, and the picker's levels; a zone picked or none closes it.
                    Some(Choice::ZoneFollow) => {
                        if let Some(st) = ferros_sys::zone::state() {
                            if !ferros_sys::zone::set_follow(cap(self.grants, S_SETTINGS), !st.follow) {
                                self.zone_note = Some(Msg::KernelDidNotTake);
                            }
                        }
                    }
                    // The language (SETTINGS.md): whose choice rules, and a language picked (the identity's while following it, else this device's).
                    Some(Choice::LangFollow) => {
                        if !ferros_sys::lang::set_follow(cap(self.grants, S_SETTINGS), !ferros_sys::lang::follows()) {
                            self.zone_note = Some(Msg::KernelDidNotTake);
                        }
                    }
                    Some(Choice::Lang(i)) => self.lang_choose(Lang::from_index(i)),
                    Some(Choice::ZoneAuto(auto)) => {
                        if let Some(st) = ferros_sys::zone::state() {
                            let id = st.ruling().1;
                            self.zone_choose(auto, id.as_bytes());
                        }
                    }
                    Some(Choice::ZonePicker) => {
                        self.zone_pick = ZonePick::load();
                        if self.zone_pick.is_none() {
                            self.zone_note = Some(Msg::NoZonesYet);
                        }
                        self.scroll = 0;
                    }
                    Some(Choice::ZoneBack) => {
                        match self.zone_pick.as_mut() {
                            Some(p) if p.region.is_some() => p.region = None,
                            _ => self.zone_pick = None,
                        }
                        self.scroll = 0;
                    }
                    Some(Choice::ZoneRegion(r)) => {
                        if let Some(p) = self.zone_pick.as_mut() {
                            p.region = Some(r as usize);
                        }
                        self.scroll = 0;
                    }
                    Some(c @ (Choice::ZoneCity(_) | Choice::ZoneNone)) => {
                        let id: Vec<u8> = match (c, self.zone_pick.as_ref()) {
                            (Choice::ZoneCity(k), Some(p)) => p.id(k as usize).as_bytes().to_vec(),
                            _ => Vec::new(),
                        };
                        // Picked by hand: the choice keeps whether it is automatic (the zone picked then stands in until one is found).
                        let auto = ferros_sys::zone::state().is_some_and(|s| s.ruling().0);
                        self.zone_choose(auto, &id);
                        self.zone_pick = None;
                        self.scroll = 0;
                    }
                    Some(Choice::Picker) => {
                        // Up: scrolled so the open page's title stands in the middle of the band, as near as the list's ends allow. Away: the page as it was.
                        self.picker = !self.picker;
                        self.fling = 0.;
                        if self.picker {
                            let (pitch, _, max) = self.picker_metrics();
                            let (_, top, bottom) = self.bands();
                            // WHY the bounds: the list scrolls only from its first title to its last; past them there is nothing to show.
                            self.pick_scroll = (self.picker_layout().0[self.page] - (bottom - top - pitch) / 2).clamp(0, max);
                        }
                    }
                    // An answer turned over on a kist's card or the Permissions page (never answered reads as off: one tap turns it on): kept in the person's list, and the kist, if running, killed and launched again with it.
                    // The list read again with its circles (`refresh_circles`, never the list alone, which could leave the deck a circle for a kist gone), and the kist found again by its identity: its place in the list may have moved.
                    Some(Choice::Answer(ki, j)) => {
                        let who = self.kists.kists.get(ki as usize).map(|k| (k.developer, k.option));
                        self.refresh_circles();
                        let ki = who.and_then(|(d, o)| self.kists.kists.iter().position(|k| k.developer == d && k.option == o));
                        if let Some((ki, w)) = ki.and_then(|ki| self.kists.kists[ki].wants.get_mut(j as usize).map(|w| (ki, w))) {
                            let on = !w.answer.is_some_and(|a| a.0);
                            w.answer = Some((on, ferros_detail::eagle_now()));
                            // A yes goes live (docs/KISTS.md "Asking at use"): a running kist that listens for its rights' bell has the slot filled under it, nothing killed. A no, or a yes to a kist that does not listen (it reads its slots once, at its start), is kill and relaunch as before.
                            if self.save_kists() && !(on && self.grant(ki)) {
                                self.relaunch(ki);
                            }
                        }
                    }
                    // A kist's or a puck's "may ask me again" turned over on its card: kept in the person's list with when they chose, so their space carries it to every device of theirs (ferros_space). Nothing is relaunched: it changes no right the kist holds, only whether a refused one may be asked for again.
                    // The list read again first and the kist found again by its identity, as an answer's (`Choice::Answer`).
                    Some(Choice::AskAgain(ki)) => {
                        let who = self.kists.kists.get(ki as usize).map(|k| (k.developer, k.option));
                        self.refresh_circles();
                        if let Some(ki) = who.and_then(|(d, o)| self.kists.kists.iter().position(|k| k.developer == d && k.option == o)) {
                            let on = !self.kists.kists[ki].asks_again();
                            let again = (on, ferros_detail::eagle_now());
                            let (developer, option, name) = (self.kists.kists[ki].developer, self.kists.kists[ki].option, self.kists.kists[ki].name.clone());
                            if self.save_again(&developer, &option, again) {
                                self.kists.kists[ki].again = Some(again);
                                let mut l = Line::new();
                                l.s("map: ");
                                l.s(&name);
                                l.s(if on { " may ask again for a refused right\n" } else { " may not ask again for a refused right\n" });
                                console(self.grants, l.as_str().as_bytes());
                            }
                        }
                    }
                    // A kist's Unstow: its sheet, in the card's place, at its top, at the design's defaults; what it kept for itself counted by the stower meanwhile (stower.rs `size_ask`, drawn when it comes).
                    Some(Choice::Unstow(k)) => self.unstow_sheet(k as usize),
                    Some(Choice::UnstowKeep(r)) => {
                        if let Some(s) = self.sheet.as_mut() {
                            match r {
                                SHEET_DATA => s.keep_data = !s.keep_data,
                                SHEET_MADE => s.keep_made = !s.keep_made,
                                _ => s.keep_answers = !s.keep_answers,
                            }
                        }
                    }
                    Some(Choice::UnstowFrom(here)) => {
                        if let Some(s) = self.sheet.as_mut() {
                            s.here_only = here;
                        }
                    }
                    Some(Choice::UnstowCancel) => {
                        self.sheet = None;
                        self.scroll = 0;
                    }
                    // The sheet's Unstow, the second tap: a running kist stopped first (init's OP_STOP, one shot dead), so nothing writes its domain while it goes; then the stower's op 4 with the person's choices; its notes cleared here (docs/NOTIFY.md "Seen": nothing is left to open them). The card goes when the job is done (here only: when the list read again leaves it off this device), and the sheet with it.
                    Some(Choice::UnstowGo) => {
                        let sh = self.sheet.take();
                        if let Some((sh, kist)) = sh.and_then(|sh| self.kists.kists.iter().find(|k| k.capsule == sh.capsule).cloned().map(|k| (sh, k))) {
                            if self.kist_state(&kist.capsule).is_some_and(|s| s.0 == Msg::Running) {
                                let mut m = [0u8; 33];
                                m[0] = ferros_kist::launch::OP_STOP;
                                m[1..].copy_from_slice(&kist.capsule);
                                let mut r = [0u8; 1];
                                let n = call(cap(self.grants, S_LAUNCH), &m, &mut r);
                                if n == ferros_sys::ERR || n < 1 || (r[0] != ferros_kist::launch::STOPPED && r[0] != ferros_kist::launch::NOT_RUNNING) {
                                    console(self.grants, b"map: init did not stop the kist before its unstow\n");
                                }
                            }
                            let mut m = [0u8; 66];
                            m[0] = 4;
                            m[1..33].copy_from_slice(&kist.developer);
                            m[33..65].copy_from_slice(&kist.option);
                            m[65] = !sh.keep_data as u8 | ((!sh.keep_answers && !sh.here_only) as u8) << 1 | (sh.here_only as u8) << 2;
                            if stower::ask(self.grants, &m) != Some(0) {
                                console(self.grants, b"map: the stower did not take the unstow\n");
                            } else {
                                ferros_sys::notify::seen(cap(self.grants, S_SETTINGS), &kist.capsule, ferros_sys::notify::ALL, false);
                            }
                        }
                        self.scroll = 0;
                    }
                    // The card's clear: the first tap arms it; the second stops a running kist first (init's OP_STOP, one shot dead, so nothing writes its domain while it goes; the stower does not check), then the stower's op 11. It is not started again: that is the person's.
                    // WHY the `get`: the place is the drawn row's, and the list may have been read again since that frame; a row no longer there is a tap on nothing.
                    Some(Choice::Clear(k)) => {
                        if let Some(kist) = self.kists.kists.get(k as usize).cloned() {
                            if self.clear_armed != Some(kist.capsule) {
                                self.clear_armed = Some(kist.capsule);
                            } else {
                                self.clear_armed = None;
                                if self.kist_state(&kist.capsule).is_some_and(|s| s.0 == Msg::Running) {
                                    let mut m = [0u8; 33];
                                    m[0] = ferros_kist::launch::OP_STOP;
                                    m[1..].copy_from_slice(&kist.capsule);
                                    let mut r = [0u8; 1];
                                    let n = call(cap(self.grants, S_LAUNCH), &m, &mut r);
                                    if n == ferros_sys::ERR || n < 1 || (r[0] != ferros_kist::launch::STOPPED && r[0] != ferros_kist::launch::NOT_RUNNING) {
                                        console(self.grants, b"map: init did not stop the kist before its clear\n");
                                    }
                                }
                                let mut m = [0u8; 65];
                                m[0] = 11;
                                m[1..33].copy_from_slice(&kist.developer);
                                m[33..65].copy_from_slice(&kist.option);
                                if stower::ask(self.grants, &m) != Some(0) {
                                    console(self.grants, b"map: the stower did not take the clear\n");
                                }
                            }
                        }
                    }
                    // A row on the Deck: its card, at its top; Back: the list, at its top.
                    Some(Choice::Card(k)) => self.card_open(k as usize),
                    // The People page's add: the keyboard (the attest screen's, as the Fleet page's words) asks for their handle, then a name (fgtw op 15 [2]); how it ended comes back on the page.
                    Some(Choice::PersonAdd) => {
                        people_ask(&[15, 2]);
                    }
                    // A person removed in two taps: the first arms the row, the second asks the identity service (op 26), which removes them from every device of the person's.
                    Some(Choice::PersonRemove(i)) => {
                        let ps = people_now();
                        if self.person_armed == Some(i) && (i as usize) < ps.n() {
                            self.person_armed = None;
                            let mut m = [26u8; 33];
                            m[1..].copy_from_slice(&ps.rows[i as usize].hp);
                            people_ask(&m);
                        } else {
                            self.person_armed = Some(i);
                        }
                    }
                    // A kist's people all or chosen (op 28), and a person picked for it or not (op 29); the card follows what the service then says.
                    Some(Choice::PeopleAll(ki, all)) => {
                        if let Some(kist) = self.kists.kists.get(ki as usize) {
                            let mut m = [28u8; 66];
                            m[1..33].copy_from_slice(&kist.developer);
                            m[33..65].copy_from_slice(&kist.option);
                            m[65] = all as u8;
                            people_ask(&m);
                        }
                    }
                    Some(Choice::PersonPick(ki, i)) => {
                        let cp = card_people();
                        if let Some(kist) = self.kists.kists.get(ki as usize).filter(|_| (i as usize) < cp.n()) {
                            let mut m = [29u8; 98];
                            m[1..33].copy_from_slice(&kist.developer);
                            m[33..65].copy_from_slice(&kist.option);
                            m[65..97].copy_from_slice(&cp.rows[i as usize].hp);
                            m[97] = !cp.rows[i as usize].picked as u8;
                            people_ask(&m);
                        }
                    }
                    Some(Choice::CardBack) => {
                        self.card = None;
                        self.scroll = 0;
                    }
                    Some(Choice::PandokOpen) => {
                        self.pandok_open = true;
                        self.scroll = 0;
                        self.pandok_icons();
                    }
                    Some(Choice::PandokBack) => {
                        self.pandok_open = false;
                        self.scroll = 0;
                    }
                    // A kist's Stop, its card's or its row's (targets.rs `stop`: init's OP_STOP at once); the kists' bell rings as it ends, and its state follows on the card and its circle (`kists_rang`).
                    Some(Choice::UnstowAsk(k)) => {
                        let said = self.unstow_ask(k as usize + 1);
                        console(self.grants, said.as_bytes());
                        console(self.grants, b"\n");
                    }
                    Some(Choice::Stop(k)) => {
                        let said = self.stop(k as usize);
                        console(self.grants, said.as_bytes());
                        console(self.grants, b"\n");
                    }
                    // A kist's "follow development builds" turned over, kept in the vault at once (`map.follow`): the card's Update and the pandok follow it from the next frame.
                    Some(Choice::Follow(k)) => {
                        // WHY `get`: the place is the last frame's; the list may have moved since (another device's unstow thru the space).
                        if let Some(t) = self.kists.kists.get(k as usize).map(|k| k.thing()) {
                            match self.follow.iter().position(|x| *x == t) {
                                Some(i) => {
                                    self.follow.remove(i);
                                }
                                None => self.follow.push(t),
                            }
                            if !ferros_kept::map::follow(&self.follow, ferros_sys::eagle_now()).is_some_and(|doc| ferros_sys::store_set(cap(self.grants, S_STORE), ferros_kept::map::FOLLOW_KEY, &doc)) {
                                console(self.grants, b"map: the vault did not take map.follow\n");
                            }
                        }
                    }
                    // Stow or update the directory's kist: the stower fetches, checks and seals it, and the page shows each stage as its doorbell rings.
                    Some(Choice::StowListed(d)) => {
                        if let Some(row) = self.stower.dir.get(d as usize) {
                            let mut m = [0u8; 33];
                            m[0] = 3;
                            m[1..].copy_from_slice(&row.capsule);
                            if stower::ask(self.grants, &m) != Some(0) {
                                console(self.grants, b"map: the stower did not take the stow\n");
                            }
                        }
                    }
                    // The person's answer to a kist offered over USB: the stower stows it in their list or drops it, and the host that offered it hears which (docs/KISTS.md "Stowing").
                    Some(Choice::Stow(stow)) => {
                        if let Some(o) = self.stower.offer.as_ref() {
                            let mut m = [0u8; 34];
                            m[0] = 5;
                            m[1..33].copy_from_slice(&o.capsule);
                            m[33] = stow as u8;
                            if stower::ask(self.grants, &m) != Some(0) {
                                console(self.grants, b"map: the stower did not take the answer to the offer\n");
                            }
                        }
                    }
                    Some(Choice::Default(r)) => {
                        // With its circles, as every read of the list (`refresh_circles`).
                        self.refresh_circles();
                        self.kists.defaults ^= 1 << r;
                        self.save_kists();
                    }
                    Some(Choice::AskWant(j)) => self.ask ^= 1 << j,
                    // The question answered: every asked want it showed gets the switch's answer, kept for the person (asked once, ever); then the circle closes and init launches the kist.
                    Some(Choice::AskGo) => {
                        if let View::Open(i) = self.view {
                            let ask = self.ask;
                            let now = ferros_detail::eagle_now();
                            if let Some(k) = i.checked_sub(1).and_then(|k| self.kists.kists.get_mut(k)) {
                                for (j, w) in k.wants.iter_mut().enumerate() {
                                    if w.due_at_launch() {
                                        w.answer = Some((ask >> j & 1 == 1, now));
                                    }
                                }
                            }
                            if self.save_kists() {
                                let to = self.back.take().unwrap_or_else(|| self.deck_fit());
                                self.leaving = true;
                                self.fly(to);
                                self.launch(i);
                            }
                        }
                    }
                    Some(Choice::Pick(p)) => {
                        self.page = p as usize;
                        self.page_dx = 0;
                        self.scroll = 0;
                        self.fling = 0.;
                        self.spring = None;
                        self.picker = false;
                    }
                    Some(Choice::Page(k)) => {
                        self.page = self.wrap(self.page as isize + k as isize);
                        self.page_dx += k as i64 * self.w;
                        self.scroll = 0;
                        self.fling = 0.;
                        self.spring = None;
                        self.settling = true;
                        self.frame_seen = None;
                    }
                    None => {}
                }
                self.draw();
            }
            _ => {}
        }
    }
}

/// "map: numbers in <base>", with two seconds written in it, in words (the console is a terminal surface).
fn say_base(grants: u64, code: u8) {
    let mut out = Line::new();
    let f = ferros_sys::numbers(Style::Words);
    let _ = write!(out, "map: numbers in {:?} (G#{:02X}); two seconds reads ", f.base, code);
    let _ = tatau::duration_ns(&mut out, f, 2_000_000_000, 1);
    out.s("\n");
    console(grants, out.as_str().as_bytes());
}

#[unsafe(no_mangle)]
pub extern "C" fn payload_main(grants: u64, input: u64, input_len: u64) -> ! {
    // The circles' labels are `&'static str`, absolute addresses fixed at link time; linked position-independent, they are relocations this applies before anything reads them. Without it the first label read faulted at its link-time address, G#D9B (2026-10-21).
    unsafe { ferros_sys::relocate() };
    // The heap: the zeroed tail the kernel maps past .bss (`entry!(…, grows HEAP_CEILING)`) and the arc's slack, then what the arc grows by.
    #[cfg(target_arch = "aarch64")]
    unsafe extern "C" {
        static __image_end: u8;
    }
    // A WebAssembly module's data ends at the linker's `__heap_base`: the same place by its own name.
    #[cfg(target_arch = "wasm32")]
    unsafe extern "C" {
        #[link_name = "__heap_base"]
        static __image_end: u8;
    }
    unsafe { ALLOC.init((&raw const __image_end) as usize, input as usize, input_len as usize) };
    // The deck's start by part, to the console with "deck drawn" (2026-11-12, measuring attest to the deck): [the display's size, the person's kists read, the places kept, the scene sent, the view kept, the first draw], counter ticks at each end.
    let mut t_start = [now(); 7];
    let display = cap(grants, S_DISPLAY);
    let touch = cap(grants, S_TOUCH);
    let mut r = [0u8; ferros_sys::touch::REPLY];

    // The panel's size, from the display server.
    // The panel's rate (display op 7 alone): the tuned frame in its frames (`FRAME`), so every motion keeps the feel tuned at 60.
    let hz = {
        let mut h = [0u8; 4];
        if call(display, &[7], &mut h) >= 1 && h[0] >= 60 { h[0] as u32 } else { 60 }
    };
    FRAME.store((60. / hz as f64).to_bits(), core::sync::atomic::Ordering::Relaxed);
    FRAME_TICKS.store((ferros_sys::freq() as f64 / hz as f64).to_bits(), core::sync::atomic::Ordering::Relaxed);
    if call(display, &[5], &mut r) < 4 {
        console(grants, b"map: no display server\n");
        ferros_sys::exit(1);
    }
    let (w, h) = (u16::from_le_bytes([r[0], r[1]]) as i64, u16::from_le_bytes([r[2], r[3]]) as i64);
    t_start[1] = now();

    // The circles: settings, then a kist circle for each kist the person stowed (their list, `kists.list`; none readable, none shown), sized by share and placed once.
    let kists = ferros_kist::store::read_here(cap(grants, S_KIST_LIST)).unwrap_or_default();
    t_start[2] = now();
    // Settings, then a circle for every kist the person stowed: as many as there are (until 2026-12-03 at most 16, and kists past them got no circle).
    let n = 1 + kists.kists.len();
    let mut map = Map {
        grants,
        display,
        w,
        h,
        deck: Deck::default(),
        kept: deck::Kept::default(),
        icons: read_icons(grants),
        icon_slots: Vec::new(),
        cam: Cam { x: 0, y: 0, z: 1 << 16, c: ONE, s: 0 },
        view: View::Map,
        rows: Vec::new(),
        page: 0,
        page_dx: 0,
        scroll: 0,
        fling: 0.,
        fling_res: 0.,
        panned: false,
        speed: gesture::Speed::new(),
        ghosts: [None; gesture::SLOTS],
        thrown: Vec::new(),
        owed: core::cell::RefCell::new(None),
        trail_at: alloc::vec::Vec::new(),
        trail_xy: alloc::vec::Vec::new(),
        trail_n: 0,
        page_h: [0; PAGES.len()],
        log: Vec::new(),
        log_follow: true,
        swipe: 0,
        hold: gesture::Hold::new(),
        grip: Grip { drift: (0., 0.), dx: 0, row: 0., y: 0., scale: 0. },
        drift: (0., 0.),
        dragging: false,
        land: (0, 0),
        spring: None,
        settling: false,
        frame_seen: None,
        flight_trace: alloc::string::String::new(),
        cam_said: None,
        taps: 0,
        dev: false,
        follow: Vec::new(),
        hit_view: false,
        fade_view: false,
        perm_snap: None,
        frames_on: false,
        channels: 7,
        fleet: Fleet::new(),
        target: None,
        flight: None,
        back: None,
        leaving: false,
        puck_view: None,
        seeded: None,
        fade: 0.,
        fast: false,
        fast_scenes: false,
        plane_drawn: None,
        launching: None,
        page_cam: None,
        touching: false,
        picker: false,
        pick_scroll: 0,
        fleet_hold: true,
        fleet_bind_asked: false,
        fleet_retell: false,
        scale_live: None,
        pressed: None,
        slide: None,
        knob: None,
        app_front: false,
        landed_front: false,
        recent: alloc::vec::Vec::new(),
        front_kist: None,
        display_frames: 0,
        undo: undo::Undo::default(),
        escape_sent: None,
        travel: None,
        pucks_up: alloc::vec::Vec::new(),
        kists,
        ask: 0,
        zone_pick: None,
        zone_note: None,
        stower: stower::Stower::default(),
        gps_claimed: false,
        gps_fix: None,
        tag_rows: Vec::new(),
        tag_ready: false,
        tag_said: 0,
        wifi: wifi::Picker::new(),
        tests: devtest::Tests::new(),
        sound_nodes: Vec::new(),
        sound_focus: None,
        again: false,
        tag_adds: 0,
        person_armed: None,
        #[cfg(not(ferros_production))]
        android_armed: false,
        dev_asked: false,
        #[cfg(not(ferros_production))]
        recovery_armed: false,
        card: None,
        pandok_open: false,
        pandok_held: Vec::new(),
        sheet: None,
        clear_armed: None,
        sheet_size: None,
        asked: None,
        fault: None,
        stopped: alloc::vec::Vec::new(),
        absent: alloc::vec::Vec::new(),
        puck_pending: None,
        kists_ready: false,
        drop: targets::Drop::default(),
        pucks_held: alloc::vec::Vec::new(),
        kists_read: 0,
        ticket: None,
        ticket_at: (0, 0),
        qcard: None,
        qcard_serial: 0,
        qcard_press: None,
        qcards_seen: 0,
        live: None,
        ended: alloc::vec::Vec::new(),
        waiting: alloc::vec::Vec::new(),
        sent: Vec::new(),
        sent_pie: Vec::new(),
        notes: Vec::new(),
        notes_read: 0,
        notes_due: None,
        rest: Cam { x: 0, y: 0, z: Z_ONE, c: ONE, s: 0 },
        tapped: Vec::new(),
        helm_sent: (0, 0, 0),
        questions: Vec::new(),
        live_note: None,
        live_kist: None,
        live_words: None,
        notices_shown: Vec::new(),
        opening: None,
        open_pending: None,
    };
    // The circles sized by share and laid by the seeded fit, once; the places kept by hand win below (`load_places_near`).
    map.deck = map.fresh_deck(n);
    {
        let rs: Vec<i64> = map.deck.circles.iter().map(|c| c.r).collect();
        let (mut xs, mut ys) = (alloc::vec![0i64; n], alloc::vec![0i64; n]);
        place(&rs, &mut xs, &mut ys);
        for (c, (x, y)) in map.deck.circles.iter_mut().zip(xs.iter().zip(&ys)) {
            c.at = deck::At { x: x << 8, y: y << 8 };
        }
    }
    // A map starting knows no app in front: any app of a display that started with it (the restart of both) hears it is behind, and is brought back by a tap on its circle (display op 80; a display that never restarted has none waiting, and answers nothing).
    {
        let mut r = [0u8; 1];
        call(map.display, &[OP_WINDOWS_STOOD, 0, 0], &mut r);
    }
    // The display's hit map view as it stands (op 58, ask), for the Developer page's switch: a map started again finds it as it was left. On every build since 2026-11-18 (the page is there after the twelve taps in a release build).
    {
        let mut r = [0u8; 4];
        map.hit_view = call(map.display, &[58, 3], &mut r) >= 2 && r[0] == 0 && r[1] == 1;
        // The fade view as it stands (op 101, ask), as the hit map's.
        map.fade_view = call(map.display, &[101, 3], &mut r) >= 2 && r[0] == 0 && r[1] == 1;
    }
    if DEV {
        let mut r = [0u8; 4];
        // The panel's channels and the look as the display has them (ops 59 and 60, ask): a map started again finds them as they were left.
        if call(map.display, &[63, 0x80], &mut r) >= 2 && r[0] == 0 {
            map.channels = r[1];
        }
        if call(map.display, &[64, 0], &mut r) >= 2 && r[0] == 0 && r[1] == 1 {
            LOOK.store(false, Ordering::Relaxed);
        }
    }
    // The frame counter as the display has it (op 72, ask), on every build: a map started again finds it as it was left.
    {
        let mut r = [0u8; 4];
        map.frames_on = call(map.display, &[72, 3], &mut r) >= 2 && r[0] == 0 && r[1] == 1;
    }
    let kept = map.load_places_near();
    t_start[3] = now();
    // Whatever the vault held, no two circles start overlapping (places kept before circles pushed each other could).
    map.push_apart(None);
    if kept > 0 {
        let mut l = Line::new();
        let _ = write!(l, "map: {kept} circle(s) where the owner put them\n");
        console(grants, l.as_str().as_bytes());
    }
    // A picture a map before this one left in the display (it ended on the Device page) is let go (device.rs).
    device::drop_picture(map.display);
    map.send_scene();
    map.cam = map.deck_fit();
    t_start[4] = now();
    if map.load_view() {
        console(grants, b"map: the view as it was left\n");
    }
    t_start[5] = now();
    // Developer, once the twelve taps made it a page (release builds; always one on development builds).
    map.dev = map.read_small(b"dev").ok().flatten().and_then(|d| ferros_kept::map::read_developer(&d)) == Some(true);
    // Developer mode for the stower (docs/KISTS.md "Stowing", auto-stow): its watcher says it at the stower's first answer.
    stower::DEVELOPER.store(DEV || map.dev, core::sync::atomic::Ordering::Release);
    map.follow = map.read_follow();
    let mut saved_view = map.cam;
    // The deck's resting view starts as the view it was left at.
    map.rest = map.cam;
    // A development build can start arrived at a circle, its page open, without a finger: FERROS_MAP_START=o<n> (circle n).
    if let Some(v) = option_env!("FERROS_MAP_START").map(str::as_bytes) {
        if v.len() == 2 && (v[1] as usize).wrapping_sub(b'0' as usize) < map.deck.n() {
            let i = (v[1] - b'0') as usize;
            map.cam = map.at(i);
            map.view = View::Open(i);
            map.fade = 1.;
        }
        // FERROS_MAP_START=swipe: the settings open, and the synthetic finger (below) swipes across them, for timing the open circle's frames with no one at the panel.
        // FERROS_MAP_START=picker: the same with the page picker up, the synthetic finger scrolling its list.
        if v == b"swipe" || v == b"picker" {
            map.picker = v == b"picker";
            map.cam = map.at(0);
            map.view = View::Open(0);
            map.fade = 1.;
        }
    }
    map.draw();
    t_start[6] = now();
    // A development build can time the frame loop without a finger (FERROS_MAP_START=bench): 32 frames of a pinch with a twist, then 32 of a pan, each the whole round trip to the display server; the averages to the console, then the camera back at rest.
    // FERROS_MAP_START=ipc: the bare cost of a round trip to each server (64 trivial calls each: display info, touch info).
    if option_env!("FERROS_MAP_START") == Some("ipc") {
        for (name, ep, op) in [("display", display, 5u8), ("touch", touch, 2u8)] {
            let t0 = now();
            let mut worst = 0u64;
            for _ in 0..64 {
                let t = now();
                call(ep, &[op], &mut r);
                worst = worst.max(ferros_sys::us_since(t));
            }
            let mut l = Line::new();
            let _ = write!(l, "map: ipc {name}: {} us a round trip, worst {} us\n", ferros_sys::us_since(t0) / 64, worst);
            console(grants, l.as_str().as_bytes());
        }
    }
    if option_env!("FERROS_MAP_START") == Some("bench") {
        let home = map.cam;
        for (name, pinch) in [("pinch+twist", true), ("pan", false)] {
            let t0 = now();
            for k in 0..32i64 {
                if pinch {
                    map.cam.z = map.cam.z * 1030 / 1000;
                    let (c, sn) = (map.cam.c * 16364 / ONE - map.cam.s * 572 / ONE, map.cam.s * 16364 / ONE + map.cam.c * 572 / ONE);
                    map.cam.c = c;
                    map.cam.s = sn;
                } else {
                    map.cam.x += 7 << 8;
                    map.cam.y += (k & 3) << 8;
                }
                map.draw();
            }
            let us = ferros_sys::us_since(t0) / 32;
            let mut l = Line::new();
            let _ = write!(l, "map: bench {name}: {} us a frame ({} fps)\n", us, 1_000_000 / us.max(1));
            console(grants, l.as_str().as_bytes());
            map.cam = home;
        }
        map.draw();
    }
    // FERROS_MAP_START=zoom (development, measuring the scene while it grows): two seconds after start, 128 display frames (held four seconds at the largest, for a capture) of a pinch with a twist from the deck's view, the settings circle and its mark growing past the screen, each frame drawn moving and paced by the panel (op 24), then the view back at rest; the frames the panel showed to the console.
    if matches!(option_env!("FERROS_MAP_START"), Some("zoom") | Some("zoomcrowd")) {
        // zoomcrowd: with the crowd's 200 circles too (a busy screen drawn whole every frame).
        if option_env!("FERROS_MAP_START") == Some("zoomcrowd") {
            map.crowd(200);
        }
        sleep_until(now() + 2 * freq());
        let home = map.cam;
        map.touching = true;
        let mut fr = [0u8; 4];
        call(display, &[24], &mut fr);
        let (t0, f0) = (now(), u32::from_le_bytes(fr));
        for k in 0..128i64 {
            // At the largest, held four seconds (the frame drawn moving stays on the screen), for a capture.
            if k == 64 {
                sleep_until(now() + 4 * freq());
            }
            let grow = if k < 64 { 1016 } else { 1000_000 / 1016 };
            map.cam.z = map.cam.z * grow / 1000;
            let (c, sn) = (map.cam.c * 16380 / ONE - map.cam.s * 286 / ONE, map.cam.s * 16380 / ONE + map.cam.c * 286 / ONE);
            map.cam.c = c;
            map.cam.s = sn;
            map.draw();
            call(display, &[24], &mut fr);
        }
        let ms = ferros_sys::us_since(t0) / 1000;
        let frames = u32::from_le_bytes(fr).wrapping_sub(f0);
        let mut l = Line::new();
        let _ = write!(l, "map: zoom 128 draws in {ms} ms, {frames} frames on the panel\n");
        console(grants, l.as_str().as_bytes());
        map.touching = false;
        map.cam = home;
        map.draw();
    }
    {
        let us = |a: u64, b: u64| (b - a) * 1_000_000 / freq();
        let mut l = Line::new();
        let _ = write!(l, "map: deck drawn {} us after start (display {}, kists list {}, places {}, scene {}, view {}, draw {} us); a tap on a circle opens it\n", us(t_start[0], t_start[6]), us(t_start[0], t_start[1]), us(t_start[1], t_start[2]), us(t_start[2], t_start[3]), us(t_start[3], t_start[4]), us(t_start[4], t_start[5]), us(t_start[5], t_start[6]));
        console(grants, l.as_str().as_bytes());
    }
    // FERROS_MAP_START=crowd: 200 more circles in the display's scene only (never the vault), for timing a busy deck.
    if option_env!("FERROS_MAP_START") == Some("crowd") {
        let placed = map.crowd(200);
        let mut l = Line::new();
        let _ = write!(l, "map: crowd of {} circles added\n", placed);
        console(grants, l.as_str().as_bytes());
        map.draw();
    }
    if let Some(mode) = option_env!("FERROS_MAP_START") {
        let mut l = Line::new();
        let _ = write!(l, "map: dev start mode {mode}\n");
        console(grants, l.as_str().as_bytes());
    }
    // The device's number base, as every app reads it (SETTINGS.md): logged now and whenever it changes, which is the proof the preference reaches a running process.
    let mut base = ferros_sys::device_base();
    say_base(grants, base);
    // The settings choice's answer last taken (`CHOICE_DONE`).
    let mut choice_seen = 0u64;
    let mut theme_seen = ferros_sys::pref(ferros_sys::PREF_THEME);
    let mut scale_seen = ferros_sys::pref(ferros_sys::PREF_SCALE);
    let mut white_seen = ferros_sys::pref(ferros_sys::PREF_WHITE);
    let mut unlock_boot_seen = ferros_sys::pref(ferros_sys::PREF_UNLOCK_AT_BOOT);
    // The Android page's state as last drawn (allowed, accepted, and Android's recovery request waiting): it changes under the keyboard (the disclaimer's agreement) and from the bridge.
    #[cfg(not(ferros_production))]
    let mut android_seen = u64::MAX;
    // "Allow unlocking" as the Security page was last drawn with it.
    let mut unlocking_seen: Option<bool> = None;
    // Device remote control as the Security page last drew it (the kernel changes it after an approve's attest, and turns it off when the device is newly bound).
    let mut control_seen = false;
    // The About page's update rows as last drawn: the phase and the MiB taken (`update_seen` below).
    let mut update_seen: (u8, u64) = (0, 0);
    // The guards and the charge cap as their pages were last drawn with them.
    // Whether a person was present at the last pass (the Deck button follows a change).
    let mut present_seen = true;
    let mut guards_seen = (u64::MAX, 0u64);

    // The previous frame's held contacts, by contact id: present, x, y.
    let mut prev = [(false, 0i64, 0i64); 16];
    // The touch session: from the first finger down to the last one up.
    let mut down = false;
    // Where the first finger of the session last was, for a tap on the permission card.
    let mut qcard_at = (0i64, 0i64);
    // The fingers held at the last pass, a bit each by its id (the ids are 0 to 15): a finger landing or lifting is an edge of the deck's undo (undo.rs).
    let mut fingers_was = 0u16;
    let mut most = 0usize;
    let mut moved = false;
    // A session that began on one of the helm's corner circles (the display's op 41: 8 deck, 9 back; 0 none), and where its first finger is now: the system's gesture, never a pan (owner, 2026-11-07: from the deck circle to the centre and let go, full screen on or off).
    let mut corner = 0u8;
    let mut corner_at = (0i64, 0i64);
    // Where that finger landed, and whether the corner has acted this touch.
    let mut corner_from = (0i64, 0i64);
    let mut corner_done = false;
    // Whether the helm's finger went further than a roll from where it landed (`HELM_ROLL`): then its lift is no tap.
    let mut corner_far = false;
    // Measuring (owner, 2026-11-18, on the 8a: "the swipe in from corner gestures don't like to register"): a helm session's furthest travel inward and its travel across then, said as it ends with what the tests made of it.
    let mut corner_best = (0f64, 0f64);
    // Two fingers on back and deck together (the screenshot's pair, every build): 0 not looked at yet this touch, 1 they are, 2 they are not; and whether their slide up has taken the screenshot this touch.
    let mut pair = 0u8;
    let mut pair_done = false;
    // The quick row (quick.rs): its slide, physics, the rings' drags and the taps; and whether the session's finger landed in its doorway by the camera (a still tap there opens or shuts it).
    let mut qr = quick::Quick::new(display, grants, w, h);
    let mut quick_door = false;
    // A switch circle's drag down this touch (quick.rs `Flick`; the trial of 2026-12-12): a quick switch's or a console radio's.
    let mut flick = quick::Flick::default();
    let mut start = [(false, 0i64, 0i64); 16];
    // The circle the fingers hold, decided again whenever the number of moving fingers changes (one finger: the circle it started on; two: the circle both are inside), and for how many fingers it was decided.
    let mut grab: Option<usize> = None;
    let mut grab_n = 0usize;
    // A one-finger drag on the centred puck is the puck's own (display op 90; owner, 2026-11-28: "a drag is the puck's own only while it is centred, else it moves the puck as before"): its circle and the last point sent, from the drag's start to its lift.
    let mut puck_drag: Option<(usize, i64, i64)> = None;
    // Whether that drag began at the finger's landing, on a puck that hears presses (`PUCK_HEARS_PRESSES`): its lift is the puck's, no tap.
    let mut puck_press = false;
    // One when it is not known (the pass before rested or went another way round the loop).
    // The touch driver's time of the newest report a pass has seen, and the time the last pass's places were taken (None with no finger down): see `ticks_now`.
    let (mut report_was, mut stamp_was) = (0u64, None::<u64>);
    // Each finger's own speed on the glass, by its contact slot (gesture.rs `Speed`: its travel between touch reports over their own times): what it goes on at when it lifts from the plane (`Ghost`).
    let mut fspeed = [gesture::Speed::new(); gesture::SLOTS];
    let mut last_app_check = 0u64;
    // The bells as the pages were last drawn with them (BELLS), the radios' switches (preference 15) likewise, and the second the clock or About last drew (`tick`).
    let mut bells_seen = [0u64; ferros_sys::BELL_FACTS as usize + 1];
    // The console's bell as the Log page was last drawn with it, and whether the Log page was on show at the last pass (`log_follow`).
    let mut console_seen = 0u64;
    let mut log_open_seen = false;
    // The Log page's scroll as the last pass left it: moved since, the person scrolled it (the page's own landing on the end sets it too).
    let mut log_scroll_seen = 0i64;
    // Whether the console moved since the Log page last drew it.
    let mut log_moved = false;
    let mut radios_seen = ferros_sys::pref(ferros_sys::PREF_RADIOS_OFF);
    // The torch as last drawn: its answer and its four settings (preferences 42-45).
    const TORCH_PREFS: [u64; 4] = [ferros_sys::PREF_TORCH_LEVEL, ferros_sys::PREF_TORCH_STROBE, ferros_sys::PREF_TORCH_DUTY, ferros_sys::PREF_TORCH_TIMEOUT];
    let mut torch_seen = (quick::torch_now(), TORCH_PREFS.map(ferros_sys::pref));
    let mut tick_seen = 0i64;
    // The identity space's generation last read (payloads/fgtw op 17, through `fgtw_poller`).
    let mut space_seen = 0u32;
    // The departure waiting here last seen (its intent and the asking device's name), so the Fleet page opens once for each: a request answered clears it, so the same device asking again opens the page again.
    let mut ask_seen: Option<(u8, [u8; NAME_BYTES], usize)> = None;
    // The kist offered over USB last opened the Deck page on (docs/KISTS.md "Stowing").
    let mut offer_seen: Option<[u8; 32]> = None;
    // Whether the console was told that offer waits on an app in front (once an offer).
    let mut offer_held_said = false;
    // The copy of the identity service last taken (`fgtw_poller`'s sequence count).
    let mut fleet_seen = 0u32;
    // What of the Fleet page was on the glass at the last pass (`FLEET_PAGE`): 0 nothing, as `fleet_page_thread` tells fgtw at the start.
    let mut fleet_shown = 0u64;
    // The stower's copy last taken, the finished jobs in it (a kist stowed or unstowed: the circles follow), and whether the Deck page showed at the last pass (opening it reads the directory again).
    let (mut stower_seen, mut stower_done, mut kists_shown) = (0u32, 0u64, false);
    // The stower's deck generation the icon index was last read at (`refresh_icons`).
    let mut stower_deck = 0u32;
    // The sizer's answer last taken (stower.rs `size_take`).
    let mut size_seen = 0u32;
    // The Device page's worker's count last taken (device.rs `done`).
    let mut device_seen = 0u32;
    let mut keymark_seen = 0u32;
    // GPS's claims as the permissions and GPS pages were last drawn with them (CLAIMS_WORD, the kernel's doorbell): a change draws them again.
    let mut claims_seen = 0u64;
    // The Sound page's live levels as last drawn (sound.rs `pass`).
    let mut sound_seen = 0u64;
    // `gps_watch`'s copy last taken (its sequence count).
    let mut gps_seen = 0u32;
    // Whether the GPS page showed (with GPS on and the screen on) at the last pass: its claim follows it.
    let mut gps_shown = false;
    // Whether the NFC page showed last pass (its kept tags read as it comes, an add ended as it goes), and TAG_DONE as last taken.
    let mut nfc_shown = false;
    let mut tag_done_seen = 0u64;
    // The rows `tag_list_thread` last published, as taken.
    let mut tag_listed_seen = 0u64;
    let mut last_pass = now();
    let mut draw_us = 0u64;
    let mut move_us = 0u64;
    let mut last_ignored = 0u16;
    let mut push_us = 0u64;
    // The identity service's answers come from a thread of their own (`fgtw_poller`): the main loop never waits on fgtw.
    static mut POLL_STACK: [u8; 1 << 15] = [0; 1 << 15];
    ferros_sys::thread_spawn(fgtw_poller, unsafe { &mut *(&raw mut POLL_STACK) }, grants);
    // The add flow following the Fleet page (`fleet_page_thread`).
    static mut PAGE_STACK: [u8; 1 << 14] = [0; 1 << 14];
    ferros_sys::thread_spawn(fleet_page_thread, unsafe { &mut *(&raw mut PAGE_STACK) }, grants);
    // The person's copy written here, told to the identity service (`copy_bell_thread`).
    static mut COPY_STACK: [u8; 1 << 13] = [0; 1 << 13];
    ferros_sys::thread_spawn(copy_bell_thread, unsafe { &mut *(&raw mut COPY_STACK) }, grants);
    // The settings choices the identity rules, sent to the identity service (`choice_thread`).
    static mut CHOICE_STACK: [u8; 1 << 13] = [0; 1 << 13];
    ferros_sys::thread_spawn(choice_thread, unsafe { &mut *(&raw mut CHOICE_STACK) }, grants);
    // The People page's and the cards' requests to the identity service (`people_thread`).
    static mut PEOPLE_STACK: [u8; 1 << 14] = [0; 1 << 14];
    ferros_sys::thread_spawn(people_thread, unsafe { &mut *(&raw mut PEOPLE_STACK) }, grants);
    // The stower's doorbell (payloads/kists), for the Deck page: on a thread of its own, never on a timer.
    // WHY 2^16 and not the 2^14 it had: the image's own frames, summed over direct calls (objdump of the map at 8aab6b73), put the stower's deepest chain at 24352 bytes (`watch` 9424, then a developer's document read and verified by vsf), which ran 8 KiB under a 2^14 stack into the people thread's stack below it.
    // On the Pro, 2026-12-29, that ended the map: the people thread woke to a frame the stower had written over and read thru address 3.
    // A measure, not a proof: calls thru a pointer are not in the sum, and a stack in .data has nothing unmapped under it to fault at the thread that overruns.
    static mut STOWER_STACK: [u8; 1 << 16] = [0; 1 << 16];
    ferros_sys::thread_spawn(stower::watch, unsafe { &mut *(&raw mut STOWER_STACK) }, grants);
    // The unstow sheet's size of what a kist kept for itself (stower.rs `sizer`): asleep until a sheet opens.
    static mut SIZER_STACK: [u8; 1 << 14] = [0; 1 << 14];
    ferros_sys::thread_spawn(stower::sizer, unsafe { &mut *(&raw mut SIZER_STACK) }, grants);
    // The GPS driver's doorbell, for the GPS page (`gps_watch`): on a thread of its own, asleep while the page is not open.
    static mut GPS_STACK: [u8; 1 << 14] = [0; 1 << 14];
    ferros_sys::thread_spawn(gps_watch, unsafe { &mut *(&raw mut GPS_STACK) }, grants);
    // The NFC page's "add a tag" (`tag_add_thread`): asleep until an add starts.
    static mut TAG_STACK: [u8; 1 << 14] = [0; 1 << 14];
    ferros_sys::thread_spawn(tag_add_thread, unsafe { &mut *(&raw mut TAG_STACK) }, grants);
    // The NFC page's list and forgets (`tag_list_thread`): asleep until the page asks.
    static mut TAG_LIST_STACK: [u8; 1 << 14] = [0; 1 << 14];
    ferros_sys::thread_spawn(tag_list_thread, unsafe { &mut *(&raw mut TAG_LIST_STACK) }, grants);
    // The WiFi page's list (`wifi::watch`, asleep while the page does not show) and its requests (`wifi::asker`).
    static mut WIFI_STACK: [u8; 1 << 14] = [0; 1 << 14];
    ferros_sys::thread_spawn(wifi::watch, unsafe { &mut *(&raw mut WIFI_STACK) }, grants);
    static mut WIFI_ASK_STACK: [u8; 1 << 13] = [0; 1 << 13];
    ferros_sys::thread_spawn(wifi::asker, unsafe { &mut *(&raw mut WIFI_ASK_STACK) }, grants);
    // What the system keyboard types for a field of the map's, and the keyboard's place (`wifi::keys`: the display's deck events, held).
    static mut WIFI_KEYS_STACK: [u8; 1 << 14] = [0; 1 << 14];
    ferros_sys::thread_spawn(wifi::keys, unsafe { &mut *(&raw mut WIFI_KEYS_STACK) }, grants);
    // The quick row's slow calls (the torch, the identity service's do not disturb), on a thread of their own (quick.rs `worker`).
    static mut QUICK_STACK: [u8; 1 << 14] = [0; 1 << 14];
    ferros_sys::thread_spawn(quick::worker, unsafe { &mut *(&raw mut QUICK_STACK) }, grants);
    // The Device page's long work (device.rs `worker`): the RAM's contents pass, the vault's documents, the picture's making and its hand-over, asleep until the page asks.
    // Its stack holds a VSF document's parse and BLAKE3 over the picture's texels, whose depth grows with the logarithm of their length; the texels and the documents themselves are on the heap.
    static mut DEVICE_STACK: [u8; 1 << 16] = [0; 1 << 16];
    ferros_sys::thread_spawn(device::worker, unsafe { &mut *(&raw mut DEVICE_STACK) }, grants);
    // A signing key's picture for a kist's card (keymark.rs `worker`): the attest mark's kernels recorded and run on the GPU into the map's puck square, asleep until a card asks.
    // Its stack holds the kernels' recording (as ahau's mark thread's, the same size); the kernels' words and the stage are on the heap.
    static mut KEYMARK_STACK: [u8; 1 << 16] = [0; 1 << 16];
    ferros_sys::thread_spawn(keymark::worker, unsafe { &mut *(&raw mut KEYMARK_STACK) }, grants);
    // The Sound page's tests (devtest.rs): their calls, and the microphones' meter, each on a thread of its own.
    static mut TEST_STACK: [u8; 1 << 14] = [0; 1 << 14];
    ferros_sys::thread_spawn(devtest::worker, unsafe { &mut *(&raw mut TEST_STACK) }, grants);
    static mut METER_STACK: [u8; 1 << 13] = [0; 1 << 13];
    ferros_sys::thread_spawn(devtest::meter, unsafe { &mut *(&raw mut METER_STACK) }, grants);
    // The Sound page's live dials and the kists' levels told to the audio service (sound.rs), on a thread of its own.
    static mut SOUND_STACK: [u8; 1 << 14] = [0; 1 << 14];
    ferros_sys::thread_spawn(sound::worker, unsafe { &mut *(&raw mut SOUND_STACK) }, grants);
    // The claims' doorbell (SYS_CLAIM op 4): the kernel writes GPS's claims into CLAIMS_WORD at every change. A kernel from before refuses it, and "using now" is then read only as a page draws.
    if !ferros_sys::claim::doorbell(cap(grants, S_SETTINGS), &CLAIMS_WORD) {
        console(grants, b"map: the kernel has no claims doorbell\n");
    }
    // The kists' bell (SYS_NOT_STARTED op 1): a launch init answered "started" that the kernel did not start after all. A kernel from before refuses it, and such a tap shows nothing, as before.
    if !ferros_sys::not_started::doorbell(cap(grants, S_SETTINGS), &KISTS_WORD) {
        console(grants, b"map: the kernel has no kists' bell\n");
    }
    // The questions' bell (SYS_CLAIM op 11; docs/KISTS.md "Asking at use"): a kist asked for a right. A kernel from before refuses it, and no kist can ask.
    if !ferros_sys::claim::asks_doorbell(cap(grants, S_SETTINGS), &ASKS_WORD) {
        console(grants, b"map: the kernel has no questions' bell\n");
    }
    let mut asks_seen = 0u64;
    // The notes' bell (SYS_NOTIFY op 4, docs/NOTIFY.md): a note posted, withdrawn, seen or past its deadline. A kernel from before refuses it, and nothing glows for you.
    if !ferros_sys::notify::doorbell(cap(grants, S_SETTINGS), &notes::WORD) {
        console(grants, b"map: the kernel has no notes' bell\n");
    }
    // The system's questions are this map's (notes.rs `questions_sync`): any a map before this one posted (it ended, or restarted) go, and whatever still waits is posted again from what this map holds.
    ferros_sys::notify::seen(cap(grants, S_SETTINGS), &ferros_kist::note::SYSTEM, ferros_sys::notify::ALL, false);
    let mut notes_seen = notes::WORD.load(core::sync::atomic::Ordering::Acquire);
    // What waits already (posted before this map started, or kept from before the boot) glows at once; it taps and takes over nothing: every note's bell count is at most the bell's now, where `notes_read` starts.
    map.notes_read = notes_seen;
    map.notes_rang();
    let mut kists_seen = KISTS_WORD.load(core::sync::atomic::Ordering::Acquire);
    // What the kernel kept before this map started is not this map's to say.
    map.kists_read = kists_seen;
    // The kist circles' states as they stand (`kists_rang` says nothing kept before this map started): a map started again finds a running kist running and a stopped one stopped.
    map.kists_rang();
    // From here a puck's launch is told from what came before it: the pucks launched now, one at a time.
    map.kists_ready = true;
    map.send_pucks();
    // The links' and the facts' bells (SYS_BELL): the kernel writes each source's change count into BELLS at every change. A kernel from before refuses them, and those pages then draw only as they open or are touched.
    for (s, w) in BELLS.iter().enumerate() {
        if !ferros_sys::bell(s as u64, w) {
            console(grants, b"map: the kernel has no bells\n");
            break;
        }
    }
    // The console's bell (SYS_BELL, `BELL_CONSOLE`): the kernel writes the console's write position into CONSOLE_BELL at every change.
    if !ferros_sys::bell(ferros_sys::BELL_CONSOLE, &CONSOLE_BELL) {
        console(grants, b"map: the kernel has no console bell; the Log page draws as it opens\n");
    }
    // FERROS_MAP_START=drag: a synthetic finger instead of the touch server for the first 192 passes — two seconds after start (past the display's first full frame), a pan through the air and back, so the frame pacing can be measured with no one at the panel (it logs passes, draws and the rate).
    let mut synth = 0u32;
    // FERROS_MAP_START=drag: the drag's own rate, for measuring the frame pacing with no one at the panel.
    let (mut synth_t0, mut synth_draws, mut synth_at) = (0u64, 0u32, (0i64, 0i64));
    let map_start = now();
    // The display's frame-start count, from the last frame wait (op 24).
    let (mut frame_count, mut synth_f0) = (0u32, 0u32);
    // FERROS_MAP_START=open: the flights tapped so far, and when the last was.
    let (mut synth_open, mut synth_open_at) = (0u32, 0u64);
    loop {
        // The process watchdog's pet, once a pass (ferros_sys::pet; measuring, `diag pets`).
        ferros_sys::pet();
        // A preference changed (here or from the bridge): redraw in it.
        let b = ferros_sys::device_base();
        if b != base {
            base = b;
            say_base(grants, base);
            map.draw();
        }
        // A new theme: everything drawn again in it.
        let tm = ferros_sys::pref(ferros_sys::PREF_THEME);
        if tm != theme_seen {
            theme_seen = tm;
            map.draw();
        }
        // The display's white changed (preference 11, here or from the bridge): the brightness slider is greyed and inert while it is paper (`quick::bright_inert`), so the page is drawn again at once.
        let wh = ferros_sys::pref(ferros_sys::PREF_WHITE);
        if wh != white_seen {
            white_seen = wh;
            map.draw();
        }
        // A new UI scale (preference 14, from a pinch here or from the bridge): the page laid out again at it.
        let sc = ferros_sys::pref(ferros_sys::PREF_SCALE);
        if sc != scale_seen {
            scale_seen = sc;
            map.draw();
        }
        // Attest at boot turned on by the kernel itself (the retype gate, SYS_UNLOCK op 12, while the keyboard had the glass), or off from the bridge: the Security page's checkbox follows.
        let ub = ferros_sys::pref(ferros_sys::PREF_UNLOCK_AT_BOOT);
        if ub != unlock_boot_seen {
            unlock_boot_seen = ub;
            map.draw();
        }
        // Developer mode asked for under its guard: taken once the attest screen approved it (the kernel holds it for this map until then), dropped when it was declined or failed.
        if map.dev_asked {
            match ferros_sys::approve::take(cap(map.grants, S_SETTINGS), ahau_core::approve::DEVELOPER) {
                ferros_sys::approve::Taken::Approved(_) => {
                    map.dev_asked = false;
                    map.developer_on();
                    console(map.grants, b"map: developer mode on, approved on the attest screen\n");
                    map.draw();
                }
                ferros_sys::approve::Taken::Waiting => {}
                ferros_sys::approve::Taken::No => map.dev_asked = false,
            }
        }
        // A guard the person asked to turn off (`GUARD_OFF_ASKED`): once the kernel's word shows it off, the approve was given, and the identity service is told so a fresh device of theirs does not turn it on. Read at a wake while one is asked, never on a timer.
        let asked = GUARD_OFF_ASKED.load(core::sync::atomic::Ordering::Acquire);
        if asked != 0 {
            if let Some(on) = ferros_sys::approve::guards(cap(map.grants, S_SETTINGS)) {
                for g in [ahau_core::approve::guard::CHARGE_CAP, ahau_core::approve::guard::DEVELOPER] {
                    if asked >> g & 1 == 1 && !ahau_core::approve::guard::on(on, g) {
                        GUARD_OFF_ASKED.fetch_and(!(1 << g), core::sync::atomic::Ordering::AcqRel);
                        if let Some(s) = ahau_core::follow::of_guard(g) {
                            follow_tell(s, 0);
                        }
                    }
                }
            }
        }
        // The pages with a "require attest" guard follow the guards and the charge cap while they show (an approve applies them while the attest screen has the glass): read at a wake, never on a timer.
        if matches!(map.view, View::Open(_)) && matches!(PAGES[map.page], "battery" | "about") && !map.settling {
            let g = (ferros_sys::approve::guards(cap(map.grants, S_SETTINGS)).unwrap_or(0), charge::now_mv());
            if g != guards_seen {
                guards_seen = g;
                map.draw();
            }
        }
        // The Android page follows the kernel's state while it shows: read at a wake, never on a timer.
        #[cfg(not(ferros_production))]
        if matches!(map.view, View::Open(_)) && PAGES[map.page] == "Android" && !map.settling {
            let a = ferros_sys::android(cap(map.grants, S_SETTINGS), ferros_sys::Android::State).unwrap_or(0) | ferros_sys::android(cap(map.grants, S_SETTINGS), ferros_sys::Android::RecoveryAsk).unwrap_or(0) << 8;
            if a != android_seen {
                android_seen = a;
                map.draw();
            }
        }
        // The Security page follows "Allow unlocking" while it shows (the kernel reads it 2 s into a boot, and writes it after an approve's attest, off the kernel lock): read at a wake, never on a timer.
        if matches!(map.view, View::Open(_)) && PAGES[map.page] == "security" && !map.settling {
            let u = ferros_sys::approve::allow_unlocking(cap(map.grants, S_SETTINGS));
            if u != unlocking_seen {
                unlocking_seen = u;
                map.draw();
            }
        }

        // The Security page follows device remote control while it shows (the kernel changes it once an approve's attest settles, while the attest screen has the glass, and wakes every waiter as it does): read at a wake, never on a timer.
        if matches!(map.view, View::Open(_)) && PAGES[map.page] == "security" && !map.settling {
            let c = ferros_sys::approve::remote_control(cap(map.grants, S_SETTINGS));
            if c != control_seen {
                control_seen = c;
                map.draw();
            }
        }

        // The About page follows the system update while it shows (the stower rings as the image comes; the kernel checks it, and writes it after the approve, off the kernel lock): read at a wake, never on a timer.
        if matches!(map.view, View::Open(_)) && PAGES[map.page] == "about" && !map.settling {
            let u = ferros_sys::update::state(cap(map.grants, S_SETTINGS)).map_or((0xFF, 0), |st| (st.phase, st.got >> 20));
            if u != update_seen {
                update_seen = u;
                map.draw();
            }
        }
        // A settings choice's answer from fgtw (`choice_thread`): its note on the page, drawn again; the choice itself shows when the kernel's preference moves (the base, the language and the zone are watched above).
        let cd = CHOICE_DONE.load(core::sync::atomic::Ordering::Acquire);
        if cd != choice_seen {
            choice_seen = cd;
            map.zone_note = choice_note(cd);
            map.draw();
        }
        // The identity service's copy, when its doorbell has rung (`fgtw_poller`): taken in, and the Fleet page drawn again while it shows. Nothing here asks fgtw anything.
        if let Some((seq, s)) = fleet_take(fleet_seen) {
            fleet_seen = seq;
            map.fleet.take(s);
            if matches!(map.view, View::Open(_)) && PAGES[map.page] == "fleet" && !map.settling {
                map.draw();
            }
        }
        // What of the Fleet page is on the glass: fgtw's add flow and its radios follow it (`fleet_page_thread`), so a device can be added by a touch on its row or by NFC while the person has the page open, and at no other time (the security review of 2026-11-22: until then any open circle counted, so the Settings ring left on the Fleet page kept the flow and the NFC reader on under a kist's circle, and a departure opened the page, and with it the flow, with no touch).
        // The page: the Settings circle open and staying (not flying closed), the page itself (not the picker over it) and Fleet. On the glass: no app in front and the screen on. A visit's end (the page, the picker or the circle left) ends its hold (`fleet_hold`).
        let on_page = map.view == View::Open(0) && !map.leaving && !map.picker && PAGES[map.page] == "fleet";
        if !on_page {
            map.fleet_hold = true;
            map.fleet_bind_asked = false;
        }
        // "bind device" approved: the flow opens once the identity service holds the identity as a member (it does all along since 2026-12-08, an approve locking nothing; after an approve on a device locked meanwhile, once it holds it again), told to it as any opening is; it takes the approval from the kernel as it opens the flow (payloads/fgtw add.rs `add_page`). Looked at only while one is asked, never on a timer.
        if map.fleet_bind_asked {
            match ferros_sys::approve::held(cap(map.grants, S_SETTINGS), ahau_core::approve::FLEET_ADD) {
                ferros_sys::approve::Taken::Approved(_) if map.fleet.state == Some(3) => {
                    map.fleet_bind_asked = false;
                    map.fleet_hold = false;
                    map.fleet_retell = true;
                    console(map.grants, b"map: bind device approved; the add flow opens\n");
                }
                ferros_sys::approve::Taken::Approved(_) | ferros_sys::approve::Taken::Waiting => {}
                ferros_sys::approve::Taken::No => map.fleet_bind_asked = false,
            }
        }
        let glass = on_page && !map.app_front && ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) != 1;
        // 2: a departure asked of this device, which the page shows alone (its Approve and Deny, nothing of the add flow); 0: this device leaving (that alone), the flow held closed, or the page not on the glass; 1: the add flow.
        let state = match (map.fleet.state, map.fleet.depart) {
            _ if !glass => 0,
            (Some(3), Some(_)) => 2,
            (Some(8), _) => 0,
            _ if map.fleet.sent || map.fleet_hold => 0,
            _ => 1,
        };
        if state != fleet_shown || core::mem::take(&mut map.fleet_retell) {
            fleet_shown = state;
            let v = FLEET_PAGE.load(core::sync::atomic::Ordering::Acquire);
            FLEET_PAGE.store(((v >> 2) + 1) << 2 | state, core::sync::atomic::Ordering::Release);
            ferros_sys::wake(&FLEET_PAGE, 1);
        }
        // The stower's copy, when its doorbell has rung (stower.rs): taken in, the Deck page drawn again while it shows, and the person's list and circles read again when a job has finished (a kist stowed, updated, unstowed or restored).
        if let Some((seq, s)) = stower::take(stower_seen) {
            stower_seen = seq;
            let done = s.finished();
            let deck_gen = s.deck_gen;
            map.stower = s;
            // The stower's deck generation moved: an icon may have come ahead of its capsule, so the index is read again (the missing capsules came with the copy, for the pies below).
            if deck_gen != stower_deck {
                stower_deck = deck_gen;
                map.refresh_icons();
            }
            // The pandok's icons, while it shows: one the stower has brought since, or a directory read again.
            if map.pandok_icons() && !map.app_front {
                map.draw();
            }
            // Each loading circle's pie as its stages move (docs/KISTS.md "The loading pie"), drawn with a frame of its own unless an app is in front.
            if map.send_pies(false) && !map.app_front {
                map.draw();
            }
            if done != stower_done {
                stower_done = done;
                // A capsule the stower brought (a restore landed, a stow): its kist may launch again (`absent`), once, from the circles read again below.
                let brought = |c: &[u8; 32]| map.stower.jobs.iter().any(|j| j.capsule == *c && j.stage == stower::DONE);
                map.absent.retain(|c| !brought(c));
                map.refresh_circles();
                // The open card's kist counted again: a clear that has ended leaves it nothing.
                if let Some(kist) = map.card.and_then(|c| map.kists.kists.iter().find(|k| k.capsule == c)) {
                    stower::size_ask(&kist.capsule, &kist.developer, &kist.option);
                }
            }
            if matches!(map.view, View::Open(_)) && PAGES[map.page] == "deck" && !map.settling {
                map.draw();
            }
        }
        // What the sheet's kist kept for itself, once the stower has counted it: drawn while the sheet shows.
        if let Some((seq, capsule, size)) = stower::size_take(size_seen) {
            size_seen = seq;
            map.sheet_size = Some((capsule, size));
            if (map.sheet.is_some_and(|s| s.capsule == capsule) || map.card == Some(capsule)) && matches!(map.view, View::Open(_)) && PAGES[map.page] == "deck" && !map.settling {
                map.draw();
            }
        }
        // The Device page's worker finished something (the contents pass, the vault's documents, the picture handed over): the page drawn again while it shows, as for the sizer above.
        if let Some(n) = device::done(device_seen) {
            device_seen = n;
            if matches!(map.view, View::Open(_)) && PAGES[map.page] == "device" && !map.settling {
                map.draw();
            }
        }
        // A key's first square reached the display: the open card drawn again, now with its orb's op.
        if let Some(n) = keymark::done(keymark_seen) {
            keymark_seen = n;
            if matches!(map.view, View::Open(_)) && PAGES[map.page] == "deck" && !map.settling {
                map.draw();
            }
        }
        // The Deck page opened: the stower reads the pandok (the directory) again (owner: on opening the page, never on a timer).
        let shown = matches!(map.view, View::Open(_)) && PAGES[map.page] == "deck";
        if shown != kists_shown {
            kists_shown = shown;
            if shown {
                let _ = stower::ask(grants, &[1]);
            }
        }
        // The GPS page holds a GPS claim while it shows (owner, 2026-11-10: "open the GPS screen (which should turn it on whilist GPS screen is open)"), GPS switched on and the screen on: the kernel starts the driver for the first claim and stops it after the last (SYS_CLAIM). Claimed as the page comes, released as it goes; the switch turned off drops the claim in the kernel, and turned on again the page claims anew.
        let shown = matches!(map.view, View::Open(_)) && PAGES[map.page] == "GPS" && ferros_sys::pref(ferros_sys::PREF_RADIOS_OFF) >> 4 & 1 == 0 && ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) != 1;
        if shown != gps_shown {
            gps_shown = shown;
            if shown {
                map.gps_claimed = ferros_sys::claim::claim(ferros_sys::claim::GPS, cap(grants, S_SETTINGS));
                // Refused (no person present, which the map never runs without): not asked again until the page shows again.
                if !map.gps_claimed {
                    console(grants, b"map: the GPS page's claim was refused\n");
                }
            } else {
                ferros_sys::claim::release(ferros_sys::claim::GPS);
                map.gps_claimed = false;
            }
            // The doorbell thread follows the claim (`gps_watch`); the page starts at "starting" until the driver rings.
            map.gps_fix = None;
            let v = GPS_PAGE.load(core::sync::atomic::Ordering::Acquire);
            GPS_PAGE.store(((v >> 1) + 1) << 1 | map.gps_claimed as u64, core::sync::atomic::Ordering::Release);
            ferros_sys::wake(&GPS_PAGE, 1);
            if !map.settling {
                map.draw();
            }
        }
        // Attest with a tag: the NFC page's kept tags read as it comes; an add waiting ends as it goes (reader mode only while the page shows, AUTH.md).
        let shown = matches!(map.view, View::Open(_)) && PAGES[map.page] == "NFC";
        if shown != nfc_shown {
            nfc_shown = shown;
            map.tag_said = 0;
            if shown {
                map.tags_read();
            } else if TAG_ADD.load(core::sync::atomic::Ordering::Acquire) != 0 {
                map.tag_stop();
            }
            if !map.settling {
                map.draw();
            }
        }
        // An add's tag was kept, or not (`tag_add_thread` wrote TAG_DONE): one tag an add, its outcome said, the list read again.
        let done = TAG_DONE.load(core::sync::atomic::Ordering::Acquire);
        if done != tag_done_seen {
            tag_done_seen = done;
            if done >> 3 == TAG_ADD.load(core::sync::atomic::Ordering::Acquire) {
                map.tag_said = done & 7;
                TAG_ADD.store(0, core::sync::atomic::Ordering::Release);
                if !map.settling {
                    map.draw();
                }
            }
        }
        // The NFC page's rows read again (`tag_list_thread`): taken in, and the page drawn again while it shows.
        let listed = TAG_LISTED.load(core::sync::atomic::Ordering::Acquire);
        if listed != tag_listed_seen {
            tag_listed_seen = listed;
            let (ready, rows) = TAG_ROWS.lock().clone();
            map.tag_ready = ready;
            map.tag_rows = rows;
            if nfc_shown && !map.settling {
                map.draw();
            }
        }
        // What the open page shows moved: drawn again once this pass, whichever of its doorbells rang (the GPS driver's and its link's together draw once). While the page settles it is drawn every frame anyway.
        let open = matches!(map.view, View::Open(_));
        let page = PAGES[map.page];
        let mut page_dirty = false;
        // The WiFi page's picker (wifi.rs): its watch follows the page; a new list, or a request's reply, draws it again.
        page_dirty |= wifi::pass(&mut map, open && page == "WiFi") && open && page == "WiFi";
        // The Sound page's tests (devtest.rs): the speaker's button followed as it is held and let go, the meter while it listens; an answer draws the page again.
        page_dirty |= devtest::pass(&mut map, open && page == "sound");
        // The Sound page's live dials (sound.rs): the worker's levels moved while it shows.
        page_dirty |= sound::pass(open && page == "sound", &mut sound_seen);
        // The driver rang (`gps_watch` published what it read): taken in, and the GPS page drawn again while it holds its claim.
        if let Some((seq, v)) = gps_take(gps_seen) {
            gps_seen = seq;
            if map.gps_claimed {
                map.gps_fix = v;
                page_dirty |= open && page == "GPS";
            }
        }
        // GPS's claims moved (the kernel wrote CLAIMS_WORD): the pages that say who is using it drawn again while they show.
        let c = CLAIMS_WORD.load(core::sync::atomic::Ordering::Acquire);
        if c != claims_seen {
            claims_seen = c;
            // A kist's sound mark began or ended (2026-11-29): the Sound page's list and its live dials too.
            sound::rang();
            page_dirty |= open && matches!(page, "permissions" | "GPS" | "sound");
        }
        // A link's bell (its measures, tracks or detail moved; SYS_BELL): its page and Connections drawn again while they show, the GPS page among them, since its driver publishes the satellites and the accuracy after the fix messages its own doorbell answers to. The facts' bell (the battery, the processes, the vault's keys, the chip's heat): About.
        for (s, w) in BELLS.iter().enumerate() {
            let v = w.load(core::sync::atomic::Ordering::Acquire);
            if v != bells_seen[s] {
                bells_seen[s] = v;
                page_dirty |= open && if s < LINKS.len() { page == "connections" || page == LINKS[s] } else { matches!(page, "about" | "battery" | "units") };
                // The facts' bell also rings when the process table changes: a display that restarted (its frame count, op 5 bytes 4-7, starts again from zero) has no scene, and showed black until a touch woke the map (owner, 2026-11-11: "it showed black until I touched it"); so the scene goes again at once.
                if s == ferros_sys::BELL_FACTS as usize {
                    let mut q = [0u8; 16];
                    if call(map.display, &[5], &mut q) >= 8 {
                        // A frame count below the last one seen: a display that started again (`display_seen`).
                        map.display_seen(u32::from_le_bytes([q[4], q[5], q[6], q[7]]));
                    }
                }
            }
        }
        // The console moved (CONSOLE_BELL): the Log page drawn again while it shows, at the pass's end (`log_moved`).
        let cv = CONSOLE_BELL.load(core::sync::atomic::Ordering::Acquire);
        if cv != console_seen {
            console_seen = cv;
            log_moved |= open && page == "log";
        }
        // A radio switched on or off (preference 15, from here or from a status circle): its switch and state on Connections and on its page.
        let radios = ferros_sys::pref(ferros_sys::PREF_RADIOS_OFF);
        if radios != radios_seen {
            radios_seen = radios;
            page_dirty |= open && (page == "connections" || LINKS.contains(&page));
        }
        // The torch answered (lit, dark, or put out by its timeout and asked again) or its settings moved (here, or from the bridge): its page drawn again while it shows. Its answer comes from the quick row's worker thread, read here as every pass reads it.
        let torch = (quick::torch_now(), TORCH_PREFS.map(ferros_sys::pref));
        if torch != torch_seen {
            torch_seen = torch;
            page_dirty |= open && page == "torch";
        }
        // The clock and About's time since power on change with the second: each drawn as its second turns (`tick_at` ends the rest there), not on a timer of its own that drifts against the second. The clock's second is the wall clock's in the zone (a new zone, or the clock read again, turns it too), About's the counter's, which it counts from; a clock not read yet ticks on the counter until it is.
        let hz = freq();
        let t = now();
        let into = match page {
            "clock" if open => Some(ferros_sys::eagle_time().map_or(((t / hz) as i64, t % hz), |(secs, sub, _)| (secs + ferros_sys::zone(), sub))),
            "about" if open => Some(((t / hz) as i64, t % hz)),
            _ => None,
        };
        // The counter read after the second's own reading, so the turn it gives is never early (a rest that ended before the turn would draw the same second again), only as late as the two reads are apart.
        let t = now();
        // When the second the clock or About shows ends (None while neither shows): the rest ends there, so the page's draw lands on the second, not up to a rest later.
        let tick_at = into.map(|(s, past)| {
            if s != tick_seen {
                tick_seen = s;
                page_dirty = true;
            }
            t + hz - past
        });
        page_dirty |= core::mem::take(&mut map.again);
        if page_dirty && !map.settling {
            map.draw();
        }
        // The kists' bell rang (KISTS_WORD): the launch asked last looked for among those that did not start (`kists_rang`); one found opens its circle on why once the plane is at rest and no finger is down (`show_fault`), a question already in hand, not a poll.
        let kw = KISTS_WORD.load(core::sync::atomic::Ordering::Acquire);
        if kw != kists_seen {
            kists_seen = kw;
            map.kists_rang();
        }
        // The questions' bell rang (ASKS_WORD): each kist's question taken with its ticket (`asks_rang`). From zero, so a question put before this map started is taken at its first pass.
        map.qcard_events(down);
        let aw = ASKS_WORD.load(core::sync::atomic::Ordering::Acquire);
        if aw != asks_seen {
            asks_seen = aw;
            map.asks_rang();
        }
        if !down {
            map.show_fault();
        }
        // The system's questions (docs/NOTIFY.md "System questions"): one that started waiting on the person posted as a note, one answered or ended cleared, from what this pass holds (the stower's offer, the sheet, the fleet, the open circle); the kernel's bell then lights the Deck button below.
        map.questions_sync();
        // The notes' bell rang, or the earliest deadline passed (the list read again drops it in the kernel): the glows, the Deck button, a tap or a takeover (notes.rs).
        let nw = notes::WORD.load(core::sync::atomic::Ordering::Acquire);
        if nw != notes_seen || map.notes_due.is_some_and(|d| now() >= d) {
            notes_seen = nw;
            map.notes_rang();
        }
        // The live page left without an answer (Deck closed it): the note stays waiting, glowing; a tap on its circle opens its kist at it.
        if map.live_note.is_some() && !map.live_showing() && map.flight.is_none() {
            map.live_note = None;
        }
        // A fleet device's departure waiting on this person: a new one opens the Fleet page on it, Approve or Deny ready (owner, 2026-11-10: "go right to the fleet page and have the unbind request 'Approve' or 'Deny' screen ready to go"). Not over an app in front, and not while a finger is down or the map is settling: a request waiting opens the page once the fingers lift.
        // The add flow stays closed on that visit (`fleet_hold`): the person did not choose the page, and answering the departure leads to no add flow (the security review of 2026-11-22). Only "bind device", approved on the attest screen, opens it (owner, 2026-11-24).
        if !map.app_front && !down && !map.settling {
            let ask = map.fleet.depart.filter(|d| d.1 == 0).map(|d| (d.0, map.fleet.depart_name, map.fleet.depart_name_n));
            if ask.is_some() && ask != ask_seen {
                map.show_page("fleet");
                map.fleet_hold = true;
                map.draw();
            }
            ask_seen = ask;
        }
        // A kist offered over USB, checked and waiting on this person: a new one opens the Deck page on it, Stow and Cancel ready (above the list, or above a card left open), as a departure opens the Fleet page. Not over an app in front, nor under a finger or while the map settles: it opens once the fingers lift, or once the person is back on the map.
        if !map.app_front && !down && !map.settling {
            let offer = map.stower.offer.as_ref().map(|o| o.capsule);
            if offer.is_some() && offer != offer_seen {
                map.show_page("deck");
                map.draw();
                console(grants, b"map: the Kists page opened on the kist offered over USB, Stow and Cancel ready\n");
            }
            offer_seen = offer;
        } else if map.app_front && !offer_held_said && map.stower.offer.as_ref().is_some_and(|o| Some(o.capsule) != offer_seen) {
            // Said once an offer: the page waits for the app in front to go behind (Home), as KISTS.md "Stowing" has it.
            offer_held_said = true;
            console(grants, b"map: a kist offered over USB waits for the app in front to go behind; the Kists page opens then\n");
        }
        if map.stower.offer.is_none() {
            offer_held_said = false;
        }

        // The person's identity space (fgtw op 17's generation, in the copy), on the plane with nothing held: a new generation means the identity service wrote this device's kists or deck from the person's fleet (a reset device getting its arrangement back, a move made on another of their devices), and the circles are read again. Generation 0 is nothing written yet; a map started after a write reads it once more, which changes nothing.
        if map.view == View::Map && !down && !map.settling {
            if let Some(g) = map.fleet.space_gen.filter(|&g| g != space_seen) {
                space_seen = g;
                map.reload_arrangement();
            }
        }

        // An app in front (a bridge spawn: Hive, for one), asked of the display eight times a second.
        if !map.app_front && now().wrapping_sub(last_app_check) > freq() / 8 {
            last_app_check = now();
            let mut q = [0u8; 16];
            if call(map.display, &[5], &mut q) >= 13 && q[12] == 1 {
                map.app_front = true;
                map.launch_arrived();
            }
        }
        // A kist started from a tap on a note: told which note once its window is in front (display op 67).
        if map.app_front {
            if let Some((c, n)) = map.open_pending.take() {
                map.open_at(c, n);
            }
        }
        // An app in front: it has the touches; the map only watches for it to hand the screen back.
        if map.app_front {
            if map.app_done() {
                map.app_front = false;
                // The kist brought to the front is kept: a window not up yet after a raise (op 59 to a display started again, the window coming with the app's next show) reads as none, and a restart then needs to know which kist to bring back (`display_seen`, which brings it back only while it runs).
                map.draw();
            }
            // Still in front: the touches are its, but the corners are the system's (WINDOWS.md), so they are read on below for a corner gesture, and nothing else is done with them.
        }
        // FERROS_MAP_START=open (development, measuring the flight with no one at the panel): three seconds after start and every two seconds after, while nothing moves, a tap on the settings circle opens it and the next tap, low at the left outside the open circle, closes it; eight flights.
        // FERROS_MAP_START=outhold: one flight in, then the flight out held at its eighth frame (the camera and the fade where they are, nothing stepped), for a capture of the screen mid-flight.
        // FERROS_MAP_START=kist (development, the first launch with no one at the panel): three seconds after start a tap on the last kist circle (the newest stowed); two seconds on, if the question is up, a tap on its "start".
        if option_env!("FERROS_MAP_START") == Some("kist") && map.deck.n() > 1 && synth_open < 2 && !map.settling && !down && now().wrapping_sub(map_start) > 3 * freq() && now().wrapping_sub(synth_open_at) > 2 * freq() {
            synth_open += 1;
            synth_open_at = now();
            if map.view == View::Map {
                let (sx, sy) = map.cam.screen(w, h, map.deck.circles[map.deck.n() - 1].at.x, map.deck.circles[map.deck.n() - 1].at.y);
                map.tap(1, sx, sy);
            } else if let Some(r) = map.rows.iter().find(|r| r.4 == Choice::AskGo).copied() {
                map.tap(1, (r.0 + r.1) / 2, (r.2 + r.3) / 2);
            }
        }
        if (option_env!("FERROS_MAP_START") == Some("open") && synth_open < 8 || option_env!("FERROS_MAP_START") == Some("outhold") && synth_open < 2) && !map.settling && !down && now().wrapping_sub(map_start) > 3 * freq() && now().wrapping_sub(synth_open_at) > 2 * freq() {
            synth_open += 1;
            synth_open_at = now();
            if map.view == View::Map {
                let (sx, sy) = map.cam.screen(w, h, map.deck.circles[0].at.x, map.deck.circles[0].at.y);
                map.tap(1, sx, sy);
            } else {
                map.tap(1, 4, h - 4);
            }
        }
        // The screen off (the power key): no touches reach the map.
        let t_loop = now();
        let swipe = option_env!("FERROS_MAP_START") == Some("swipe");
        let pick = option_env!("FERROS_MAP_START") == Some("picker");
        // A person present (fact 83) with no request waiting on the approve's screen over them (fact 91): read once a pass, for the touches and the Deck button below.
        // Since 2026-12-08 an approve locks nothing (owner: "So back button needs to actually go back, not drop the user at the attest screen if they decide not to approve a change."), so the person is present under the approve's screen; the deck is as blind and as quiet under it as it was under the lock.
        let present = ferros_sys::facts().glass_is_the_persons();
        let n = if matches!(option_env!("FERROS_MAP_START"), Some("drag") | Some("crowd") | Some("swipe") | Some("picker")) && synth < 192 && now().wrapping_sub(map_start) > 2 * freq() {
            synth += 1;
            if synth == 2 {
                // From the second pass: the first frame wait's reply is in.
                synth_t0 = now();
                synth_draws = 0;
                synth_f0 = frame_count;
            }
            if synth == 1 {
                // An empty spot to put the finger on: up the middle from the bottom until no circle is under it.
                synth_at = (w / 2, h - 160);
                let mut y = h - 160;
                while y > 160 && map.hit(w / 2, y).is_some() {
                    y -= 40;
                }
                synth_at.1 = y;
                // Swiping the settings: from right of the centre, leftward.
                if pick {
                    synth_at = (w / 2, h / 2 + h / 4);
                }
                if swipe {
                    synth_at = (w / 2 + 360, h / 2);
                }
            }
            if synth == 181 {
                let mut l = Line::new();
                let ms = ferros_sys::us_since(synth_t0) / 1000;
                let frames = frame_count.wrapping_sub(synth_f0);
                let _ = write!(l, "map: drag 179 passes in {} ms, {} draws, {} frames on the panel: {} frames/s\n", ms, synth_draws, frames, frames as u64 * 1000 / ms.max(1));
                console(grants, l.as_str().as_bytes());
            }
            if synth > 180 {
                r[0] = 0;
                1
            } else {
                // A pan through the air, 90 passes up and 90 back, so the plane ends where it was and the lift is no tap.
                let k = synth as i64 - 1;
                let off = if k < 90 { k * 6 } else { (180 - k) * 6 };
                // Swiping, 8 pixels a pass across: 720 out, past half the screen, so the page turns over and back.
                // The picker's list: up and down, 8 pixels a pass, up from below the middle and back.
                let (x, y) = if swipe { (synth_at.0 - off * 8 / 6, synth_at.1) } else if pick { (synth_at.0, synth_at.1 - off * 8 / 6) } else { (synth_at.0, synth_at.1 - off) };
                r[0] = 1;
                r[1..1 + ferros_sys::touch::REC].fill(0);
                r[3] = 1;
                r[5..7].copy_from_slice(&(x.clamp(0, w - 1) as u16).to_le_bytes());
                r[7..9].copy_from_slice(&(y.clamp(0, h - 1) as u16).to_le_bytes());
                1 + ferros_sys::touch::REC
            }
        } else if ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) == 1 || !present {
            // Nobody present, or an approve's screen over the person (the audit of 2026-11-24): the deck runs on under the attest screen, which reads the same glass; a touch there is the attest screen's alone, so the deck takes none (until then a tap on the attest screen also reached the deck, its settings and the quick row under it, and a radio circle tapped switched twice).
            0
        } else {
            call(touch, &[1], &mut r) as usize
        };
        let touch_us = ferros_sys::us_since(t_loop);
        let read_at = ferros_sys::now();
        // The person came or went, or an approve's screen came over them or left (a lock, an unlock, an ask, its approve or its Back): the Deck button's note follows (notes.rs `notes_view`, nothing while nobody is present).
        if present != present_seen {
            present_seen = present;
            map.notes_view();
        }
        let mut cur = [(false, 0i64, 0i64); 16];
        let mut ids = [0usize; 16];
        let mut held = 0usize;
        let mut ignored = 0u16;
        let mut report_at = report_was;
        if n >= 1 && n != ferros_sys::ERR as usize {
            let count = (r[0] as usize).min(16);
            for k in 0..count {
                if 1 + (k + 1) * ferros_sys::touch::REC > n {
                    break;
                }
                let rec = &r[1 + k * ferros_sys::touch::REC..1 + (k + 1) * ferros_sys::touch::REC];
                let id = (rec[0] as usize) & 15;
                // Only fingers, gloves and styluses count (FTM5 touch types 1-3): a palm (4), a hover (0) or the grip of the hand holding the device at the edge (7) is not a finger — counted as one, it turned a one-finger drag into a two-finger twist around the palm (owner, 2026-10-23: "it's spinning around when I only have one finger down").
                if !(1..=3).contains(&rec[2]) {
                    ignored |= 1 << rec[2].min(15);
                    continue;
                }
                cur[id] = (true, u16::from_le_bytes([rec[4], rec[5]]) as i64, u16::from_le_bytes([rec[6], rec[7]]) as i64);
                // The newest report among the fingers held.
                let at = ferros_sys::touch::at(rec);
                if at > report_at {
                    report_at = at;
                }
                ids[held] = id;
                held += 1;
            }
        }
        // The time this pass's places were taken, and the time since the pass before's (`ticks_now`): what a pass's travel is divided by for the speed at a lift (gesture.rs `Speed`).
        // A report newer than the last pass saw: its own time, the driver's. None (the fingers still, or a drag played from here, whose records carry no time): when this pass read them, so a finger that stopped is timed as stopped.
        // The pass a touch begins in has no place before it: 0, which `Speed::push` keeps no sample of.
        let stamp = if report_at > report_was { report_at } else { read_at };
        let ticks_now = if held > 0 { stamp_was.map_or(0, |was| stamp.wrapping_sub(was)) } else { 0 };
        stamp_was = (held > 0).then_some(stamp);
        report_was = report_at;
        // Each finger's own travel this pass, for the speed it has when it lifts; one that has just landed starts from nothing.
        // A finger that lifted from the plane goes on from where it was last seen at that speed (gesture.rs `Ghost`): while the plane was the fingers' (moved past the slop, no circle or puck in hand, no flight, no corner's gesture). A finger landing takes the plane back from any that go on, as a touch stops a fling.
        // A circle's one finger lifting: the throw it may start, taken up at the lift below unless the circle was dropped on a target.
        let mut throw = None;
        for id in 0..gesture::SLOTS {
            match (prev[id].0, cur[id].0) {
                (true, false) if down && moved && corner == 0 && held == 0 && grab_n == 1 && puck_drag.is_none() && map.view == View::Map && map.target.is_none() && grab.is_some_and(|i| i < map.deck.n()) => {
                    let (vx, vy) = fspeed[id].get(frame_ticks());
                    throw = grab.map(|i| (i, gesture::Ghost { x: prev[id].1 as f64, y: prev[id].2 as f64, vx, vy }));
                    let mut l = Line::new();
                    let _ = write!(l, "map: finger {} lifted from a circle at {} {}, the circle thrown at {:.1} {:.1} px a frame\n", id, prev[id].1, prev[id].2, vx, vy);
                    console(grants, l.as_str().as_bytes());
                }
                (true, true) => fspeed[id].push((cur[id].1 - prev[id].1) as f64, (cur[id].2 - prev[id].2) as f64, ticks_now),
                (false, true) => {
                    fspeed[id] = gesture::Speed::new();
                    map.ghosts = [None; gesture::SLOTS];
                }
                (true, false) if down && moved && corner == 0 && grab.is_none() && puck_drag.is_none() && map.view == View::Map && map.panned && map.target.is_none() => {
                    let (vx, vy) = fspeed[id].get(frame_ticks());
                    map.ghosts[id] = Some(gesture::Ghost { x: prev[id].1 as f64, y: prev[id].2 as f64, vx, vy });
                    // Said as it starts (measuring; owner, 2026-12-22, on how a lift's speed is figured): the speed taken and the samples it was taken from, each its travel in pixels and its time in microseconds.
                    let mut l = Line::new();
                    let _ = write!(l, "map: finger {} lifted at {} {}, goes on at {:.1} {:.1} px a frame from", id, prev[id].1, prev[id].2, vx, vy);
                    for s in fspeed[id].samples() {
                        let _ = write!(l, " ({:.0} {:.0} in {} us)", s.0, s.1, s.2 * 1_000_000 / ferros_sys::freq());
                    }
                    let _ = write!(l, "; {} still down\n", held);
                    console(grants, l.as_str().as_bytes());
                }
                _ => {}
            }
        }

        // The deck's undo takes its steps at the edges (undo.rs; owner, 2026-12-10: "Edges being any finger up or down or at the end of a motion"): a finger landed, or one of several lifted. The last finger's lift is taken below, once the lift has done what it does.
        let fingers = ids[..held].iter().fold(0u16, |m, &id| m | 1 << id);
        if fingers & !fingers_was != 0 {
            map.undo_edge(undo::Edge::Down);
        } else if fingers_was & !fingers != 0 && held > 0 {
            map.undo_edge(undo::Edge::Up);
        }
        fingers_was = fingers;
        // The session: when it began, how many fingers it ever held, where each landed, and whether any went further than a resting finger does.
        if held > 0 && !down {
            down = true;
            map.touching = true;
            most = 0;
            moved = false;
            start = [(false, 0, 0); 16];
            grab = None;
            grab_n = 0;
            puck_drag = None;
            puck_press = false;
            // A finger on the open settings catches the strip and the page where they are: the motion stops under it.
            map.swipe = 0;
            map.hold = gesture::Hold::new();
            map.drift = (0., 0.);
            map.dragging = false;
            map.land = (cur[ids[0]].1, cur[ids[0]].2);
            map.speed = gesture::Speed::new();
            map.spring = None;
            map.fling = 0.;
            map.panned = false;
            map.ghosts = [None; gesture::SLOTS];
            map.thrown.clear();
            // A travel with no flight (an undo of circles moved, the camera where it was) is paused the same way and goes on at the lift: until 2026-12-10 only a flight kept the settle, so a finger landing on such a travel, Back's own next tap among them, left the circles standing part of the way and the travel held until some other motion stepped it.
            map.settling = map.target.is_some() || map.travel.is_some();
            // A finger down during a flight between two scenes on the plane: the rest of it is drawn whole, so a pan or a circle moved under the finger shows as it happens (the display's images hold neither); its next whole frame ends the display's flight.
            if map.view == View::Map {
                map.fast = false;
                map.fast_scenes = false;
            }
            // Where the first finger landed: on the deck or back circle, the session is the corner's.
            let f = cur[ids[0]];
            let mut q = [0u8; 8];
            let (xb, yb) = ((f.1 as u16).to_le_bytes(), (f.2 as u16).to_le_bytes());
            let got = call(map.display, &[41, xb[0], xb[1], yb[0], yb[1]], &mut q);
            let hit = if got != ferros_sys::ERR && got >= 1 { q[0] } else { 0xFF };
            map.landed_front = map.app_front;
            // A finger landed on the window of the app in front (nothing of the system's at the point, op 41's G#FF): a gesture in that kist, its one ticket (docs/KISTS.md "Asking at use").
            if hit == 0xFF && map.app_front {
                if let Some(c) = map.front_kist {
                    map.gesture(c);
                }
            }
            // A finger landed on the card (op 41's 15, docs/WINDOWS.md "The card"): the row under it is pressed, if the card may be touched yet.
            map.qcard_press = if hit == 15 && map.qcard.as_ref().is_some_and(|c| c.armed) { map.qcard_row(f.1, f.2) } else { None };
            // A quick circle's disc on the glass (x, y, r), which the display answers after its id: a ring's drag counts from its bottom edge.
            let disc = (got != ferros_sys::ERR && got >= 7).then(|| {
                let at = |i: usize| u16::from_le_bytes([q[i], q[i + 1]]) as f32;
                (at(1), at(3), at(5))
            });
            // A console circle's zone (owner, 2026-11-11: "each zone in the console always map to a circle ... closest to circle wins if it's in the dash area"; the display's dash zones: 0-4 the radios, 5 USB, 13 the clock, 14 the battery, as 16 + its id): USB, the clock and the battery open their page dragged toward the centre (owner: "dragging a console circle to center no longer works", restored) or tapped still.
            // A radio's circle, a trial from 2026-12-12 and the rule since 2026-12-31 (owner: "Def should slide to toggle and tap to open details everywhere"; the trial's ask: "what if we changed the behavior of the circles so drag down turned them on/off and tap opened up the pages?"; QUICK.md "The trial"): dragged down and let go outside the slop it switches, tapped still it opens its page; until then its tap switched it and the drag toward the centre opened its page.
            // The quick row (QUICK.md): only the doorway by the camera (10) pulls or taps it open (owner: "the second console row should only show if drug down from the area in the invisible camera circle"); a quick circle (32 + k, its disc after) is held, a ring readied for a drag down; behind the row while it shows (12) shuts it, and the touch goes no further. The top's ground with no zone (11, none on these screens) is the system's and does nothing.
            corner = match hit {
                8 | 9 => hit,
                0..=5 | 13 | 14 => 16 | hit,
                10 => quick::PULL,
                11 => quick::NOTHING,
                12 => quick::BEHIND,
                c if (32..32 + quick::N).contains(&c) => quick::ITEM | (c - 32),
                _ => 0,
            };
            quick_door = hit == 10;
            flick = quick::Flick::default();
            // A finger that lands in the rows the system keyboard covers while it is docked under the page (the WiFi page's field, wifi.rs `covers`) is the keyboard's window's, as one that lands on an app's window is that window's: the map does nothing with it until it lifts. The touch driver gives every reader every touch, and the keyboard's process reads this same one as its key.
            // Not a landing on the helm or a console zone (`corner`): the bars are in front of every window, the keyboard's too, and the helm's Back there is the map's own (`back_step`: the field left).
            if corner == 0 && map.wifi.covers(f.2, h) {
                map.landed_front = true;
            }
            // The panel's frame count now (op 24: the next frame's start): at rest the loop sleeps between passes and the count it holds is old, and a press, a pull or the spring counted from it would take every frame since as its own.
            if corner != 0 {
                let mut fr = [0u8; 4];
                call(map.display, &[24], &mut fr);
                frame_count = u32::from_le_bytes(fr);
            }
            match corner {
                quick::PULL => qr.take(f.2, frame_count),
                quick::BEHIND => qr.settle_to(0, frame_count),
                c if c & quick::ITEM != 0 => qr.hold((c & 7) as usize, disc),
                _ => {}
            }
            // A helm button under the finger: lit at once (display op 54).
            if corner == 8 || corner == 9 {
                map.helm_light(corner, 0.5);
            }
            corner_at = (f.1, f.2);
            corner_from = (f.1, f.2);
            corner_done = false;
            corner_far = false;
            corner_best = (0., 0.);
            pair = 0;
            pair_done = false;
            // Measuring (the first cut did not fire for the owner): a touch in the bottom sixth, what the display said is under it.
            if f.2 > h - h / 6 {
                let mut l = Line::new();
                let _ = write!(l, "map: touch down at {},{}: corner {}\n", f.1, f.2, hit);
                console(grants, l.as_str().as_bytes());
            }
            // A finger on the open settings' controls: the row it is on, which a button shows held (no corner gesture, no app in front).
            map.knob = None;
            map.pressed = if corner == 0 && !map.app_front && !map.landed_front && matches!(map.view, View::Open(_)) { map.row_at(f.1, f.2) } else { None };
            if map.pressed.is_some() {
                map.draw();
            }
            // One finger landed on the centred puck: said at once (owner, 2026-12-15: "Keys do not light when finger goes down"). A puck that hears presses takes the touch from here; for any other the display does nothing with it and the touch is a tap or a drag as before.
            if held == 1 && corner == 0 && !map.app_front && !map.landed_front && !matches!(map.view, View::Open(_)) {
                if let Some(i) = map.grasp(f.1, f.2).filter(|&i| map.drags_puck(i)) {
                    // A finger landed on the centred puck: a gesture in it, its one ticket.
                    if let Some(c) = map.kist(i).map(|k| k.capsule) {
                        map.gesture(c);
                    }
                    if map.puck_drag(i, f.1, f.2, PUCK_DRAG_LANDED) == PUCK_HEARS_PRESSES {
                        puck_drag = Some((i, f.1, f.2));
                        puck_press = true;
                    }
                }
            }
        }
        // A second finger on a pressed puck takes the touch away from it: what the fingers do from here is the deck's.
        if down && held > 1 && puck_press {
            if let Some((i, x, y)) = puck_drag.take() {
                map.puck_drag(i, x, y, PUCK_DRAG_CANCEL);
            }
            puck_press = false;
        }
        if down {
            most = most.max(held);
            for &id in ids[..held].iter() {
                if !start[id].0 {
                    start[id] = cur[id];
                }
                let (dx, dy) = (cur[id].1 - start[id].1, cur[id].2 - start[id].2);
                if dx * dx + dy * dy > SLOP * SLOP {
                    moved = true;
                    // A finger that moves is a drag, not a press: the button it was on is let go.
                    map.pressed = None;
                }
            }
            // The quick row's sessions (QUICK.md): the pull follows the finger from where it landed in the doorway; a ring dragged down is its level; a switch dragged down is switched at the lift (the trial of 2026-12-12); any other drag up or down on a quick circle moves the open row (pushed back up, it shuts).
            if held >= 1 && corner != 0 && corner != 8 && corner != 9 {
                let (fx, fy) = (cur[ids[0]].1, cur[ids[0]].2);
                let (dx, dy) = (fx - corner_from.0, fy - corner_from.1);
                if corner & 16 != 0 && corner < 32 && corner & 15 < 5 {
                    // A radio's circle dragged down (the trial of 2026-12-12): the level circles' own test (`quick::down`), read once the touch is past the slop; where the finger is now decides at the lift (`quick::Flick`).
                    if moved {
                        flick.at(dx, dy);
                    }
                } else if corner & 16 != 0 && corner < 32 && !corner_done {
                    // A console circle's swipe inward (USB, the clock, the battery), as the helm's was until 2026-11-12 (below): the finger's travel toward the screen's centre past a twelfth of the harmonic span opens its page, once a touch, whatever is in front (`dash_open`: an app in front goes behind first).
                    let (ux, uy) = ((w / 2 - corner_from.0) as f64, (h / 2 - corner_from.1) as f64);
                    let inward = (dx as f64 * ux + dy as f64 * uy) / libm::sqrt(ux * ux + uy * uy);
                    let span = (2 * w * h) as f64 / (w + h) as f64;
                    if inward > span / 12. {
                        corner_done = true;
                        map.dash_open(corner & 15);
                        map.draw();
                    }
                } else if corner & quick::ITEM != 0 && moved {
                    // A ring dragged down is its level (QUICK.md "Quick pages"; owner, 2026-11-12: "when dragging, once your finger goes below the torch circle it goes from 0% to 100% at the screen midpoint"): nothing while the finger is above the circle's bottom edge, then where the finger is, down to the screen's middle (`quick::level_at`). Once the drag took hold it keeps the finger whichever way it goes.
                    // A switch dragged down (the trial of 2026-12-12) takes hold by the same test (`quick::down`) and keeps the finger the same way; it is switched at the lift, if the finger is outside the slop then (`quick::Flick`).
                    // Up from a ring or a switch, or up or down from screencap or permissions, moves the row as before (pushed back up, it shuts). No drag opens a page (a tap does).
                    let k = (corner & 7) as usize;
                    if qr.pulling() || quick::level(k) && quick::down(dx, dy) {
                        qr.pull_to(fy);
                    } else if flick.held || quick::switch(k) && quick::down(dx, dy) {
                        flick.at(dx, dy);
                    } else if dy.abs() > dx.abs() {
                        qr.let_go(true, quick::Flick::default(), frame_count);
                        corner = quick::PULL;
                        qr.take(fy, frame_count);
                    }
                }
                if corner == quick::PULL {
                    qr.drag(fy, frame_count);
                }
            }
            // Two fingers slid up from back and deck together: a screenshot (owner, 2026-11-18: "screenshot is the two finger slide"; WINDOWS.md "Screenshot"), on every build, once a touch. Until then it switched the display's hit map in development builds (owner, 2026-11-11), which is the Developer page's switch alone now. The second finger's landing is asked of the display as the first's was (op 41); while the two are a pair the corner's own swipe does nothing.
            if (corner == 8 || corner == 9) && held >= 2 && pair == 0 {
                pair = 2;
                if let Some(&id) = ids[..held].iter().find(|&&id| (start[id].1, start[id].2) != corner_from) {
                    let (xb, yb) = ((start[id].1 as u16).to_le_bytes(), (start[id].2 as u16).to_le_bytes());
                    let mut q = [0u8; 8];
                    if call(map.display, &[41, xb[0], xb[1], yb[0], yb[1]], &mut q) >= 1 && q[0] == 17 - corner {
                        pair = 1;
                    }
                }
            }
            if pair == 1 && !pair_done && held >= 2 {
                // Up past a 24th of the screen's harmonic span (a twelfth until 2026-11-22), both of them (`pair::slid`).
                if pair::slid(ids[..held].iter().map(|&id| start[id].2 - cur[id].2), w, h) {
                    pair_done = true;
                    map.shot();
                }
            }
            if (corner == 8 || corner == 9) && held >= 1 && pair != 1 {
                corner_at = (cur[ids[0]].1, cur[ids[0]].2);
                // The swipe inward: the finger's travel along the line from where it landed toward the screen's centre, and across it. Past a sixth of the screen's harmonic span (2wh/(w+h)) and mostly inward (within 45 degrees of that line: more along it than across), the corner acts, once a touch (WINDOWS.md "The helm"): deck, the app in front full screen or not, or with none out to every circle turned to fit; back, the kist before. Until 2026-11-12 a twelfth and any direction (owner, 2026-11-07), and on the 8a a tap with a little roll crossed it (owner: "it changes orientation instantly on occasion"): deck's fit and turn fired on a tap.
                let (ux, uy) = ((w / 2 - corner_from.0) as f64, (h / 2 - corner_from.1) as f64);
                let (dx, dy) = ((corner_at.0 - corner_from.0) as f64, (corner_at.1 - corner_from.1) as f64);
                let ul = libm::sqrt(ux * ux + uy * uy);
                let inward = (dx * ux + dy * uy) / ul;
                let across = (dx * uy - dy * ux) / ul;
                let span = (2 * w * h) as f64 / (w + h) as f64;
                let reach = span / HELM_SWIPE;
                // Gone further than a roll (a twelfth of the span) any way: no longer a tap, whatever it does next.
                if dx * dx + dy * dy > (span / HELM_ROLL) * (span / HELM_ROLL) {
                    corner_far = true;
                }
                // The helm button's light follows the swipe: half at the landing, toward full as the finger comes in (½(1 + tanh(inward / threshold)), C∞, lower again if it pulls away), full once it acted.
                let lvl = if corner_done { 1.0 } else { 0.5 * (1.0 + libm::tanh(inward / reach)) };
                map.helm_light(corner, lvl as f32);
                if inward > corner_best.0 {
                    corner_best = (inward, across);
                }
                if !corner_done && inward > reach && inward > across.abs() {
                    corner_done = true;
                    // The helm's swipes (owner, 2026-11-11, on the Pro: "the swipe in on home whilist in a kist needs to show/hide controls. on the home screen it auto-fits"; "Can't hide controls on home screen"). Deck's: with an app in front, its full screen on or off (`full_switch`; the kist stays in front, where until then this swipe sent it behind first); with none, the circles are packed into the screen (until 2026-12-13 the plane flew out to every circle at the turn that fitted them largest), the controls always shown there. The display's answer decides which, not `app_front`. Back's: with an app in front a flip to the kist before (this one behind), on the deck the redo of what its tap undid. The quick row's middle circle switches full screen too.
                    // As the person chose (Settings, Deck and Back: PREF_HELM, owner 2026-11-18), each default as built on 2026-11-11, the two on the deck as the owner set them on 2026-12-13.
                    let helm = ferros_sys::pref(ferros_sys::PREF_HELM);
                    use ferros_sys::helm::*;
                    let said = if corner == 8 && map.app_front && helm & DECK_SWIPE_OUT != 0 && map.send_behind(true) {
                        "map: deck: the app in front behind (Deck's swipe set to the deck)"
                    } else if corner == 8 {
                        match map.full_switch() {
                            Some(true) => {
                                // The quick row goes with the console (`quick::Quick::shut`).
                                qr.shut();
                                "map: deck: full screen, the controls hidden"
                            }
                            Some(false) => "map: deck: full screen off, the controls shown",
                            None if helm & DECK_SWIPE_DECK_FIT != 0 => {
                                map.deck_fly();
                                "map: deck: every circle in view, at the camera's own turn"
                            }
                            // The default since 2026-12-13 (owner: "swiping up from deck does the arrange-pack feels right"); until then the fit was, and the pack the choice.
                            None => map.pack_deck(),
                        }
                    } else if map.app_front && helm & BACK_SWIPE_FORWARD != 0 {
                        // Forward, the redo of the last step back (owner: "like a redo or a forward browser navigation"): the Again key to the app in front.
                        if ferros_sys::window::key(map.display, ferros_sys::window::KEY_AGAIN).is_some() { "map: back: forward to the app in front" } else { map.flip() }
                    } else if helm & BACK_SWIPE_FORWARD != 0 && map.redo_waits() {
                        // Forward on the plane: Again, the step Back's tap undid done again (undo.rs); with none waiting, Back's swipe on the deck does as chosen below.
                        map.again_step().unwrap_or("map: again: nothing to redo")
                    } else if !map.app_front && map.view == View::Map && helm & BACK_SWIPE_DECK_RECENT == 0 {
                        // Back's swipe on the deck, the default since 2026-12-13: Again, the redo of what Back's tap undid (owner: "on the deck back undoes the motion and swiping up from back redoes the motion"); until then it packed the circles. With nothing to redo it does nothing (owner: "Redo with nothing waiting, I'd not do anything").
                        map.again_step().unwrap_or("map: back: swiped on the deck with nothing to redo, nothing done")
                    } else {
                        map.flip()
                    };
                    console(grants, said.as_bytes());
                    console(grants, b"\n");
                }
            }
        }
        if held > 0 {
            qcard_at = (cur[ids[0]].1, cur[ids[0]].2);
        }
        if held == 0 && down {
            down = false;
            map.touching = false;
            // The card: a touch that began after it showed and lifts on the row it pressed is that row's tap; every lift arms a card that is on the glass, since each finger down when it showed is up now.
            if let Some(row) = map.qcard_press.take() {
                if map.qcard_row(qcard_at.0, qcard_at.1) == Some(row) {
                    map.qcard_tap(row);
                }
            }
            if let Some(c) = map.qcard.as_mut().filter(|c| c.shown) {
                c.armed = true;
            }
            // A drag on the centred puck lifted: its end where the finger last was. It moved, so no tap follows (`moved`).
            if let Some((i, x, y)) = puck_drag.take() {
                map.puck_drag(i, x, y, PUCK_DRAG_UP);
            }
            // The helm button let go: its light out (the display fades it). After a screenshot both were lit full (`shot`): both go out, and the display's fade is the acknowledgement's end.
            if corner == 8 || corner == 9 {
                map.helm_light(corner, 0.0);
            }
            if pair_done {
                map.helm_light(17 - corner, 0.0);
            }
            // A corner's session let go: it acted while moving (above), if it went far enough inward. A still tap is each place's own (below): the helm's deck and back, a console circle's, the quick row's.
            let mut tap_thru = !moved;
            // The quick row's sessions end here (QUICK.md): a still tap in the doorway opens or shuts the row, any other pull settles by halving; a quick circle opens its page, is switched by its drag down or keeps its level; behind the row the touch already shut it and goes no further. A console circle tapped still opens its page; a radio's dragged down and let go outside the slop switches (preference 15); another's dragged in already opened its page; dragged elsewhere nothing.
            match corner {
                quick::PULL => {
                    if !moved && quick_door {
                        qr.toggle(frame_count);
                        tap_thru = false;
                    } else {
                        qr.release(frame_count);
                    }
                }
                quick::BEHIND => tap_thru = false,
                c if c & quick::ITEM != 0 => {
                    // A level circle tapped (brightness, the torch) opens its page, the row shutting as it does; a switch tapped the same (the trial of 2026-12-12), and dragged down it is switched here (`let_go`).
                    // The permissions circle's page opens over a kist too, the kist sent behind first as a console circle's page is (`dash_open`): what is using the microphones is worth seeing from anywhere.
                    if let Some(page) = qr.let_go(moved, flick, frame_count) {
                        let anywhere = page == "permissions";
                        if anywhere && map.app_front && !map.send_behind(false) {
                            map.app_front = false;
                            map.front_kist = None;
                        }
                        if !map.app_front {
                            qr.settle_to(0, frame_count);
                            map.show_page(page);
                            map.draw();
                        }
                    }
                    tap_thru = false;
                }
                c if c & 16 != 0 && c < 32 => {
                    tap_thru = false;
                    let id = c & 15;
                    if flick.out && id < 5 {
                        let off = ferros_sys::pref(ferros_sys::PREF_RADIOS_OFF) ^ (1 << id);
                        ferros_sys::set_pref(cap(grants, S_SETTINGS), ferros_sys::PREF_RADIOS_OFF, off);
                        let mut l = Line::new();
                        let _ = write!(l, "map: status circle {id} dragged down: radios off G#{off:02X}\n");
                        console(grants, l.as_str().as_bytes());
                    } else if !moved {
                        map.dash_open(id);
                        map.draw();
                    }
                }
                quick::NOTHING => tap_thru = false,
                // The helm tapped still: deck or back (`helm_tap`), with an app in front as on the map. Two fingers on back and deck together are the screenshot's pair, never a tap.
                8 | 9 => {
                    tap_thru = false;
                    {
                        let span = (2 * w * h) as f64 / (w + h) as f64;
                        let (reach, roll) = (span / HELM_SWIPE, span / HELM_ROLL);
                        let (inw, acr) = corner_best;
                        let what = if corner_done {
                            "acted"
                        } else if !corner_far && pair != 1 {
                            "a tap"
                        } else if inw <= reach {
                            "refused: not far enough inward"
                        } else {
                            "refused: more across than inward"
                        };
                        let mut l = Line::new();
                        let _ = write!(l, "map: helm {} from {},{}: inward {} across {} (reach {}, roll {}): {}\n", if corner == 8 { "deck" } else { "back" }, corner_from.0, corner_from.1, inw as i64, acr as i64, reach as i64, roll as i64, what);
                        console(grants, l.as_str().as_bytes());
                    }
                    // Still, or rolled less than a twelfth of the span and never swiped (owner, 2026-11-12: a tap with a roll is a tap): the general slop is a few pixels, a fingertip's roll on the glass more.
                    if !corner_done && !corner_far && pair != 1 {
                        let said = map.helm_tap(corner);
                        console(grants, said.as_bytes());
                        console(grants, b"\n");
                    }
                }
                _ => {}
            }
            if corner != 0 && tap_thru {
                corner = 0;
            }
            if corner != 0 {
                corner = 0;
                continue;
            }
            // An app in front: its own touches, nothing for the map.
            // A finger that landed on a window is that window's until it lifts, so its lift is no tap of the map's even when the window went away under it (owner, 2026-12-09: Lumis panicked under a finger and the lift launched the circle beneath).
            if map.app_front || map.landed_front {
                continue;
            }
            // A drag on the open settings lifted: the strip snaps, the fling carries on, stepped from the last frame the drag saw.
            if matches!(map.view, View::Open(_)) && map.swipe != 0 {
                map.release_settings();
                map.frame_seen = Some(frame_count);
            } else if matches!(map.view, View::Open(_)) && map.page_dx != 0 {
                // Caught mid-snap and let go without a drag: it goes on settling.
                map.settling = true;
                map.frame_seen = Some(frame_count);
            }
            // The plane moved by the fingers and let go: it goes on the way it was going, at the speed it had under them over the loop's last passes, in pixels a shown frame (`speed`), as a page's scroll does (owner, 2026-11-06; 2026-12-12: "Should always track the release, not jump when you raise a finger."). Fingers that had stopped before lifting leave no fling.
            // Until 2026-12-12 the largest of one finger's last three passes' movements, taken as a frame's: a pass that took several frames flung the plane that many times faster than the finger had gone, and movements kept from before a second finger landed flung it after a pinch that had ended still.
            if map.view == View::Map && map.panned && map.target.is_none() {
                if map.ghosts.iter().any(Option::is_some) {
                    map.settling = true;
                    map.frame_seen = Some(frame_count);
                }
            }
            // A pinch on the open page lifted: its scale is the device's from now (preference 14, kept in the vault by the kernel), once, not every frame of the pinch. The scale slider's drag ends the same way.
            map.pressed = None;
            if let Some(s) = map.scale_live.take() {
                ferros_sys::set_pref(cap(grants, S_SETTINGS), ferros_sys::PREF_SCALE, libm::roundf(s) as i8 as u8);
                follow_tell_pref(ferros_sys::PREF_SCALE, libm::roundf(s) as i8 as u8);
                let mut l = Line::new();
                let _ = write!(l, "map: scale kept: {} 64ths of an octave\n", libm::roundf(s) as i8);
                console(grants, l.as_str().as_bytes());
                map.draw();
            }
            // A flight a touch paused goes on from this frame, and a travel likewise.
            if map.target.is_some() || map.travel.is_some() {
                map.settling = true;
                map.frame_seen = Some(frame_count);
            }
            // Dropped on a target (targets.rs): the deck back as it stood before the drag, and the target acts. Else the targets go and the drag's arrangement stays.
            if let Some(said) = map.drop_lift() {
                console(grants, said.as_bytes());
                console(grants, b"\n");
                // The target acted and the deck is back as it stood: nothing is thrown.
                throw = None;
            }
            if let Some((i, g)) = throw {
                // The finger's speed on the glass as the circle's in the world (`Cam::delta`, on the speed's fractions too).
                let k = 1024. / map.cam.z as f64;
                map.thrown = alloc::vec![(0., 0.); map.deck.n()];
                map.thrown[i] = ((map.cam.c as f64 * g.vx + map.cam.s as f64 * g.vy) * k, (map.cam.c as f64 * g.vy - map.cam.s as f64 * g.vx) * k);
                map.settling = true;
                map.frame_seen = Some(frame_count);
            }
            // Fingers up: the world back to zoom one, then whatever moved (or everything, after a rescale) into the vault, and the view if it changed. The same picture is drawn once more in the rescaled world, so the display holds a frame that matches its scene (its clock redraws replay it).
            // Not while a circle is open or the camera flies: the rescale would move the world under the page and the flight's target.
            if map.view == View::Map && map.target.is_none() && map.launching.is_none() {
                map.renormalise();
            }
            map.draw();
            map.save_arranged();
            map.keep_view(&mut saved_view);
            // A press the puck heard from its landing to this lift is the puck's alone: no tap.
            if !moved && most <= 2 && !core::mem::take(&mut puck_press) {
                // Where the fingers landed, on average.
                let (mut sx, mut sy, mut k) = (0i64, 0i64, 0i64);
                for s in start.iter().filter(|s| s.0) {
                    sx += s.1;
                    sy += s.2;
                    k += 1;
                }
                if k > 0 {
                    map.tap(most, sx / k, sy / k);
                }
            }
            // The last finger's lift is an edge of the deck's undo (undo.rs; owner, 2026-12-10: "Edges being any finger up or down or at the end of a motion"), taken here, once the lift has done what it does (a drop on a target has put the deck back, so it is no step); the vault took what the deck is now just above.
            // At rest at the lift (nothing coasting, flying or travelling) the gesture is over; else its motion goes on to its own rest, the next edge.
            map.undo_edge(if map.settling { undo::Edge::Up } else { undo::Edge::Rest });
        }

        // The quick row this pass (QUICK.md): stepped by the frames the panel showed since its last step; its state to the display when anything in it moved.
        if !down {
            qr.step(frame_count);
        }
        qr.send();
        // A corner's session moves nothing on the map; with an app in front the map does nothing else at all, reading touches only for the corners. While a corner session or the quick row is under way, each pass starts as the panel's next frame does (op 24, as a drag's), so the row and a press move by shown frames; otherwise a sixty-fourth of a second between looks while an app is in front.
        // The same holds for a finger still down that landed on a window since gone: it moves nothing on the map.
        if corner != 0 || map.app_front || (down && map.landed_front) {
            prev = cur;
            if corner != 0 || qr.settling {
                let mut fr = [0u8; 4];
                call(display, &[24], &mut fr);
                frame_count = u32::from_le_bytes(fr);
            } else {
                sleep_until(now() + freq() / (1 << 6));
            }
            continue;
        }
        // The fingers on the open settings (docs/SHELL.md "Fingers and the content"): one finger across goes round the pages, up and down scrolls the page (owner, 2026-11-05); two or more do the same by their centroid and set the UI scale by their spread (owner, 2026-11-05: "makes it so you can easily scale any app any time"), shown live and kept when they lift.
        // Every pass from the landing, so the reference the page is measured from is taken again at each finger landed or lifted and the page never steps (owner, 2026-12-12: "Should always track the release, not jump when you raise a finger."); drawn once a finger has left the slop.
        // Until 2026-12-12 one finger scrolled, two set the scale, and three or more left the page for the plane.
        if held >= 1 && matches!(map.view, View::Open(_)) {
            map.page_fingers(&prev, &cur, fingers, moved, ticks_now);
            if moved {
                map.draw();
                synth_draws += 1;
            }
        } else if moved {
            // Drags and pinches on the plane, once the fingers have moved past the slop: the contacts present both now and last pass are the ones that moved, every one of them (until 2026-12-12 the first two by slot, a third finger's travel dropped).
            let mut both = [0usize; gesture::SLOTS];
            let mut nb = 0usize;
            for &id in ids[..held].iter() {
                // WHY the count's bound: `both` holds a contact a slot, and a report that named one slot twice would run past it.
                // PROOF: the touch server's INJECT takes records from the host in development builds, in any order; indexing past the array would panic the map.
                if prev[id].0 && nb < gesture::SLOTS {
                    both[nb] = id;
                    nb += 1;
                }
            }
            let before = map.cam;
            let mut scene_moved = false;
            // The fingers that lifted and go on, a pass further: each toward the speed of the fingers still down (their mean, this pass's travel over its time in shown frames) by the fling's friction, and where it was and is, beside the fingers' own places, for the plane to follow (`plane_follow`). One that goes as they do is one finger with them: dropped, after this pass's move.
            let (mut gp, mut gc) = ([(0i64, 0i64); gesture::SLOTS], [(0i64, 0i64); gesture::SLOTS]);
            let mut ng = 0usize;
            // WHY the tests on the count and the time: the mean divides by the fingers in both passes and their travel by this pass's time; with none, or in no time, there is no speed to go toward and nothing is stepped.
            // PROOF: a pass whose only finger has just landed has none in both (and has dropped every ghost above); `ticks_now` is 0 only in the pass a touch begins in.
            if nb > 0 && ticks_now != 0 {
                let f = ticks_now as f64 / frame_ticks();
                let (mut ax, mut ay) = (0., 0.);
                for &id in both[..nb].iter() {
                    ax += (cur[id].1 - prev[id].1) as f64;
                    ay += (cur[id].2 - prev[id].2) as f64;
                }
                let (ax, ay) = (ax / (nb as f64 * f), ay / (nb as f64 * f));
                for slot in map.ghosts.iter_mut() {
                    if let Some(g) = slot {
                        gp[ng] = (libm::floor(g.x) as i64, libm::floor(g.y) as i64);
                        let own = g.step(ax, ay, f, frame() * frame());
                        gc[ng] = (libm::floor(g.x) as i64, libm::floor(g.y) as i64);
                        ng += 1;
                        if !own {
                            *slot = None;
                        }
                    }
                }
            }
            let regrab = nb != grab_n && nb > 0;
            if regrab {
                // More fingers than before: what they hold is decided again, one finger the circle it started on, several the circle all of them are inside.
                // Fewer: what the fingers held stays held, the plane or the circle (until 2026-12-12 the one left took whatever circle now stood where it had first landed, however far the plane had gone since).
                let fewer = nb < grab_n;
                grab_n = nb;
                if !fewer {
                    grab = if nb == 1 {
                        map.grasp(start[both[0]].1, start[both[0]].2)
                    } else {
                        let first = map.grasp(prev[both[0]].1, prev[both[0]].2);
                        if both[1..nb].iter().all(|&id| map.grasp(prev[id].1, prev[id].2) == first) { first } else { None }
                    };
                }
                // A puck's drag ends when the fingers change (a second finger is the deck's two-finger move of the circle, as on every circle); one finger from the centred puck starts one, at the point it landed, so the turn made inside the slop is the puck's too, or, left from several, at the point it was last pass.
                // A press begun at the landing goes on as the drag when its one finger leaves the slop on the same circle: nothing ends and nothing starts.
                let goes_on = puck_press && nb == 1 && !fewer && puck_drag.is_some_and(|d| grab == Some(d.0));
                if !goes_on {
                    if let Some((i, x, y)) = puck_drag.take() {
                        map.puck_drag(i, x, y, if puck_press { PUCK_DRAG_CANCEL } else { PUCK_DRAG_UP });
                    }
                    puck_press = false;
                }
                if nb == 1 && !goes_on {
                    if let Some(i) = grab.filter(|&i| map.drags_puck(i)) {
                        let from = if fewer { prev[both[0]] } else { start[both[0]] };
                        let (x, y) = (from.1, from.2);
                        map.puck_drag(i, x, y, PUCK_DRAG_DOWN);
                        puck_drag = Some((i, x, y));
                    }
                }
            }
            if nb >= 1 && map.view != View::Map {
                // Moving away from an arrived circle leaves it: the overlay goes, the plane is free again, and the view it was opened from is not flown back to.
                map.view = View::Map;
                map.back = None;
            }
            // A gesture on the plane (undo.rs): once it rests, the deck as it stood before it is what Back's tap goes back to.
            if nb >= 1 {
                map.undo.gesture = true;
            }
            // A one-finger drag of a circle on the deck: its drop targets grow (targets.rs); a second finger, or none held, and they go.
            if regrab {
                match grab {
                    Some(i) if nb == 1 && puck_drag.is_none() => map.drop_begin(i),
                    _ => map.drop_cancel(),
                }
            }
            if let Some((i, x, y)) = puck_drag.as_mut().filter(|_| nb == 1) {
                // The centred puck's drag: the finger's place each frame it moves, to the puck; the circle and the plane stay where they are.
                let id = both[0];
                if (cur[id].1, cur[id].2) != (*x, *y) {
                    (*x, *y) = (cur[id].1, cur[id].2);
                    map.puck_drag(*i, *x, *y, PUCK_DRAG_MOVE);
                }
            } else if nb == 1 {
                let id = both[0];
                let (dx, dy) = map.cam.delta(cur[id].1 - prev[id].1, cur[id].2 - prev[id].2);
                // WHY the filter: the deck is rebuilt under a held finger when the person's list or arrangement is read again (a stow, the identity service's sync), and it may hold fewer circles than when the finger took one: the index the finger took is past them, and indexing it would panic.
                if let Some(i) = grab.filter(|&i| i < map.deck.n()) {
                    // One finger from a circle: the circle follows it, pushing the others aside, as far as the finger goes (owner, 2026-12-23: "What if we remove the limits and only keep the min/max size rule? The pack to fit always brings them back"; until then a move was refused once a circle would stand more than a screen diagonal from its nearest neighbour at the zoom-out limit, his rule of 2026-10-23).
                    let t_m = now();
                    map.deck.circles[i].at.x += dx;
                    map.deck.circles[i].at.y += dy;
                    map.send_move(i);
                    map.deck.circles[i].arranged = true;
                    // A circle moved by hand: a travel under way ends where it stands (it would move the circle back under the finger's place). Until 2026-12-04 the pack's scatter was forgotten here too; the undo's step stays (undo.rs).
                    map.travel = None;
                    move_us += ferros_sys::us_since(t_m);
                    let t_p = now();
                    map.push_apart(Some(i));
                    push_us += ferros_sys::us_since(t_p);
                    scene_moved = true;
                    // The target under the finger lit, by the rule they are drawn with.
                    map.drop_over(cur[id].1, cur[id].2);
                } else {
                    // One finger from the air: the plane follows it, and with it any finger that lifted and goes on.
                    gp[ng] = (prev[id].1, prev[id].2);
                    gc[ng] = (cur[id].1, cur[id].2);
                    map.plane_follow(&gp[..ng + 1], &gc[..ng + 1]);
                    map.panned = true;
                    // The camera taken elsewhere by hand: Deck no longer goes back to a view before a centred puck.
                    map.puck_view = None;
                }
            } else if nb >= 2 {
                // Two fingers or more: the best-fit move, zoom and turn of all of them since last pass (gesture.rs `fit`), about their centroid; two are the point between them, the distance between them and the turn of the line thru them, as before.
                let (mut ps, mut cs) = ([(0i64, 0i64); gesture::SLOTS], [(0i64, 0i64); gesture::SLOTS]);
                for (k, &id) in both[..nb].iter().enumerate() {
                    ps[k] = (prev[id].1, prev[id].2);
                    cs[k] = (cur[id].1, cur[id].2);
                }
                let f = gesture::fit(&ps[..nb], &cs[..nb]);
                let (d0, d1) = (f.d0, f.d1);
                let ((m0x, m0y), (m1x, m1y)) = (f.from, f.to);
                // WHY the floor of 1 under the turn's length: it divides, and offsets that cancel in the sums (three fingers turned against each other) leave it 0.
                // PROOF: without it that pass divides by 0 and the map panics under the person's fingers.
                let (dot, cross, ab) = (f.dot, f.cross, f.len.max(1));
                if let Some(i) = grab.filter(|&i| i < map.deck.n()) {
                    // Both fingers in one circle: it follows the point between them and grows or shrinks with their spread.
                    let (dx, dy) = map.cam.delta(m1x - m0x, m1y - m0y);
                    map.deck.circles[i].at.x += dx;
                    map.deck.circles[i].at.y += dy;
                    if d0 > 8 * 16 && d1 > 8 * 16 {
                        let (lo, hi) = map.radius_limits(i);
                        // Rounded to the nearest unit: truncated, every pass shrank a small circle by up to a unit however the fingers moved (2026-11-29, the owner: the scale "jumps ... mostly for the smaller").
                        map.deck.circles[i].r = ((map.deck.circles[i].r * d1 + (d0 >> 1)) / d0).clamp(lo, hi.max(lo));
                        // And turns with their twist, as the plane does.
                        let (c, sn) = ((map.deck.circles[i].turn.c * dot - map.deck.circles[i].turn.s * cross) / ab, (map.deck.circles[i].turn.s * dot + map.deck.circles[i].turn.c * cross) / ab);
                        let len = isqrt(c * c + sn * sn).max(1);
                        map.deck.circles[i].turn.c = c * ONE / len;
                        map.deck.circles[i].turn.s = sn * ONE / len;
                    }
                    map.send_move(i);
                    map.deck.circles[i].arranged = true;
                    // A circle moved by hand: a travel under way ends where it stands (it would move the circle back under the finger's place). Until 2026-12-04 the pack's scatter was forgotten here too; the undo's step stays (undo.rs).
                    map.travel = None;
                    map.push_apart(Some(i));
                    scene_moved = true;
                } else {
                    // Two fingers or more on the plane: zoom by how much they spread and turn by how much they twist, about the point between them, so what is under your fingers stays under your fingers; and with them any finger that lifted and goes on.
                    gp[ng..ng + nb].copy_from_slice(&ps[..nb]);
                    gc[ng..ng + nb].copy_from_slice(&cs[..nb]);
                    // Too close together to say a zoom or a turn (`plane_follow`): nothing moved, and the plane is not yet the fingers'.
                    if map.plane_follow(&gp[..ng + nb], &gc[..ng + nb]) {
                        map.panned = true;
                        // The camera taken elsewhere by hand, as a pan takes it.
                        map.puck_view = None;
                    }
                }
            }
            let t_draw = now();
            if map.cam != before || scene_moved {
                map.draw();
                synth_draws += 1;
            }
            draw_us = ferros_sys::us_since(t_draw);
        }
        // A hitch, measured (owner, 2026-10-23: "smooth for a quarter second, then it hangs"): a pass with a finger down that took over 50 ms from the last one, split into the touch read and the frame.
        let pass_us = ferros_sys::us_since(last_pass);
        if held > 0 && pass_us > 50_000 {
            let mut l = Line::new();
            let _ = write!(l, "map: stall {} ms (touch read {} ms, move call {} ms, push {} ms, frame {} ms, {} fingers, other contact kinds G#{:X})\n", pass_us / 1000, touch_us / 1000, move_us / 1000, push_us / 1000, draw_us / 1000, held, ignored);
            console(grants, l.as_str().as_bytes());
        }
        if ignored != 0 && ignored != last_ignored {
            let mut l = Line::new();
            let _ = write!(l, "map: ignoring contacts that are not fingers (kinds G#{:X})\n", ignored);
            console(grants, l.as_str().as_bytes());
        }
        last_ignored = ignored;
        last_pass = now();
        draw_us = 0;
        move_us = 0;
        push_us = 0;
        prev = cur;
        // Locked to the panel while a finger is down: each pass starts when the display's next frame has started (op 24, `frame wait`), so the touch is read fresh right after a refresh begins and the update is ready for the next one — one update a refresh while it fits, every other refresh (steady, no beat) when it does not. Was a fixed 1/120 s after the work: a period of work + 8.3 ms, about 60 a second (2026-10-24); the display replies to a frame before drawing it, so the frame call itself paces nothing. A thirtieth at rest.
        // The screen off: no frame starts, so a settle waiting on them never steps and `frame wait` came back each refresh period with nothing done, 120 passes a second in the dark, the X3 near full (2026-11-10). Dark, the map rests an eighth of a second a pass and a settle carries on when the frames do.
        // The Log page (owner, 2026-12-03): opened at the console's end and following it; a scroll the person made (a drag or its fling, not the landing) that left the end stops the following, one back to the end starts it again.
        // The console moved (`log_moved`): while the page follows, its text is taken and its height measured before the draw (`log_height`), so the landing and the new lines come in one frame; drawn once no finger is down and nothing settles, and left for the next draw otherwise.
        let log_open = matches!(map.view, View::Open(_)) && PAGES[map.page] == "log";
        if log_open {
            if !log_open_seen {
                map.log_follow = true;
                log_moved = true;
            } else if map.scroll != log_scroll_seen {
                map.log_follow = map.scroll + (map.unit() >> 8) >= map.scroll_max(map.page);
            }
            if log_moved && held == 0 && !map.settling {
                if map.log_follow {
                    map.log_take();
                    map.page_h[map.page] = map.log_height();
                    map.scroll = map.scroll_max(map.page);
                }
                map.draw();
                log_moved = false;
            }
            log_scroll_seen = map.scroll;
        }
        log_open_seen = log_open;
        let dark = ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) == 1;
        if dark {
            sleep_until(now() + freq() / (1 << 3));
            continue;
        }
        if held == 0 && !map.settling && !qr.settling && !map.drop.moving() {
            // WHY the min: two deadlines, the rest's and the second's turn on the clock or About (`tick_at`); the earlier ends the rest, so the second is drawn as it turns rather than up to a rest after.
            let rest = now() + freq() / 30;
            // A note's deadline ends the rest too, as an alarm would (docs/NOTIFY.md "Deadlines").
            let rest = map.notes_due.map_or(rest, |d| rest.min(d));
            // The WiFi page's blinkey ends the rest too, while its field has focus and at no other time (wifi.rs `blink_at`): its flip is drawn on the tenth of a second it is due, not up to a rest after.
            // WHY the min: the same as the two above, the earlier deadline ends the rest. PROOF: without it the flip waits for the rest's end, up to a thirtieth of a second late, off the display's 10 Hz grid it is set on.
            let rest = map.wifi.blink_at().map_or(rest, |d| rest.min(d));
            sleep_until(tick_at.map_or(rest, |at| rest.min(at)));
        } else {
            let mut fr = [0u8; 4];
            call(display, &[24], &mut fr);
            frame_count = u32::from_le_bytes(fr);
        }
        // The drop targets growing or shrinking, a shown frame at a time, held or not; drawn when they moved.
        if map.drop_step(frame_count) {
            map.draw();
        }
        // The trail of a motion that has ended (development builds; `Map::trail_say`): no finger down and nothing moving.
        if held == 0 && !map.settling && !map.trail_at.is_empty() {
            map.trail_say();
        }
        // The settings moving after the lift, stepped once per frame the panel started since the last step (owner, 2026-11-05: "count frames and not rendered frames so the animation stays smooth if we miss a frame"): a pass that missed frames steps them all, then draws once. Each draw arms the next frame, so the count moves while anything does. Settled, the loop goes back to resting.
        if held == 0 && map.settling {
            let steps = match map.frame_seen {
                Some(f) => frame_count.wrapping_sub(f),
                None => 1,
            };
            map.frame_seen = Some(frame_count);
            let mut moving = true;
            *map.owed.borrow_mut() = Some(Vec::new());
            for _ in 0..steps {
                moving = map.step();
                if !moving {
                    break;
                }
            }
            map.tell_owed();
            if DEV && map.flight.is_some() {
                map.flight_trace.push_str(" |");
            }
            map.settling = moving;
            if option_env!("FERROS_MAP_START") == Some("outhold") && map.leaving && map.flight.is_some_and(|f| f.t >= 8) {
                map.settling = false;
            }
            if steps > 0 {
                let t = now();
                map.draw();
                DRAW_TICKS.fetch_add(now().wrapping_sub(t), core::sync::atomic::Ordering::Relaxed);
            }
            // Come to rest after the lift (a fling, a flight): the view into the vault if it moved, as the lift does for what the fingers left, and the circles a travel landed (a pack, an undo); then the deck's undo takes the motion's end as an edge (undo.rs).
            if !moving {
                map.keep_view(&mut saved_view);
                map.save_arranged();
                map.undo_edge(undo::Edge::Rest);
            }
        }
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    ferros_sys::panic_report(env!("CARGO_BIN_NAME"), info)
}

// The entry and its image header (ferros_sys::entry!: the kernel sizes the arc from the image and its .bss).
ferros_sys::entry!(payload_main, grows HEAP_CEILING);
