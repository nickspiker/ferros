//! The WiFi page's picker (docs/WIFI.md "The picker"; owner, 2026-11-18, on the Pro out and about: "there is no ssid connect option or anything"): the networks in range, the networks remembered, a network picked, its passphrase typed on the keyboard, the join, and a remembered network forgotten.
//! A network picked has a view of its own in the lists' place (owner, 2026-12-07: "let's make each SSID an entry that you tap on ... once you do it brings you to details with only that network and about that SSID"): its measures as numbers (never bars) and its buttons, Back (its button, or the helm's) the way to the lists again.
//! It is the WiFi link's page, under its switch: the page the radios corner's WiFi circle opens (dragged toward the centre, WINDOWS.md "The corners": "Top right, the radios: connections, WiFi join") and the one Settings and Connections reach.
//! The list comes from a thread holding the driver's NETS (payloads/pcie1 op 12) while the page shows, answered as networks are found, and reading the remembered networks after each answer (KEPT, op 16, in as many replies as they take: as many as the person keeps); forgetting, joining and disconnecting go thru a second thread, so the page never waits on the driver.
//! The view of the network joined now has Disconnect where the others have Connect (owner, 2026-12-07: "I'd suspect disconnect should be an option too? And to make the options easy I'd just make disconnect automatically disable auto connect without some weird separate option"): the driver leaves it, keeps it, and joins it again only at a tap on its Connect.
//! The passphrase is typed on a screen of the keyboard's process (ahau) that is that network's page (its name, the field, Connect; the helm's Back leaves it; owner, 2026-12-07, of the words' screen it was: "the wifi one is super not intuitive, plus it brings you to the attest screen"), asked for thru the identity service's words (fgtw op 15 [4, name]) as the People and Fleet pages ask for theirs. Its Connect hands name and passphrase straight to the driver's JOIN (pcie1 op 5): the passphrase never passes thru the map, which follows the join from the link's facts once that screen has gone.
//! The view's one Connect button (owner, 2026-12-07: "a greyed out connect button, unless it's unsecured or you typed the phrasey thing"): for an open or a remembered network it asks the driver's CONNECT (op 15); for a WPA2 network not remembered it is the step to the passphrase's screen, one tap to the field; greyed, taking no tap, for a network out of range or of a security this device cannot join.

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
/// The requests for the driver (FORGET, CONNECT), oldest first: each its count, its bytes and their length. ASK is the count of the last one asked; the driver's reply byte comes back in DONE as the count << 8 | the byte (255: no driver answered).
/// A queue, not one slot (until 2026-12-07): two asked before `asker` wakes, and neither may be lost.
static ASK: AtomicU64 = AtomicU64::new(0);
static ASKS: ferros_heap::SpinLock<Vec<(u64, [u8; 2 + 32], usize)>> = ferros_heap::SpinLock::new(Vec::new());
static DONE: AtomicU64 = AtomicU64::new(0);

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
        let Some((w, q, n)) = next else {
            ferros_sys::wait_world(&ASK, v, 0);
            continue;
        };
        let mut r = [0u8; 4];
        let k = if granted(grants) { ferros_sys::call_live(svc, &q[..n], &mut r) } else { ferros_sys::ERR };
        let byte = if k == ferros_sys::ERR || k == ferros_sys::NOTHING || k < 1 { 255 } else { r[0] as u64 };
        DONE.store(w << 8 | byte, Ordering::Release);
    }
}

/// A request handed to `asker`: [op, name length, name]. Its count. Only the main loop asks.
fn ask(op: u8, name: &Name) -> u64 {
    use core::sync::atomic::Ordering;
    let mut q = [0u8; 2 + 32];
    q[0] = op;
    q[1] = name.n as u8;
    q[2..2 + name.n].copy_from_slice(&name.b[..name.n]);
    let w = ASK.load(Ordering::Acquire) + 1;
    ASKS.lock().push((w, q, 2 + name.n));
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
    /// Its passphrase's screen (the keyboard's process): typed there and joined from there.
    Type,
    /// The join of an open network, or of one as remembered (CONNECT).
    Connect,
    /// The network joined now left and kept, joined again only when asked (DISCONNECT).
    Disconnect,
    /// Forgotten (two taps).
    Forget,
}

