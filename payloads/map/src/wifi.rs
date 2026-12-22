//! The WiFi page's picker (docs/WIFI.md "The picker"; owner, 2026-11-18, on the Pro out and about: "there is no ssid connect option or anything"): the networks in range, the networks remembered, a network picked, its passphrase typed into a field of its view, the join, and a remembered network forgotten.
//! A network picked has a view of its own in the lists' place (owner, 2026-12-07: "let's make each SSID an entry that you tap on ... once you do it brings you to details with only that network and about that SSID"): its measures as numbers (never bars) and its buttons, Back (its button, or the helm's) the way to the lists again.
//! It is the WiFi link's page, under its switch: the page the radios corner's WiFi circle opens (dragged toward the centre, WINDOWS.md "The corners": "Top right, the radios: connections, WiFi join") and the one Settings and Connections reach.
//! The list comes from a thread holding the driver's NETS (payloads/pcie1 op 12) while the page shows, answered as networks are found, and reading the remembered networks after each answer (KEPT, op 16, in as many replies as they take: as many as the person keeps); forgetting, joining and disconnecting go thru a second thread, so the page never waits on the driver.
//! The view of the network joined now has Disconnect where the others have Connect (owner, 2026-12-07: "I'd suspect disconnect should be an option too? And to make the options easy I'd just make disconnect automatically disable auto connect without some weird separate option"): the driver leaves it, keeps it, and joins it again only at a tap on its Connect.
//! The passphrase is typed into a field of the view itself (owner, 2026-12-10 and 2026-12-11, after the separate passphrase screen failed on the device twice: "there is no keyboard, there's also not password textbox and connect should not be able to be clickable if the network is secure"; "Connect appears AND is valid for every network, even ones with passwords but we already talked about this."). The view of a secured network that is not remembered carries the field; a tap on it gives it focus and asks the display for the system keyboard (display op 99, WINDOWS.md "The deck's text fields"), which docks under the page and types into the field thru the display (`keys`, op 100). The map draws no keyboard of its own.
//! Who sees the keys (owner, 2026-12-11): whoever has focus gets them, and the system release (the kernel, the display, the keyboard's process, the map) is what is trusted. So the passphrase passes thru the map, the system's own shell, on its way to the driver's JOIN (pcie1 op 5); the rule of 2026-12-07, "the passphrase never passes thru the map", is retired by him for the map.
//! It is held in the field's buffer alone (`Pass`), shown as typed (as the attest screen's network page shows one), never written to the console or any log, and zeroed once handed to the driver, at the helm's Back, when the page is left and when the view lets go (`let_go`).
//! Two ways to join a network that is not remembered (owner, 2026-12-11: "connect and remember or connect temporary, then I'd suspect we don't write shit to settings on the temporary go"; docs/WIFI.md "Connect temporary"): in Connect's place the view of such a network has two buttons, "connect and remember" (the join as it always was: kept, and the person's on every device once it has joined) and under it "connect temporary" (the driver's JOIN ONCE, op 18: joined for this association only, written to no list and so never to the person's space). Both are live and greyed together. A remembered network has the one Connect.
//! While a forget is on its way (the second tap on Forget until the driver has answered; for the network joined now the identity service first hands it to the person's other devices, wifi.rs `asker`) the view says "Forgetting network" and its Forget takes no tap.
//! The view's one Connect button (owner, 2026-12-07: "a greyed out connect button, unless it's unsecured or you typed the phrasey thing"): live at once for an open or a remembered network (the driver's CONNECT, op 15); for a secured network not remembered, greyed and taking no tap until at least one character is typed, then the join with what is typed (JOIN); greyed, taking no tap, for a network out of range or of a security this device cannot join.

use super::*;
use core::sync::atomic::{AtomicU32, AtomicU64};

/// Grant slot 10: use wlan (init's slot 44, since 2026-11-18): NETS, FORGET and JOIN KEPT on the WiFi driver. The kernel's torch is the slot after it (S_TORCH).
pub const S_WLAN: u64 = 10;

/// Whether this map was handed `wlan`: its grants page counts 12 slots or more (the console, init's ten, the kernel's torch after them). An init from before hands nine, the torch at 10, and the page then says there is no list.
pub fn granted(grants: u64) -> bool {
    // SAFETY: the grants page is this process's, its slot count at G#200 (as every driver reads it).
    unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + grants + 0x200) as *const u32) > 11 }
}

/// A reply of the driver's at most: NETS's 5-byte head and its list of the networks in range, or a piece of the remembered ones (pcie1 `NETS_MAX`).
const LIST: usize = (1 << 12) + 8;

/// The page showing (0 while it does not, else which showing this is: SHOWS counts them), for the watch thread.
static OPEN: AtomicU64 = AtomicU64::new(0);
static SHOWS: AtomicU64 = AtomicU64::new(0);
/// The driver's lists as the watch thread last had them, counted by SEQ at each publish: [the length of NETS's list, u32 LE][NETS's reply after its head][the remembered networks, KEPT's bytes whole]; empty: no answer from a driver with NETS.
/// On the heap at the length the lists have (until 2026-12-07 one 4 KiB array, NETS's own reply, where the remembered networks were as many as fitted after those in range).
static SEQ: AtomicU32 = AtomicU32::new(0);
static COPY: ferros_heap::SpinLock<Vec<u8>> = ferros_heap::SpinLock::new(Vec::new());
/// The requests for the driver (FORGET, CONNECT, DISCONNECT, and JOIN and JOIN ONCE by the name alone: the passphrase waits in `HAND`), oldest first: each its count, its bytes and their length. ASK is the count of the last one asked; the driver's reply byte comes back in DONE as the count << 8 | the byte (255: no driver answered).
/// A queue, not one slot (until 2026-12-07): two asked before `asker` wakes, and neither may be lost.
/// A request's last word: whether the identity service is asked first (`ask`: a FORGET of the network joined now, a DISCONNECT), so the change reaches the person's other devices over the link the driver is about to drop.
static ASK: AtomicU64 = AtomicU64::new(0);
static ASKS: ferros_heap::SpinLock<Vec<(u64, [u8; 2 + 32], usize, bool)>> = ferros_heap::SpinLock::new(Vec::new());
static DONE: AtomicU64 = AtomicU64::new(0);

/// The longest passphrase a field takes, and the shortest the driver joins with: WPA2 personal's own bounds (IEEE 802.11: a passphrase is 8 to 63 printable ASCII characters).
/// The standard's bound and a real one, not a size picked here: the driver refuses anything outside it (pcie1 `hand_in`, ferros_detail `keepable`). The standard's other form, 64 hexadecimal digits (the key itself), the driver does not take, so the field does not either.
const PASS_MOST: usize = 63;
const PASS_LEAST: usize = 8;

/// A passphrase being typed: the field's buffer, the one place it is held.
struct Pass {
    b: [u8; PASS_MOST],
    n: usize,
}
impl Pass {
    const fn new() -> Pass {
        Pass { b: [0; PASS_MOST], n: 0 }
    }
    /// Zeroed, every byte, by volatile stores (a plain store to a buffer about to go unused may be dropped as dead).
    fn wipe(&mut self) {
        for b in self.b.iter_mut() {
            // SAFETY: a byte of this buffer, exclusively borrowed.
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        self.n = 0;
    }
    /// A character typed: taken when it is printable ASCII and there is room.
    /// WHY both tests: the text is another process's bytes (the keyboard's, thru the display), and the standard takes printable ASCII alone, 63 of it at most (`PASS_MOST`); a byte past the buffer would be written outside it.
    fn push(&mut self, c: u8) {
        if (b' '..=b'~').contains(&c) && self.n < PASS_MOST {
            self.b[self.n] = c;
            self.n += 1;
        }
    }
    /// The last character taken back (the keyboard's delete), its byte zeroed.
    /// WHY the test: delete on an empty field takes nothing; without it the count would wrap.
    fn pop(&mut self) {
        if self.n > 0 {
            self.n -= 1;
            // SAFETY: as `wipe`.
            unsafe { core::ptr::write_volatile(&mut self.b[self.n], 0) };
        }
    }
}

/// The passphrase on its way from the field to the driver: put here at Connect's tap (the field's own buffer zeroed at once), taken by `asker` for its JOIN or JOIN ONCE and zeroed as it is taken. Empty at every other time.
static HAND: ferros_heap::SpinLock<Pass> = ferros_heap::SpinLock::new(Pass::new());

/// What the display's deck events carry for a field of the map's (display op 100): text the system keyboard typed, a key of it (enter, delete), the rows the keyboard covers from the screen's bottom.
enum Stroke {
    Text([u8; ferros_sys::window::PIECE], usize),
    Key(u8),
    Inset(u16),
}
/// The strokes `keys` has read and the main loop has not taken yet, oldest first, and their count for the main loop's look.
static STROKES: ferros_heap::SpinLock<Vec<Stroke>> = ferros_heap::SpinLock::new(Vec::new());
static STROKES_N: AtomicU64 = AtomicU64::new(0);
/// The display's words about the permission card (its op 100's `EV_CARD_SHOWN` and `EV_CARD_GONE`, docs/WINDOWS.md "The card") that `keys` has read and the main loop has not taken: the kind and the card's serial, oldest first, and their count for the main loop's look.
pub static CARDS: ferros_heap::SpinLock<Vec<(u8, u32)>> = ferros_heap::SpinLock::new(Vec::new());
pub static CARDS_N: AtomicU64 = AtomicU64::new(0);

/// The deck's events, on a thread of its own: the display's op 100 held (a doorbell: answered when the system keyboard types for the deck or the keyboard's place changes), each answer's events queued for the main loop (`STROKES`), which takes them at its next pass.
/// The reply's bytes are zeroed after each answer: they may hold typed characters.
/// A display that does not answer (started again, or one from before op 100): asked again after a doubling wait, from 1/64 s up to a second, as `watch` asks a driver that is not serving; no doorbell rings when a display starts.
pub extern "C" fn keys(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    use ferros_sys::window::{EV_CARD_GONE, EV_CARD_SHOWN, EV_INSET, EV_KEY, EV_TEXT, PIECE};
    let display = cap(grants, S_DISPLAY);
    let mut seen = 0u32;
    let mut absent = freq() >> 6;
    let mut reply = [0u8; ferros_sys::window::EVENTS_REPLY];
    loop {
        let mut got: Vec<Stroke> = Vec::new();
        let mut cards: Vec<(u8, u32)> = Vec::new();
        let count = ferros_sys::window::deck_events(display, seen, &mut reply, |kind, low, payload| match kind {
            EV_TEXT => {
                let mut t = [0u8; PIECE];
                // WHY the min: the payload's length is the display's word; a piece is at most `PIECE` bytes, and only that much is kept.
                let n = payload.len().min(PIECE);
                t[..n].copy_from_slice(&payload[..n]);
                got.push(Stroke::Text(t, n));
            }
            EV_KEY => got.push(Stroke::Key(low)),
            EV_INSET if payload.len() >= 2 => got.push(Stroke::Inset(u16::from_le_bytes([payload[0], payload[1]]))),
            // WHY the length: the payload is the display's word; a card's event carries its serial, four bytes.
            EV_CARD_SHOWN | EV_CARD_GONE if payload.len() >= 4 => cards.push((kind, u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]))),
            _ => {}
        });
        for b in reply.iter_mut() {
            // SAFETY: a byte of this thread's own buffer.
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        let Some(count) = count else {
            sleep_until(now() + absent);
            if absent < freq() {
                absent <<= 1;
            }
            continue;
        };
        absent = freq() >> 6;
        seen = count;
        if !cards.is_empty() {
            CARDS.lock().append(&mut cards);
            CARDS_N.fetch_add(1, Ordering::AcqRel);
        }
        if !got.is_empty() {
            STROKES.lock().append(&mut got);
            STROKES_N.fetch_add(1, Ordering::AcqRel);
        }
    }
}

/// The NETS watch, on a thread of its own: asleep while the page does not show; while it shows, NETS held at the driver until the list changes (a network found, a scan begun or ended, one kept or forgotten), then published, and asked again with the count it gave. A NETS held with nothing new starts the driver's next scan, so it scans only while this page shows.
/// A driver not serving `wlan` (restarted, or switched off): asked again after a doubling wait, from 1/64 s up to a second, as the NFC page's add does, while the page shows: no doorbell rings when a driver starts.
pub extern "C" fn watch(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let svc = cap(grants, S_WLAN);
    let mut count = u32::MAX;
    let mut opened = 0u64;
    let mut absent = freq() >> 6;
    let mut out = [0u8; LIST];
    loop {
        let w = OPEN.load(Ordering::Acquire);
        if w == 0 || !granted(grants) {
            ferros_sys::wait_world(&OPEN, w, 0);
            continue;
        }
        // A new showing: u32::MAX is never a count the driver gives, so its first NETS is answered at once with the list as it stands.
        if w != opened {
            opened = w;
            count = u32::MAX;
        }
        let mut m = [12u8, 0, 0, 0, 0];
        m[1..].copy_from_slice(&count.to_le_bytes());
        let n = ferros_sys::call_live(svc, &m, &mut out);
        // No driver serving, or one from before NETS (a reply of no bytes): nothing published but the absence, and asked again after the wait.
        if n == ferros_sys::ERR || n == ferros_sys::NOTHING || n < 7 {
            publish(&[]);
            sleep_until(now() + absent);
            if absent < freq() {
                absent <<= 1;
            }
            continue;
        }
        absent = freq() >> 6;
        count = u32::from_le_bytes([out[0], out[1], out[2], out[3]]);
        // The page went (or showed again) while the call was held: this list is not that showing's.
        if OPEN.load(Ordering::Acquire) != w {
            continue;
        }
        // WHY the min: the reply's length is the driver's word; the list is kept only as far as the buffer took it.
        let k = (n as usize).min(out.len());
        let mut all = Vec::new();
        all.extend_from_slice(&((k - 5) as u32).to_le_bytes());
        all.extend_from_slice(&out[5..k]);
        // The remembered networks, whole: asked from where the last reply ended until their length is here. A driver that stops answering, or one from before KEPT, leaves them out, and the page says there is no list.
        if kept(svc, &mut all) {
            publish(&all);
        } else {
            publish(&[]);
        }
    }
}

/// The remembered networks read onto `all` (pcie1 KEPT, op 16: [their whole length u32][bytes from the offset asked]). False when the driver does not answer or its answers do not add up.
/// A list that changes between two replies (its length moves) is read again from its start; one that changed and kept its length is read again at the next NETS, which the change answers.
fn kept(svc: u64, all: &mut Vec<u8>) -> bool {
    let base = all.len();
    let mut r = [0u8; LIST];
    let mut total = None;
    loop {
        let have = all.len() - base;
        let mut q = [16u8, 0, 0, 0, 0];
        q[1..].copy_from_slice(&(have as u32).to_le_bytes());
        let n = ferros_sys::call_live(svc, &q, &mut r);
        if n == ferros_sys::ERR || n == ferros_sys::NOTHING || n < 4 {
            return false;
        }
        // WHY the min: the reply's length is the driver's word, held to the buffer it was read into.
        let n = (n as usize).min(r.len());
        let len = u32::from_le_bytes([r[0], r[1], r[2], r[3]]) as usize;
        if total.is_some_and(|t| t != len) {
            all.truncate(base);
            total = None;
            continue;
        }
        total = Some(len);
        all.extend_from_slice(&r[4..n]);
        let have = all.len() - base;
        if have == len {
            return true;
        }
        // WHY: a reply with no bytes short of the length, or bytes past it, would never end the loop or would read as a list; the driver's answers do not add up, and there is no list.
        if n == 4 || have > len {
            return false;
        }
    }
}

fn publish(b: &[u8]) {
    use core::sync::atomic::Ordering;
    {
        let mut c = COPY.lock();
        c.clear();
        c.extend_from_slice(b);
    }
    SEQ.fetch_add(1, Ordering::AcqRel);
}