/// What the page says of the last thing done.
#[derive(Clone, Copy, PartialEq)]
enum Said {
    Nothing,
    /// The passphrase's screen asked for this network.
    Typing(Name),
    /// A join under way.
    Joining(Name),
    Joined(Name),
    /// A join that did not take: the driver's outcome (1 out of reach, 2 refused, 3 timed out; 0 another network was joined instead), and 5 for an open network that refused (2 names the passphrase).
    Failed(Name, i64),
    Forgot(Name),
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
    /// The driver took the join asked last (CONNECT answered 0, or the passphrase's screen left with a join under way): from then the link's facts are that join's, and `wifi_follow` reads them.
    taken: bool,
    /// The passphrase's screen was seen in front since it was asked for (`Said::Typing`): once it is gone again, what it did is read (`pass`).
    covered: bool,
    /// The join asked last was of an open network (the list's flags as Connect was tapped), so a refusal is not a passphrase's.
    open_asked: bool,
}

impl Picker {
    /// The network's view let go (Back, the page left, the network forgotten): a forget armed with it, and a passphrase's screen asked for and not followed further.
    fn let_go(&mut self) {
        self.pick = None;
        self.armed = None;
        if matches!(self.said, Said::Typing(_)) {
            self.said = Said::Nothing;
        }
    }
    pub fn new() -> Picker {
        Picker { list: Vec::with_capacity(LIST), next: Vec::with_capacity(LIST), seen: 0, pick: None, armed: None, said: Said::Nothing, shown: false, done_seen: 0, asked: (0, 0, Name::of(&[])), taken: false, covered: false, open_asked: false }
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
    let front = map.app_front;
    let p = &mut map.wifi;
    // The passphrase's screen (ahau's window, in front of the map as an app is): seen up, then gone. What it did is in the link's facts: its Connect was answered by the driver only after the join under way was published (JOIN 0), and the screen went after that answer, so a join under way now is the one it asked; anything else was its Back, and nothing is followed.
    // A join that ended before the map saw the screen gone would be missed (the view then says nothing, and the lists show the network joined or not): a join takes a scan at the least, the screen's going one pass of this loop.
    if let Said::Typing(name) = p.said {
        if front {
            p.covered = true;
        } else if p.covered {
            p.covered = false;
            let f = ferros_sys::facts();
            let joining = f.0[41..49].iter().filter_map(|&m| ferros_sys::measure_of(m)).any(|m| m == (ferros_sys::measure::JOIN, 0));
            if joining {
                p.taken = true;
                p.open_asked = false;
                p.said = Said::Joining(name);
            } else {
                p.said = Said::Nothing;
            }
            dirty = true;
        }
    }
    if page_shown != p.shown {
        p.shown = page_shown;
        let v = if page_shown { SHOWS.fetch_add(1, Ordering::AcqRel) + 1 } else { 0 };
        OPEN.store(v, Ordering::Release);
        ferros_sys::wake(&OPEN, 1);
        // The network's view and a forget armed are let go with the page, which shows its lists the next time; what the page said stays for its next showing, but for a join under way, which the page no longer follows.
        p.let_go();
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
                (15, 0) => {
                    p.taken = true;
                    Said::Joining(name)
                }
                // Nothing to join it with: forgotten, or no longer seen open, since the view was drawn.
                (15, 1) => Said::Refused(Msg::NotRemembered),
                (15, 2) => Said::Refused(Msg::CouldNotKeepNetwork),
                // Forgotten: its view closes to the lists, at their top, which say so.
                (11, 0) => {
                    if p.pick == Some(name) {
                        p.let_go();
                        map.scroll = 0;
                    }
                    Said::Forgot(name)
                }
                (11, 1) => Said::Refused(Msg::NotRemembered),
                (11, 2) => Said::Refused(Msg::CouldNotForget),
                // Disconnected: the view stays, its state and its Connect say the rest.
                (17, 0) => Said::Nothing,
                (17, 1) => Said::Refused(Msg::NotRemembered),
                (17, 2) => Said::Refused(Msg::CouldNotKeepNetwork),
                _ => Said::Refused(Msg::WifiNotAnswering),
            };
            dirty = true;
        }
    }
    dirty
}