/// The requests' thread: asleep on ASK while the queue is empty; each request, oldest first, called on the driver (CALL_LIVE: a driver that is not serving fails at once) and its reply byte left in DONE.
pub extern "C" fn asker(grants: u64) -> ! {
    use core::sync::atomic::Ordering;
    let svc = cap(grants, S_WLAN);
    loop {
        // The count read before the queue is looked at: a request queued after the look has moved it, and the wait returns at once.
        let v = ASK.load(Ordering::Acquire);
        let next = {
            let mut q = ASKS.lock();
            if q.is_empty() { None } else { Some(q.remove(0)) }
        };
        let Some((w, q, n, ahead)) = next else {
            ferros_sys::wait_world(&ASK, v, 0);
            continue;
        };
        // A forget of the network joined now, or a disconnect from it: the identity service first (its op 47, held until the change has gone to the person's other devices and fgtw.org, or been given up on), then the driver, which drops the link (docs/WIFI.md "A forget goes out before the link drops"; owner, 2026-12-11: "forget network needs to get broadcasted to the fleet bedfore disconnect").
        // This thread makes both calls in turn, so neither service waits on the other. Whatever the identity service answers, and when it is not serving (the call fails at once), the driver is told: the change then goes out at the next join of the space, as before.
        if ahead {
            let mut m = [0u8; 3 + 32];
            m[0] = 47;
            m[1] = (q[0] != 11) as u8;
            m[2..1 + n].copy_from_slice(&q[1..n]);
            let mut r = [0u8; 4];
            let _ = ferros_sys::call_live(cap(grants, super::S_FGTW), &m[..1 + n], &mut r);
        }
        let mut r = [0u8; 4];
        // JOIN (op 5) and JOIN ONCE (op 18): the passphrase taken from `HAND`, which is zeroed as it is taken, onto this thread's own message after the name, and the message zeroed once the driver has answered. A JOIN ONCE of an open network finds `HAND` empty and carries none.
        let mut m = [0u8; 2 + 32 + PASS_MOST];
        m[..n].copy_from_slice(&q[..n]);
        let mut len = n;
        if q[0] == 5 || q[0] == 18 {
            let mut hand = HAND.lock();
            m[n..n + hand.n].copy_from_slice(&hand.b[..hand.n]);
            len += hand.n;
            hand.wipe();
        }
        // WHY the test: JOIN with no passphrase is the driver's join of an open network (docs/WIFI.md "5 JOIN with no passphrase"), which this path never asks: a JOIN whose passphrase is not there is answered as one the driver cannot use (1), and no call is made.
        let empty = q[0] == 5 && len == n;
        let k = if empty || !granted(grants) { ferros_sys::ERR } else { ferros_sys::call_live(svc, &m[..len], &mut r) };
        for b in m.iter_mut() {
            // SAFETY: a byte of this thread's own message.
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        let byte = if empty { 1 } else if k == ferros_sys::ERR || k == ferros_sys::NOTHING || k < 1 { 255 } else { r[0] as u64 };
        DONE.store(w << 8 | byte, Ordering::Release);
    }
}

/// A request handed to `asker`: [op, name length, name], and whether the identity service is asked first (`ahead`). Its count. Only the main loop asks.
fn ask(op: u8, name: &Name, ahead: bool) -> u64 {
    use core::sync::atomic::Ordering;
    let mut q = [0u8; 2 + 32];
    q[0] = op;
    q[1] = name.n as u8;
    q[2..2 + name.n].copy_from_slice(&name.b[..name.n]);
    let w = ASK.load(Ordering::Acquire) + 1;
    ASKS.lock().push((w, q, 2 + name.n, ahead));
    ASK.store(w, Ordering::Release);
    ferros_sys::wake(&ASK, w);
    w
}

/// A network's name: its SSID's octets (an SSID is octets, not text).
#[derive(Clone, Copy, PartialEq)]
pub struct Name {
    b: [u8; 32],
    n: usize,
}
impl Name {
    fn of(s: &[u8]) -> Name {
        let mut b = [0u8; 32];
        b[..s.len()].copy_from_slice(s);
        Name { b, n: s.len() }
    }
    fn bytes(&self) -> &[u8] {
        &self.b[..self.n]
    }
    /// The name for the page: as text when its octets are UTF-8 with no control characters, else as hexadecimal (the honest form of a name that is not text, as the link's detail writes it).
    fn line(&self) -> Line {
        let mut l = Line::new();
        match core::str::from_utf8(self.bytes()) {
            Ok(t) if !t.chars().any(char::is_control) => {
                l.s(t);
            }
            _ => {
                for b in self.bytes() {
                    let _ = write!(l, "{b:02X}");
                }
            }
        }
        l
    }
}

/// A tap on the picker: a network's row (in range, or remembered and not in range), or the picked network's view's buttons.
#[derive(Clone, Copy, PartialEq)]
pub enum Act {
    /// A row: that network's view. The network by its name, never by its place in a list that is read again between the draw and the tap.
    Open(Name),
    /// The view's Back: the lists again.
    Back,
    /// The passphrase's field: focus, and the system keyboard asked for.
    Field,
    /// The join of an open network, or of one as remembered (CONNECT).
    Connect,
    /// The join of a secured network not remembered, with the passphrase typed in the field (JOIN).
    Join,
    /// The join for this once of a network not remembered, kept nowhere (JOIN ONCE): with the passphrase typed in the field, or with none for an open network.
    Once,
    /// The network joined now left and kept, joined again only when asked (DISCONNECT).
    Disconnect,
    /// Forgotten (two taps).
    Forget,
}

/// What the page says of the last thing done.
#[derive(Clone, Copy, PartialEq)]
enum Said {
    Nothing,
    /// A join under way.
    Joining(Name),
    /// A forget under way: asked, the driver's answer not here yet (for the network joined now it goes to the person's other devices first).
    Forgetting(Name),
    Joined(Name),
    /// A join that did not take: the driver's outcome (1 out of reach, 2 refused, 3 timed out; 0 another network was joined instead), and 5 for an open network that refused (2 names the passphrase).
    Failed(Name, i64),
    /// Connect tapped with a passphrase shorter than WPA2 takes (`PASS_LEAST`), or one the driver would not use: nothing was handed over, or nothing was kept.
    Short,
    /// A request the driver refused, in words.
    Refused(Msg),
}

/// The picker's state, the main loop's: the list as last taken, the network picked, the forget armed, what the page says.
/// The list and its next copy are on the heap, never in the struct: the Map lives in payload_main's frame on the 64 KiB main stack, and a 4 KiB list there (with a 4 KiB copy of COPY in `pass`) grew that frame from 28 to 36 KiB, so the WiFi page's draw (draw_page, the link's detail parsed) ran past the stack's end: the map faulted in the guard page the first time the page opened (the 8a, 2026-11-18, b249: FAR = sp, in SectionBuilder::parse_document's stack probe).
pub struct Picker {
    list: Vec<u8>,
    /// The watch's list copied here first, then swapped in once its sequence count held.
    next: Vec<u8>,
    seen: u32,
    pick: Option<Name>,
    armed: Option<Name>,
    said: Said,
    shown: bool,
    done_seen: u64,
    /// The request asked last (its count, its op, the network), for its reply.
    asked: (u64, u8, Name),
    /// The driver took the join asked last (CONNECT or JOIN answered 0): from then the link's facts are that join's, and `wifi_follow` reads them.
    taken: bool,
    /// The join asked last was of an open network (the list's flags as Connect was tapped), so a refusal is not a passphrase's.
    open_asked: bool,
    /// The passphrase typed into the view's field: here and nowhere else until Connect hands it over.
    pass: Pass,
    /// The field has focus: the display was asked for the system keyboard for the deck (op 99) and its strokes are the field's.
    focus: bool,
    /// The keyboard was seen up since the field took focus (an inset above none): only then does an inset of none mean the keyboard went (its own hide key, or a window that took it), since an inset of none from before the focus may still be on its way.
    up: bool,
    /// The rows the system keyboard covers from the screen's bottom, as the display last said (`Stroke::Inset`); 0 with none up.
    inset: i64,
    /// The strokes taken so far (`STROKES_N`).
    strokes_seen: u64,
    /// How far the view is raised so its field and buttons stand above the keyboard: where it is going, in pixels, and the spring's start toward it (its offset from there and its speed a frame, and the frames since; main.rs `spring`).
    lift_to: f64,
    lift: (f64, f64, i32),
    /// The field's blinkey, the attest screen's (ahau `wave_top`, `blink_next`, `blink_rng`; Photon's, fluor `BlinkTimer`): which end of its wave is bright, when it next flips (on the counter), and its xorshift32 state (fluor's seed).
    /// It flips only while the field has focus (`pass`); with no focus nothing reads these.
    wave_top: bool,
    blink_next: u64,
    blink_rng: u32,
}

impl Picker {
    /// The network's view let go (Back, the page left, the network forgotten, another picked): a forget armed with it, the passphrase typed in its field zeroed, the field's focus and the keyboard with it.
    fn let_go(&mut self, display: u64) {
        self.pick = None;
        self.armed = None;
        self.pass.wipe();
        self.blur(display);
        // The view is gone, and its raise with it: the next view starts where views stand.
        self.lift_to = 0.;
        self.lift = (0., 0., 0);
        if self.said == Said::Short {
            self.said = Said::Nothing;
        }
    }
    /// The field's focus given up: the display told the deck no longer wants the keyboard (op 99 off), which brings it down and zeroes what the display's queue held of the strokes. What is typed stays in the field (the callers that end it wipe it themselves).
    fn blur(&mut self, display: u64) {
        if self.focus {
            self.focus = false;
            self.up = false;
            ferros_sys::window::deck_text_wanted(display, false);
        }
    }
    /// Whether the field has focus.
    pub fn focused(&self) -> bool {
        self.focus
    }
    /// The blinkey's next tick, as the attest screen's (ahau `next_blink`, mirrored here: the two programs share no crate that holds it): a geiger on the display's 10 Hz grid (owner, 2026-11-01: "quantize the blinkey to 10hz, or geiger it"), one to three whole tenths of a second away at random (xorshift32, as Photon's fluor `BlinkTimer` draws its 0 to 300 ms), landing on a tenth of a second of the counter.
    fn next_blink(&mut self) -> u64 {
        let mut r = self.blink_rng;
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        self.blink_rng = r;
        let tenth = freq() / 10;
        (now() / tenth + 1 + (r % 3) as u64) * tenth
    }
    /// The blinkey started again: bright at the top, its next tick a fresh interval away (ahau `entry`: a keystroke restarts it, so it stays solid thru typing; the field taking focus does the same).
    fn blink_fresh(&mut self) {
        self.wave_top = true;
        self.blink_next = self.next_blink();
    }
    /// When the blinkey next flips, on the counter: None while the field has no focus, when nothing ticks.
    /// The main loop's rest ends there (main.rs, with the notes' deadline and the clock's second), so the flip is drawn on its tenth of a second.
    pub fn blink_at(&self) -> Option<u64> {
        self.focus.then_some(self.blink_next)
    }
    /// The helm's Back while the field has focus: the field left, the keyboard down, what was typed zeroed.
    pub fn back(&mut self, display: u64) {
        self.pass.wipe();
        self.blur(display);
        if self.said == Said::Short {
            self.said = Said::Nothing;
        }
    }
    /// Whether row `y` of a screen `h` rows high is under the system keyboard docked for the field: a finger landing there is the keyboard's (its window's, WINDOWS.md "The deck's text fields"), and the map does nothing with it.
    pub fn covers(&self, y: i64, h: i64) -> bool {
        self.inset > 0 && y >= h - self.inset
    }
    /// How far the view is raised now, in whole pixels (`lift`).
    fn lifted(&self) -> i64 {
        libm::round(self.lift_to + spring(self.lift.0, self.lift.1, self.lift.2).0) as i64
    }
    /// The raise aimed at `to`: the spring starts again from where the view stands now at the speed it has, so a change of aim never steps the view or its speed. True when the aim moved.
    fn lift_aim(&mut self, to: f64) -> bool {
        if to == self.lift_to {
            return false;
        }
        let (x, v) = spring(self.lift.0, self.lift.1, self.lift.2);
        self.lift = (self.lift_to + x - to, v, 0);
        self.lift_to = to;
        true
    }
    /// One shown frame of the raise (main.rs `step`): whether it still moves. At rest once both its offset and its speed are under half a pixel, as the strip's spring.
    pub fn lift_step(&mut self) -> bool {
        if self.lift.0 == 0. && self.lift.1 == 0. {
            return false;
        }
        self.lift.2 += 1;
        let (x, v) = spring(self.lift.0, self.lift.1, self.lift.2);
        if x.abs() < 0.5 && v.abs() < 0.5 {
            self.lift = (0., 0., 0);
            return false;
        }
        true
    }
    pub fn new() -> Picker {
        Picker { list: Vec::with_capacity(LIST), next: Vec::with_capacity(LIST), seen: 0, pick: None, armed: None, said: Said::Nothing, shown: false, done_seen: 0, asked: (0, 0, Name::of(&[])), taken: false, open_asked: false, pass: Pass::new(), focus: false, up: false, inset: 0, strokes_seen: 0, lift_to: 0., lift: (0., 0., 0), wave_top: true, blink_next: 0, blink_rng: 0xDEAD_BEEF }
    }
}

/// A network in range, as NETS gives it (pcie1 `nets_reply`).
#[derive(Clone, Copy)]
struct Net {
    name: Name,
    rssi: i8,
    /// SCAN's flags (bit 0 joinable here, bit 1 open, bits 3, 5 and 6 the bands).
    flags: u8,
    noise: i8,
    aps: u16,
    freq: u16,
    width: u16,
    /// 0 not remembered, 1 the person's, 2 the device's.
    kept: u8,
}

/// A network remembered, as KEPT gives it: whose (0 the person's, 1 the device's), whether it is joined only when the person asks (they disconnected from it, or it is open), its name, when this device last joined it.
#[derive(Clone, Copy)]
struct Kept {
    class: u8,
    manual: bool,
    name: Name,
    joined: Option<i64>,
}

/// The lists read (`COPY`'s form): whether a scan runs, the networks in range (strongest first), the remembered ones, and the network joined now. None for lists that are not whole.
/// WHY every length check: the bytes are another process's (the driver's); one that runs short ends the list rather than indexing past it.
fn parse(b: &[u8]) -> Option<(bool, Vec<Net>, Vec<Kept>, Option<Name>)> {
    let split = 4 + u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
    let (b, rest) = (b.get(4..split)?, b.get(split..)?);
    let scanning = *b.first()? != 0;
    let count = *b.get(1)? as usize;
    let mut at = 2;
    let mut nets = Vec::with_capacity(count);
    for _ in 0..count {
        let n = *b.get(at)? as usize;
        let e = b.get(at + 1..at + 1 + n + 10)?;
        if n > 32 {
            return None;
        }
        let u16_at = |k: usize| u16::from_le_bytes([e[n + k], e[n + k + 1]]);
        nets.push(Net { name: Name::of(&e[..n]), rssi: e[n] as i8, flags: e[n + 1], noise: e[n + 2] as i8, aps: u16_at(3), freq: u16_at(5), width: u16_at(7), kept: e[n + 9] });
        at += 1 + n + 10;
    }
    // The count of the remembered networks' changes (4 bytes: the driver's, for its own held call), then the network joined now.
    let n = *b.get(at + 4)? as usize;
    if n > 32 {
        return None;
    }
    let joined = b.get(at + 5..at + 5 + n)?;
    let joined = (n > 0).then(|| Name::of(joined));
    let mut kept = Vec::new();
    let mut at = 0;
    while at < rest.len() {
        let h = rest.get(at..at + 3)?;
        let n = h[2] as usize;
        let e = rest.get(at + 3..at + 3 + n + 8)?;
        if n > 32 {
            return None;
        }
        let when = i64::from_le_bytes(e[n..n + 8].try_into().ok()?);
        kept.push(Kept { class: h[0], manual: h[1] != 0, name: Name::of(&e[..n]), joined: (when != i64::MIN).then_some(when) });
        at += 3 + n + 8;
    }
    Some((scanning, nets, kept, joined))
}

/// WiFi switched off by its status circle (preference 15, bit 1 in the facts' order).
fn switched_off() -> bool {
    ferros_sys::pref(ferros_sys::PREF_RADIOS_OFF) >> 1 & 1 == 1
}

/// The main loop's turn, once a pass: the watch started or stopped as the page shows or goes, the list taken when the watch moved, a request's reply taken. True when the page needs drawing again.
pub fn pass(map: &mut Map, page_shown: bool) -> bool {
    use core::sync::atomic::Ordering;
    // WiFi switched off (its status circle, preference 15 bit 1): no driver runs, so nothing is watched; the page says it is off.
    let page_shown = page_shown && !switched_off();
    let mut dirty = false;
    let display = map.display;
    // What the system keyboard typed for the field since the last pass, and the keyboard's place (`keys`): taken whole, each piece of text zeroed once read.
    let mut enter = false;
    let n = STROKES_N.load(Ordering::Acquire);
    if n != map.wifi.strokes_seen {
        map.wifi.strokes_seen = n;
        let mut got = core::mem::take(&mut *STROKES.lock());
        let p = &mut map.wifi;
        for s in got.iter_mut() {
            match s {
                // Typed: into the field while it has focus, and nowhere otherwise (a stroke that came after the focus went is dropped).
                Stroke::Text(t, k) => {
                    if p.focus && p.pick.is_some() {
                        for &c in &t[..*k] {
                            p.pass.push(c);
                        }
                        p.blink_fresh();
                        if p.said == Said::Short {
                            p.said = Said::Nothing;
                        }
                    }
                    for b in t.iter_mut() {
                        // SAFETY: a byte of the stroke, this loop's own.
                        unsafe { core::ptr::write_volatile(b, 0) };
                    }
                }
                Stroke::Key(ferros_sys::window::KEY_BACKSPACE) if p.focus => {
                    p.pass.pop();
                    p.blink_fresh();
                }
                // Enter is Connect's tap, once the strokes are all in.
                Stroke::Key(ferros_sys::window::KEY_ENTER) if p.focus => enter = true,
                Stroke::Key(_) => {}
                Stroke::Inset(rows) => {
                    p.inset = *rows as i64;
                    if *rows > 0 {
                        p.up = p.focus;
                    } else if p.focus && p.up {
                        // The keyboard went while the field had focus (its own hide key, or a window came onto the glass and took it): the focus goes with it; what is typed stays for Connect.
                        p.blur(display);
                    }
                }
            }
        }
        dirty = true;
    }
    if enter && map.wifi.pass.n > 0 {
        map.wifi_tap(Act::Join);
    }
    let p = &mut map.wifi;
    // The blinkey's tick, when due (ahau `blink`): the wave flips end and the page is drawn again. Only while the field has focus, and not with the screen off, when nothing is shown: the tick then waits for the screen and comes with it.
    if p.focus && now() >= p.blink_next && ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) != 1 {
        p.wave_top = !p.wave_top;
        p.blink_next = p.next_blink();
        dirty = true;
    }
    if page_shown != p.shown {
        p.shown = page_shown;
        let v = if page_shown { SHOWS.fetch_add(1, Ordering::AcqRel) + 1 } else { 0 };
        OPEN.store(v, Ordering::Release);
        ferros_sys::wake(&OPEN, 1);
        // The network's view, a forget armed and a passphrase typed are let go with the page, which shows its lists the next time; what the page said stays for its next showing, but for a join under way, which the page no longer follows.
        p.let_go(display);
        if matches!(p.said, Said::Joining(_)) {
            p.said = Said::Nothing;
        }
        dirty = true;
    }
    let s0 = SEQ.load(Ordering::Acquire);
    if s0 != p.seen {
        p.seen = s0;
        p.next.clear();
        p.next.extend_from_slice(&COPY.lock());
        if p.next != p.list {
            core::mem::swap(&mut p.list, &mut p.next);
            dirty = true;
            // The driver went while it joined (no list): the join is not followed further.
            if matches!(p.said, Said::Joining(_)) && p.list.is_empty() {
                p.said = Said::Refused(Msg::WifiNotAnswering);
            }
        }
    }
    let d = DONE.load(Ordering::Acquire);
    if d != p.done_seen {
        p.done_seen = d;
        let (count, op, name) = p.asked;
        if d >> 8 == count {
            let r = d & 0xFF;
            p.said = match (op, r) {
                (15 | 5 | 18, 0) => {
                    p.taken = true;
                    Said::Joining(name)
                }
                // JOIN's own refusals: a passphrase the driver cannot use (its length; nothing was kept), or the vault took neither list. JOIN ONCE has the first alone: it keeps nothing.
                (5 | 18, 1) => Said::Short,
                (5, 2) => Said::Refused(Msg::CouldNotKeepNetwork),
                // Nothing to join it with: forgotten, or no longer seen open, since the view was drawn.
                (15, 1) => Said::Refused(Msg::NotRemembered),
                (15, 2) => Said::Refused(Msg::CouldNotKeepNetwork),
                // Forgotten: its view closes to the lists, at their top, which say so themselves: the network is no longer among the remembered ones (until 2026-12-11 a sentence said it too).
                (11, 0) => {
                    // The person's list changed: the identity service joins it to their space, so the forget reaches their other devices (docs/WIFI.md "Networks that travel with the identity").
                    super::ring_copy();
                    if p.pick == Some(name) {
                        p.let_go(display);
                        map.scroll = 0;
                    }
                    Said::Nothing
                }
                (11, 1) => Said::Refused(Msg::NotRemembered),
                (11, 2) => Said::Refused(Msg::CouldNotForget),
                // Disconnected: the view stays, its state and its Connect say the rest.
                (17, 0) => {
                    // The mark "joined only when asked" is the person's too.
                    super::ring_copy();
                    Said::Nothing
                }
                (17, 1) => Said::Refused(Msg::NotRemembered),
                (17, 2) => Said::Refused(Msg::CouldNotKeepNetwork),
                _ => Said::Refused(Msg::WifiNotAnswering),
            };
            dirty = true;
        }
    }
    dirty
}

/// The system's blinkey on a page (ahau `blinkey`, which is Photon's, fluor `paint::draw_blinkey`; owner, 2026-11-01: "steal the vertical blinkey"), mirrored: a caret `h` high from `top` at column `x`, its brightness a wave down its height peaking toward the top or the bottom (`wave_top`; each tick flips it), smeared sideways at half the brightness a step, a step a thirty-second of the text's size `px`, over 7 steps either side.
/// The figures are ahau's own: the wave times 100 of 255 (Photon's CURSOR_BRIGHTNESS at its peak), each pixel's value cut to a whole Q14 working value as ahau's is.
/// ahau writes its own surface's pixels; a page has only the display's ops, which are opaque, so each pixel here is a rectangle (op 3) of the colour that pixel comes to over `behind`, the flat fill the caret stands on: the caret's white light first, at α = w² in linear light (the codes are gamma 2), and the fill under it thru what the caret leaves.
/// A pixel that comes to the fill's own code is not sent (the fill is there already), and a column's pixels of one code are one rectangle; the pixels are the same either way.
fn blinkey(b: &mut Batch, sh: &super::sheet::Sheet, x: i64, top: i64, h: i64, px: i64, wave_top: bool, behind: u32) {
    let step = px as f32 / (1 << 5) as f32;
    let reach = (7. * step) as i64;
    let half = h / 2;
    // The fill's darkness a channel, in linear light.
    let dark = [16u32, 8, 0].map(|s| {
        let v = (behind >> s & 0xFF) as f32 * (1. / 255.);
        1. - v * v
    });
    for dx in -reach..=reach {
        let fall = libm::exp2f(-(dx.unsigned_abs() as f32) / step);
        // The run of rows of one colour being gathered in this column: its first row and its colour.
        let mut run = (top, behind);
        // One row past the caret's last ends the column's last run: there the colour is the fill's.
        for y in top..=top + h {
            let colour = if y == top + h {
                behind
            } else {
                let t = (y - top - half) as f32 / half as f32;
                let wave = if wave_top { (1. - t * t) * (1. - t) * (1. - t) } else { (1. - t * t) * (1. + t) * (1. + t) } * 100.;
                // A byte's worth in white's Q14 (times 64), cut to a whole value as ahau's.
                let w = (wave * (1 << 6) as f32 * fall) as u64 as f32 * (1. / (1 << 14) as f32);
                // Front to back: the caret's light at α = w², then the fill's darkness thru what is left. The wave peaks at 27/16 of 100 of 255, so α is under a half and what is left is never negative.
                let left = 1. - w * w;
                super::look::code(dark.map(|d| 1. - left * d))
            };
            if colour != run.1 {
                if run.1 != behind {
                    sh.rect(b, x + dx, run.0, x + dx + 1, y, run.1);
                }
                run = (y, colour);
            }
        }
    }
}