impl Map {
    /// A tap on the picker.
    pub(super) fn wifi_tap(&mut self, act: Act) {
        let p = &mut self.wifi;
        match act {
            // A row: that network's view, at its top.
            Act::Open(name) => {
                p.let_go();
                p.pick = Some(name);
                self.scroll = 0;
            }
            // Back: the lists, at their top.
            Act::Back => {
                p.let_go();
                self.scroll = 0;
            }
            // Its passphrase's screen asked for (the identity service's words, kind 4): typed there and handed to the driver's JOIN from there; `pass` reads what it did once it is gone.
            Act::Type => {
                if let Some(name) = p.pick {
                    let mut m = [0u8; 3 + 32];
                    m[0] = 15;
                    m[1] = 4;
                    m[2] = name.n as u8;
                    m[3..3 + name.n].copy_from_slice(name.bytes());
                    people_ask(&m[..3 + name.n]);
                    p.said = Said::Typing(name);
                    p.covered = false;
                    p.armed = None;
                }
            }
            // The join asked (the button takes this tap only while the network can be joined, `wifi_rows`); its outcome is followed once the driver has taken it (`taken`).
            Act::Connect => {
                if let Some(name) = p.pick {
                    let w = ask(15, &name);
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
                    let w = ask(17, &name);
                    p.asked = (w, 17, name);
                    p.armed = None;
                }
            }
            // Two taps: the first arms it, the second forgets it.
            Act::Forget => {
                if let Some(name) = p.pick {
                    if p.armed == Some(name) {
                        let w = ask(11, &name);
                        p.asked = (w, 11, name);
                        p.armed = None;
                    } else {
                        p.armed = Some(name);
                    }
                }
            }
        }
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
                Some(j) if j == name => self.wifi.said = Said::Joined(name),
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
            Said::Typing(n) => Some(say(Say::TypeOnKeyboard(n.line().as_str()))),
            Said::Joining(n) => Some(say(Say::JoiningNet(n.line().as_str()))),
            Said::Joined(n) => Some(say(Say::JoinedNet(n.line().as_str()))),
            Said::Failed(n, 1) => Some(say(Say::OutOfReach(n.line().as_str()))),
            Said::Failed(n, 2) => Some(say(Say::RefusedPassphrase(n.line().as_str()))),
            Said::Failed(n, 5) => Some(say(Say::RefusedJoin(n.line().as_str()))),
            Said::Failed(n, _) => Some(say(Say::DidNotAnswer(n.line().as_str()))),
            Said::Forgot(n) => Some(say(Say::Forgotten(n.line().as_str()))),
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
                        const EPOCH_UNIX: i64 = -14_182_940;
                        let ops = ferros_kist::vsf::OSCILLATIONS_PER_SECOND as i64;
                        let secs = t.div_euclid(ops) + EPOCH_UNIX + ferros_sys::zone();
                        let ns = (t.rem_euclid(ops) as i128 * 1_000_000_000 / ops as i128) as u32;
                        let _ = tatau::date_time(&mut when, f, secs, ns, t);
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
            // Its passphrase and its buttons, a card of their own.
            sh.close(b, y);
            if let (Some(n), false) = (n, now) {
                // Open: seen with no security and not as WPA2 personal (a name answering both ways is joined with its passphrase, never open).
                let open = n.flags & 3 == 2;
                if joinable && k.is_some() {
                    // Remembered: the one kept stands, and this row is the way to type another on the passphrase's screen.
                    door(self, b, y, tr(Msg::Passphrase), tr(Msg::KeptTag), Act::Type);
                } else if !joinable && !open {
                    words(b, y, dim(), say(Say::SecurityUnsupported(name.line().as_str())).as_str());
                }
                // The one Connect button: the join of an open or a remembered network (CONNECT); for a WPA2 network not remembered, the step to its passphrase's screen, whose own Connect joins (one tap to the field, not a greyed button and a second trip); greyed, taking no tap, for a security this device cannot join and while a join of it is under way.
                let act = if open || joinable && k.is_some() { Some(Act::Connect) } else if joinable { Some(Act::Type) } else { None };
                button(self, b, y, tr(Msg::Connect), false, act.filter(|_| self.wifi.said != Said::Joining(name)));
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
                button(self, b, y, tr(if armed { Msg::TapAgainForget } else { Msg::Forget }), armed, Some(Act::Forget));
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