impl Map {
    /// A tap on the picker.
    pub(super) fn wifi_tap(&mut self, act: Act) {
        let display = self.display;
        let p = &mut self.wifi;
        // A tap anywhere but on the field or its Connect buttons leaves the field: the keyboard goes down, what is typed stays.
        if !matches!(act, Act::Field | Act::Join | Act::Once) {
            p.blur(display);
        }
        match act {
            // A row: that network's view, at its top.
            Act::Open(name) => {
                p.let_go(display);
                p.pick = Some(name);
                self.scroll = 0;
            }
            // Back: the lists, at their top.
            Act::Back => {
                p.let_go(display);
                self.scroll = 0;
            }
            // The field tapped: focus, and the system keyboard asked of the display for the deck (op 99); it docks under the page and its strokes come by `keys`. A display that refuses (a window came onto the glass this instant, or a display from before the op) leaves the field as it was, said on the console.
            Act::Field => {
                if p.pick.is_some() && !p.focus {
                    if ferros_sys::window::deck_text_wanted(display, true) {
                        p.focus = true;
                        p.up = false;
                        p.blink_fresh();
                    } else {
                        console(self.grants, b"map: the display did not give the WiFi page's field the keyboard (op 99 refused)\n");
                    }
                }
            }
            // The join with the passphrase typed (the button takes this tap only once `PASS_LEAST` characters are typed, `wifi_rows`; the keyboard's enter comes here at any length).
            // WHY the length test: WPA2 takes 8 to 63 characters (`PASS_LEAST`, `PASS_MOST`) and the driver refuses a shorter one; said here with nothing handed over, so what is typed stays in the field to be added to.
            Act::Join => {
                if let Some(name) = p.pick {
                    if p.pass.n < PASS_LEAST {
                        p.said = Said::Short;
                    } else {
                        // Handed over: into `HAND` for `asker`'s JOIN, and the field's own buffer zeroed at once; the keyboard goes down.
                        {
                            let mut hand = HAND.lock();
                            hand.wipe();
                            hand.b[..p.pass.n].copy_from_slice(&p.pass.b[..p.pass.n]);
                            hand.n = p.pass.n;
                        }
                        p.pass.wipe();
                        p.blur(display);
                        let w = ask(5, &name, false);
                        p.asked = (w, 5, name);
                        p.taken = false;
                        p.open_asked = false;
                        p.said = Said::Joining(name);
                        p.armed = None;
                    }
                }
            }
            // The join for this once (the button takes this tap under Connect's own conditions, `wifi_rows`): JOIN ONCE with what is typed, or with nothing for an open network. The driver keeps it in no list, so the identity service never sees it.
            // WHY the length test: as Join's, for a secured network; an open one has no passphrase and none is handed over.
            Act::Once => {
                if let Some(name) = p.pick {
                    let open = parse(&p.list).is_some_and(|(_, nets, _, _)| nets.iter().any(|n| n.name == name && n.flags & 3 == 2));
                    if !open && p.pass.n < PASS_LEAST {
                        p.said = Said::Short;
                    } else {
                        {
                            let mut hand = HAND.lock();
                            hand.wipe();
                            if !open {
                                hand.b[..p.pass.n].copy_from_slice(&p.pass.b[..p.pass.n]);
                                hand.n = p.pass.n;
                            }
                        }
                        p.pass.wipe();
                        p.blur(display);
                        let w = ask(18, &name, false);
                        p.asked = (w, 18, name);
                        p.taken = false;
                        p.open_asked = open;
                        p.said = Said::Joining(name);
                        p.armed = None;
                    }
                }
            }
            // The join asked (the button takes this tap only while the network can be joined, `wifi_rows`); its outcome is followed once the driver has taken it (`taken`).
            Act::Connect => {
                if let Some(name) = p.pick {
                    let w = ask(15, &name, false);
                    p.asked = (w, 15, name);
                    p.taken = false;
                    p.open_asked = parse(&p.list).is_some_and(|(_, nets, _, _)| nets.iter().any(|n| n.name == name && n.flags & 3 == 2));
                    p.said = Said::Joining(name);
                    p.armed = None;
                }
            }
            // The network joined now left (the button is drawn only on its view): kept, and joined again only when asked.
            Act::Disconnect => {
                if let Some(name) = p.pick {
                    let w = ask(17, &name, true);
                    p.asked = (w, 17, name);
                    p.armed = None;
                }
            }
            // Two taps: the first arms it, the second forgets it.
            Act::Forget => {
                if let Some(name) = p.pick {
                    if p.armed == Some(name) {
                        // The network joined now: its forget goes to the person's other devices first, over this link. Any other is forgotten at once.
                        let joined = parse(&p.list).is_some_and(|(_, _, _, j)| j == Some(name));
                        let w = ask(11, &name, joined);
                        p.asked = (w, 11, name);
                        p.armed = None;
                        // Said until the driver has answered (`pass`): for the network joined now that is once a fleet device or fgtw.org holds the forget.
                        p.said = Said::Forgetting(name);
                    } else {
                        p.armed = Some(name);
                    }
                }
            }
        }
    }

    /// The passphrase field's focus given up by a tap elsewhere on the page (main.rs `tap_inner`): the keyboard goes down, what is typed stays.
    pub(super) fn wifi_blur(&mut self) {
        let display = self.display;
        self.wifi.blur(display);
    }

    /// How far the network's view is raised now (`Picker::lifted`).
    pub(super) fn wifi_lift(&self) -> i64 {
        self.wifi.lifted()
    }

    /// How a join the page asked goes, read from the WiFi link's facts and its detail (the network joined): STATE 2 with this network's name joined, the driver's JOIN measure 1 to 3 failed, another network's name joined instead failed. Read as the page draws, which its link's bell brings, and only once the driver has taken the request (`taken`: it publishes the join under way before it answers, so nothing read after is an earlier join's).
    fn wifi_follow(&mut self) {
        let Said::Joining(name) = self.wifi.said else { return };
        if !self.wifi.taken {
            return;
        }
        let f = ferros_sys::facts();
        // The WiFi link's measures: facts 41 to 48 (33 + 8 × link 1).
        let wifi = |kind: u16| f.0[41..49].iter().filter_map(|&m| ferros_sys::measure_of(m)).find(|m| m.0 == kind).map(|m| m.1);
        let (state, join) = (wifi(ferros_sys::measure::STATE), wifi(ferros_sys::measure::JOIN));
        if let Some(o @ 1..=3) = join {
            self.wifi.said = Said::Failed(name, if o == 2 && self.wifi.open_asked { 5 } else { o });
            return;
        }
        if state == Some(2) {
            match self.wifi_joined() {
                Some(j) if j == name => {
                    // Joined: the driver has written its time into the person's list, and the identity service is told, so the network reaches their other devices.
                    ring_copy();
                    self.wifi.said = Said::Joined(name)
                }
                Some(_) => self.wifi.said = Said::Failed(name, 0),
                None => {}
            }
        }
    }

    /// The network joined now, from the WiFi link's detail (its `ssid`, read with the Settings capability).
    fn wifi_joined(&self) -> Option<Name> {
        let mut doc = [0u8; 1 << 10];
        let n = ferros_sys::detail(cap(self.grants, S_SETTINGS), ferros_sys::control::WIFI, &mut doc)?;
        // WHY the bound: the kernel returns the document's whole length, which may be past the buffer; a document not held whole is not read.
        if n == 0 || n > doc.len() {
            return None;
        }
        let fields = ferros_detail::parse(ferros_sys::control::WIFI, &doc[..n])?;
        fields.iter().find(|(f, _, _)| *f == "ssid").and_then(|(_, _, v)| match v {
            ferros_detail::vsf::VsfType::nw(s) => Some(Name::of(s.as_bytes())),
            _ => None,
        })
    }

    /// Whether the WiFi page shows one network's view in place of everything else on it (a network picked, WiFi on, the list granted): `draw_page` then draws `wifi_rows` alone, as the Deck page draws a thing's card in place of its list.
    pub(super) fn wifi_detail(&self) -> bool {
        self.wifi.pick.is_some() && !switched_off() && granted(self.grants)
    }

    /// The picker's rows on the WiFi page, from `y` on, in the page's own look (`draw_page`'s rows, facts, buttons and headings).
    /// With no network picked, the lists: what the page says of the last thing done, the networks in range, each a row that opens its view (its name, and its signal or "connected"), then the networks remembered and not in range, each a row likewise.
    /// With one picked (owner, 2026-12-07: "once you do it brings you to details with only that network and about that SSID"), that network's view and nothing else: Back, its name, what the page says, its measures, its security, whose list keeps it and when it was last joined, its buttons.
    pub(super) fn wifi_rows(&mut self, b: &mut Batch, y: &mut i64, sh: &super::sheet::Sheet) {
        // Switched off: the switch and the state above say so, and there is nothing to pick from.
        if switched_off() {
            return;
        }
        let (cx, hit, uq) = (sh.cx, sh.hit, sh.uq);
        let uu = |n: i64, d: i64| n * uq / (d << 8);
        let (gut, edge) = (sh.gutter(), sh.edge());
        let small = uu(5, 4);
        let f = ferros_sys::numbers(Style::Glyphs);
        // Only the rows in the page's band (and a row past either edge) are sent: sixteen networks would be most of a frame's ops. A row out of the band is laid out (its height counts, as the page scrolls, and its place on its card is kept) and never drawn or tapped.
        let (_, band_top, band_bottom) = self.bands();
        let seen = move |y: i64| y > band_top - uu(3, 1) && y < band_bottom + uu(3, 1);
        // A row on the open card (the page's cards, sheet.rs), or only its place on it when it is out of the band.
        let place = move |b: &mut Batch, y: i64| {
            if seen(y) {
                sh.row(b, y);
            } else {
                sh.more(b, y);
                sh.at(y);
            }
        };
        // Each list under its section label, a card of its own.
        let header = |b: &mut Batch, y: &mut i64, t: &str| sh.label(b, y, t);
        // Words from `x` (aligned left 0, centred 1), wrapped at spaces to `width` by the typeface's average advance (five eighths of its size), as `draw_page`'s rows are; `y` is left on the last line's baseline.
        let lines = |b: &mut Batch, y: &mut i64, px: i64, colour: u32, x: i64, align: u8, width: i64, t: &str| {
            let fits = (width * 8 / (px * 5)) as usize;
            let mut rest = t;
            loop {
                let cut = if rest.len() <= fits {
                    rest.len()
                } else {
                    let mut k = fits;
                    while !rest.is_char_boundary(k) {
                        k -= 1;
                    }
                    rest[..k].rfind(' ').map_or(k, |k| k + 1)
                };
                // WHY: a line that takes nothing (fewer than one character fits) would leave `rest` as it was and never end the loop. PROOF: every other case cuts at least one byte. A line takes at least its first character.
                let cut = if cut == 0 { rest.chars().next().map_or(rest.len(), char::len_utf8) } else { cut };
                if seen(*y) {
                    b.text(x, *y, px as u16, colour, align, rest[..cut].trim_end());
                }
                rest = rest[cut..].trim_start();
                if rest.is_empty() {
                    break;
                }
                *y += uu(3, 2);
            }
        };
        // A line of words on the open card, left from the gutter, wrapped to the card's width.
        let words = |b: &mut Batch, y: &mut i64, colour: u32, t: &str| {
            place(b, *y);
            lines(b, y, small, sh.ink(colour), gut, 0, edge - gut, t);
            sh.at(*y);
            *y += uu(3, 1);
        };
        // A heading on the page's ground, centred, the open card closed over it (as `draw_page`'s row at a heading's size, a kist's name over its card): wrapped to the cards' width.
        let heading = |b: &mut Batch, y: &mut i64, t: &str| {
            sh.close(b, y);
            lines(b, y, uu(3, 2), white(), cx, 1, sh.cr - sh.cl, t);
            *y += uu(3, 1);
        };
        // A fact: its name at the gutter in the family's note colour, its value at the edge.
        let fact = |b: &mut Batch, y: &mut i64, name: &str, value: &str| {
            let y0 = *y;
            place(b, y0);
            *y += uu(2, 1) + uu(1, 4);
            if !seen(y0) {
                return;
            }
            b.text(gut, y0, small as u16, sh.look.note, 0, name);
            b.text(edge, y0, small as u16, white(), 2, value);
        };
        // A row that opens something (a network's view), as Connections' rows: its name at the gutter, its value before the chevron at the edge, tappable across the card.
        let door = |m: &mut Map, b: &mut Batch, y: &mut i64, name: &str, value: &str, a: Act| {
            let y0 = *y;
            place(b, y0);
            *y += uu(3, 1);
            if !seen(y0) {
                return;
            }
            b.text(gut, y0, small as u16, white(), 0, name);
            b.text(edge - uu(2, 1), y0, small as u16, sh.look.note, 2, value);
            sh.chevron(b, y0);
            sh.tap(m, y0 - uu(2, 1), y0 + uu(1, 1), Choice::Wifi(a));
        };
        // A button: the page's (sheet.rs colours): the family's control colour, the theme's plain fill while a finger is down on it or while armed. With no act it is greyed, as the Deck page's disabled pill: the card's own fill, a dim edge and label, and no row among the taps.
        let button = |m: &mut Map, b: &mut Batch, y: &mut i64, t: &str, armed: bool, a: Option<Act>| {
            place(b, *y);
            if !seen(*y) {
                *y += uu(3, 1);
                return;
            }
            let look = match a {
                Some(a) => {
                    let plain = ferros_sys::theme::current().button[0];
                    let down = armed || m.pressed == Some(Choice::Wifi(a));
                    [if down { plain } else { sh.look.control }, sh.look.rim, sh.look.ground, white()]
                }
                None => [sh.look.card, dim(), dim(), dim()],
            };
            b.button(cx, *y - uu(1, 2), uu(16, 1), uu(2, 1), uu(5, 4), look, t);
            if let Some(a) = a {
                sh.tap(m, *y - uu(2, 1), *y + uu(1, 1), Choice::Wifi(a));
            }
            *y += uu(3, 1);
        };
        // A text field (owner, 2026-12-11: "make the passphrase box dk grey with light grey 'passphrase' text, then normal bright text whilist typing passphrase"): a well in the card, the theme's plain dark grey (`fill`, the theme's plane) inside the pill's edge, which is the family's accent while the field has focus; its words `t` in `ink`; with focus (`caret`: which end of the blinkey's wave is bright) the blinkey where the words end. Tappable across the card.
        // Three layers, front to back: the words, the blinkey, the pill with no label of its own. The words are the page's text op and not the pill's label so the blinkey goes under them: the page's ops are opaque, and a blinkey in front would cut the last letter's edge where the attest screen's lets it show thru; under bright letters the two read the same, the caret being white light.
        let field = |m: &mut Map, b: &mut Batch, y: &mut i64, t: &str, ink: u32, caret: Option<bool>| {
            place(b, *y);
            if !seen(*y) {
                *y += uu(3, 1);
                return;
            }
            let (cy, high, well) = (*y - uu(1, 2), uu(2, 1), fill());
            // The words' width as the display's typeface sets them (op 28, quarter pixels). None from a display that does not answer it: the words are still drawn, centred by the display itself, and no blinkey, whose place is then not known.
            let tw = if t.is_empty() { Some(0) } else { ferros_sys::window::width(m.display, small as u16, t.as_bytes()).map(|q| q as i64) };
            // The baseline a pill gives its label (display op 47: the ink's middle 0.36 em over the baseline, the display's own figure), so these words sit where a button's do.
            let base = cy + libm::round(small as f64 * 0.36) as i64;
            if !t.is_empty() {
                b.text(cx, base, small as u16, ink, 1, t);
            }
            if let (Some(wave_top), Some(tw)) = (caret, tw) {
                // Where the centred words end, and the attest screen's proportions (ahau `entry_line`): from seven eighths of the text's size over the baseline, seventeen sixteenths high.
                blinkey(b, sh, cx + (tw + 4) / 8, base - small * 7 / 8, small * 17 / 16, small, wave_top, well);
            }
            // WHY the max: the pill grows for words wider than it, as the display's own pill grows for its label (op 47), which this pill no longer holds. PROOF: `room` counts characters by the typeface's average advance, so a line of wide letters (W) is wider than the pill and would run past its edge.
            let wide = tw.map_or(uu(16, 1), |tw| uu(16, 1).max(tw / 4 + high));
            let rim = if caret.is_some() { sh.look.accent } else { sh.look.rim };
            b.button(cx, cy, wide, high, small, [well, rim, rim, ink], "");
            sh.tap(m, *y - uu(2, 1), *y + uu(1, 1), Choice::Wifi(Act::Field));
            *y += uu(3, 1);
        };
        let measure = |kind: u16, v: i64| {
            let mut l = Line::new();
            let what = measure_words(&mut l, f, kind, v);
            (what, l)
        };
        if !granted(self.grants) {
            header(b, y, tr(Msg::NetworksInRange));
            words(b, y, white(), tr(Msg::NoNetworkList));
            return;
        }
        // The join followed only on the page drawn live (the layout passes and a neighbour's slide draw it too, and need not read the facts again).
        if hit {
            self.wifi_follow();
        }
        let said = match self.wifi.said {
            Said::Nothing => None,
            Said::Joining(n) => Some(say(Say::JoiningNet(n.line().as_str()))),
            Said::Joined(n) => Some(say(Say::JoinedNet(n.line().as_str()))),
            Said::Forgetting(_) => {
                let mut l = Line::new();
                l.s(tr(Msg::ForgettingNetwork));
                Some(l)
            }
            Said::Failed(n, 1) => Some(say(Say::OutOfReach(n.line().as_str()))),
            Said::Failed(n, 2) => Some(say(Say::RefusedPassphrase(n.line().as_str()))),
            Said::Failed(n, 5) => Some(say(Say::RefusedJoin(n.line().as_str()))),
            Said::Failed(n, _) => Some(say(Say::DidNotAnswer(n.line().as_str()))),
            Said::Short => Some(say(Say::PassphraseLength { min: PASS_LEAST as u64, max: PASS_MOST as u64 })),
            Said::Refused(m) => {
                let mut l = Line::new();
                l.s(tr(m));
                Some(l)
            }
        };
        let (pick, armed) = (self.wifi.pick, self.wifi.armed);
        let parsed = parse(&self.wifi.list);
        // One network's view: only it, the lists not drawn. A list that is not whole (the driver restarting) reads as no networks, so the view stays with its way back.
        if let Some(name) = pick {
            let (_, nets, kept, joined) = parsed.unwrap_or_default();
            let n = nets.iter().find(|n| n.name == name);
            let k = kept.iter().find(|k| k.name == name);
            let now = joined == Some(name);
            // Back a card of its own (the Deck page's card likewise); the helm's Back does the same (`back_step`).
            button(self, b, y, tr(Msg::Back), false, Some(Act::Back));
            heading(b, y, name.line().as_str());
            if let Some(l) = &said {
                words(b, y, white(), l.as_str());
            }
            if now {
                fact(b, y, tr(Msg::State), tr(Msg::Connected));
            } else if n.is_none() {
                fact(b, y, tr(Msg::State), tr(Msg::NotSeenLastScan));
            }
            let mut joinable = false;
            if let Some(n) = n {
                // Its measures (owner, 2026-11-03: many dimensions as numbers, never bars), each in the device's base.
                let mut facts: [Option<(&str, Line)>; 4] = [None, None, None, None];
                facts[0] = Some(measure(ferros_sys::measure::RSSI, n.rssi as i64 * 1000));
                if n.noise != 0 {
                    facts[1] = Some(measure(ferros_sys::measure::SNR, (n.rssi as i64 - n.noise as i64) * 1000));
                }
                if n.freq != 0 {
                    facts[2] = Some(measure(ferros_sys::measure::FREQ, n.freq as i64 * 1000));
                }
                if n.width != 0 {
                    facts[3] = Some(measure(ferros_sys::measure::BANDWIDTH, n.width as i64 * 1000));
                }
                for (what, l) in facts.iter().flatten() {
                    fact(b, y, what, l.as_str());
                }
                let mut aps = Line::new();
                if let Ok(tatau::Out::Nothing) = tatau::count(&mut aps, f, n.aps as u64, 1) {
                    aps.s("0");
                }
                fact(b, y, tr(Msg::AccessPoints), aps.as_str());
                // The bands it answered on (flags bits 5, 3, 6: 2.4, 5 and 6 GHz).
                let mut bands = Line::new();
                for (bit, band) in [(5, "2.4 GHz"), (3, "5 GHz"), (6, "6 GHz")] {
                    if n.flags >> bit & 1 != 0 {
                        if bands.n > 0 {
                            bands.s(", ");
                        }
                        bands.s(band);
                    }
                }
                if bands.n > 0 {
                    fact(b, y, tr(Msg::Band), bands.as_str());
                }
                joinable = n.flags & 1 != 0;
                // A name seen both as WPA2 personal and open reads as WPA2 personal: the open answer is never the one joined.
                let security = if joinable { Msg::Wpa2Personal } else if n.flags & 2 != 0 { Msg::SecurityOpen } else { Msg::SecurityOther };
                fact(b, y, tr(Msg::Security), tr(security));
            }
            // Whose list keeps it, and when this device last joined it.
            if let Some(k) = k {
                words(b, y, grey(), tr(if k.class == 0 { Msg::KeptForYou } else { Msg::KeptForDevice }));
                // Why it sits there unjoined: the person disconnected from it, or it is open (the driver joins neither by itself).
                if k.manual && !now {
                    words(b, y, grey(), tr(Msg::JoinedOnlyByTap));
                }
                let mut when = Line::new();
                match k.joined {
                    // Eagle time to the wall clock in the zone, for the eye only (tatau writes it in the device's base); the epoch itself is a network kept before 2026-11-18, joined at a time not kept.
                    Some(t) if t != 0 => {
                        let _ = ferros_sys::date_time(&mut when, f, t, ferros_sys::zone());
                    }
                    Some(_) => {
                        when.s("-");
                    }
                    None => {
                        when.s(tr(Msg::NotJoinedYet));
                    }
                }
                fact(b, y, tr(Msg::LastJoined), when.as_str());
            }
            // Its passphrase's field and its buttons, a card of their own.
            sh.close(b, y);
            if let (Some(n), false) = (n, now) {
                // Open: seen with no security and not as WPA2 personal (a name answering both ways is joined with its passphrase, never open).
                let open = n.flags & 3 == 2;
                // Secured, joinable here and not remembered: the passphrase is typed into the field.
                let typed = joinable && k.is_none();
                if typed {
                    // What is typed, as typed (the attest screen's network page shows a passphrase the same way), in the page's bright text; a line longer than the pill shows its end, where the typing is.
                    // While empty and not in focus, the word for what goes there in the theme's light grey (its secondary text, `grey`); a tap takes the word away at once and puts the blinkey there (owner, 2026-12-11: "show the blinkie when you tap in the passphrase box and make the passphrase text go bye bye"), and focus lost with nothing typed brings it back.
                    // WHY the max: a pill narrower than a character's advance would give no room at all, and the line's end must still show one character.
                    let room = ((uu(14, 1) * 8 / (small * 5)) as usize).max(1);
                    let pass = &self.wifi.pass;
                    let caret = self.wifi.focus.then_some(self.wifi.wave_top);
                    let mut l = Line::new();
                    let mut ink = white();
                    if pass.n == 0 {
                        if caret.is_none() {
                            l.s(tr(Msg::Passphrase));
                            ink = grey();
                        }
                    } else {
                        let from = if pass.n > room { pass.n - room } else { 0 };
                        if from > 0 {
                            l.s("\u{2026}");
                        }
                        // The buffer holds printable ASCII alone (`Pass::push`), so it is text.
                        l.s(core::str::from_utf8(&pass.b[from..pass.n]).unwrap_or(""));
                    }
                    field(self, b, y, l.as_str(), ink, caret);
                    for c in l.b.iter_mut() {
                        // SAFETY: a byte of this line, which held what the field shows.
                        unsafe { core::ptr::write_volatile(c, 0) };
                    }
                } else if !joinable && !open {
                    words(b, y, dim(), say(Say::SecurityUnsupported(name.line().as_str())).as_str());
                }
                // The one Connect button: live at once for an open or a remembered network (CONNECT); for a secured network not remembered, greyed and taking no tap until the field holds a passphrase the network could have (`PASS_LEAST` characters, WPA2's own least: owner, 2026-12-11, "and networks allow one character passphrases?"), then the join with what is typed (JOIN); greyed, taking no tap, for a security this device cannot join and while a join of it is under way.
                // Greyed and live are the button's two looks, as every greyed button of the page's: the change between them is a step at the stroke, as theirs is at their own cause.
                let act = if open || joinable && k.is_some() {
                    Some(Act::Connect)
                } else if typed && self.wifi.pass.n >= PASS_LEAST {
                    Some(Act::Join)
                } else {
                    None
                };
                let act = act.filter(|_| self.wifi.said != Said::Joining(name));
                if k.is_some() || !(typed || open) {
                    button(self, b, y, tr(Msg::Connect), false, act);
                } else {
                    // Not remembered: the two ways to join it, live and greyed together (owner, 2026-12-11: "connect and remember or connect temporary").
                    button(self, b, y, tr(Msg::ConnectRemember), false, act);
                    button(self, b, y, tr(Msg::ConnectOnce), false, act.map(|_| Act::Once));
                }
            } else if !now {
                // Not in range: nothing to connect to, the button greyed.
                button(self, b, y, tr(Msg::Connect), false, None);
            } else {
                // Joined now: Disconnect where the others have Connect.
                button(self, b, y, tr(Msg::Disconnect), false, Some(Act::Disconnect));
            }
            // A remembered one can be forgotten (two taps), in range or not, and so can the one joined now, whatever the lists say of it.
            if k.is_some() || now {
                let armed = armed == Some(name);
                // Greyed while its forget is on its way.
                let going = self.wifi.said == Said::Forgetting(name);
                button(self, b, y, tr(if armed { Msg::TapAgainForget } else { Msg::Forget }), armed, (!going).then_some(Act::Forget));
            }
            // The view raised above the keyboard while the field has focus: by as much as its last button's row would stand under the keyboard's top were the view not raised, and by nothing once the focus or the keyboard is gone. Aimed here, on the page drawn live, and moved by the page's spring a shown frame at a time (`lift_step`), so the view never steps.
            // WHY the max: a view whose buttons already stand above the keyboard is not raised (a negative raise would push it down under its own heading's place); the aim is where the view rests, not a value on its way.
            if hit {
                let top = self.h - self.wifi.inset;
                let over = if self.wifi.focus && self.wifi.inset > 0 { (*y - uu(1, 1) + self.wifi.lifted() - top).max(0) } else { 0 };
                if self.wifi.lift_aim(over as f64) {
                    self.settling = true;
                    self.frame_seen = None;
                }
            }
            return;
        }
        header(b, y, tr(Msg::NetworksInRange));
        if let Some(l) = &said {
            words(b, y, white(), l.as_str());
        }
        let Some((scanning, nets, kept, joined)) = parsed else {
            words(b, y, white(), tr(if self.wifi.list.is_empty() { Msg::WifiStarting } else { Msg::NoNetworkList }));
            return;
        };
        if nets.is_empty() {
            words(b, y, white(), tr(if scanning { Msg::LookingForNetworks } else { Msg::NoNetworksFound }));
        }
        // Every network the driver's scan holds, and every remembered one: a row each, drawn only in the page's band (until 2026-12-07 sixteen of each, so a remembered network past the sixteenth strongest in range had no row at all, and no way to its Forget).
        for n in nets.iter() {
            let now = joined == Some(n.name);
            let mut v = Line::new();
            if now {
                v.s(tr(Msg::Connected));
            } else {
                v = measure(ferros_sys::measure::RSSI, n.rssi as i64 * 1000).1;
                if n.kept != 0 {
                    v.s(", ");
                    v.s(tr(Msg::KeptTag));
                }
            }
            door(self, b, y, n.name.line().as_str(), v.as_str(), Act::Open(n.name));
        }
        // The remembered networks the last scan did not see: each its row, its view the place to forget it.
        header(b, y, tr(Msg::NetworksRemembered));
        let away: Vec<&Kept> = kept.iter().filter(|k| !nets.iter().any(|n| n.name == k.name)).collect();
        if kept.is_empty() {
            words(b, y, white(), tr(Msg::NoneYet));
        }
        for k in away.iter() {
            door(self, b, y, k.name.line().as_str(), tr(Msg::NotSeenLastScan), Act::Open(k.name));
        }
        words(b, y, dim(), tr(Msg::NetworksKeptNote));
    }
}
