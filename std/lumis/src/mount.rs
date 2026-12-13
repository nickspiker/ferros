//! Lumis's camera mount over Bluetooth (lumis ACCESSORIES.md; BT.md "The client ops"): a session on the `bt` endpoint (the Bluetooth right, slot 9), the accessory protocol on an L2CAP credit-based channel (PSM G#81), and lumis_core's `spin` state between it and the UI: the menu's MOUNT row asks to connect, the rate slider's rate goes to the mount when it changes, the mount's battery comes back.
//! Nothing is paired and nothing is kept (the owner, 2026-12-13: "we won't actually be pairing. it'll do a one time crypto key exchange for that session and trust whatever connects to it"). Bluetooth is touched only once the person taps CONNECT MOUNT ("Connect only when tapped, otherwise don't even ask the permisison for bluetooth"): until then the mount thread waits on the menu and holds no `bt` session. A tap opens one, listens for the family's mounts, connects to the strongest heard, and makes a fresh key exchange (the hello and the welcome); the row says MOUNT CONNECTED once the mount's first frame verifies. A link or a channel lost, a frame that does not verify, or the person giving up ends it: the `bt` session closed, the mount stopping on its own (its supervision timeout), and the row back to CONNECT MOUNT.

use crate::sys;
use lumis_accessory::doc::MESSAGE_MOST;
use lumis_accessory::frame::MAC_LEN;
use lumis_accessory::msg::Message;
use lumis_accessory::{session, Chains};
use lumis_core::spin::{self, Ask, Mount};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// The Bluetooth right's slot: a kist's asked rights from slot 7 in the order it declares them (camera 7, items 8, bluetooth 9; KISTS.md "The slots"), and a spawn's `--use camera --items --use bt` alike.
const BT: u64 = 9;
/// The entropy right (slot 6, implicit).
const ENTROPY: u64 = 6;
/// The accessories' channel (ACCESSORIES.md "The link").
const PSM: u16 = 0x81;
/// A message and its X2: 2 KiB and 32 bytes.
const MTU: u16 = (MESSAGE_MOST + MAC_LEN) as u16;
/// Connection parameters asked: 7.5 to 15 ms (1.25 ms units), latency 0, the supervision timeout 1 s (10 ms units; the owner, 2026-11-24: "coast to stop after 1s").
const PARAMS: [u16; 4] = [6, 12, 0, 100];
/// An EVENTS reply's room.
const ROOM: u32 = 1 << 13;
/// How often the session's loop looks at the slider and the menu, when no event comes.
const LOOK: Duration = Duration::from_millis(1 << 5);
/// How long Lumis listens before it picks the strongest mount (ACCESSORIES.md "Which one"): longer than the accessories' advertising interval (1.2 s at most), so every one in range has been heard; the driver scans all the time while asked.
const LISTEN: Duration = Duration::from_millis(1 << 11);
/// The Spin mount's class byte (ACCESSORIES.md "Discovery").
const SPIN: u8 = 0;

/// The family's discovery tag (ACCESSORIES.md "Discovery"): the first 23 bytes of BLAKE3("lumis" ‖ "accessory") (with the flags and the class byte, an advertisement's 31 exactly).
fn tag() -> [u8; 23] {
    let mut h = blake3::Hasher::new();
    h.update(b"lumis");
    h.update(b"accessory");
    h.finalize().as_bytes()[..23].try_into().unwrap()
}

fn fresh<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    ferros_sys::entropy(sys::cap(ENTROPY), &mut b);
    b
}

fn eagle_now() -> Option<i64> {
    match ferros_sys::eagle_now() {
        0 => None,
        t => Some(t),
    }
}

fn le16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

/// One `bt` call: the reply's bytes, None when refused by the kernel or answered empty.
fn call(m: &[u8], room: usize) -> Option<Vec<u8>> {
    let mut r = vec![0u8; room];
    let n = sys::call_live(BT, m, &mut r);
    (n != sys::ERR && n != 0).then(|| {
        r.truncate(n as usize);
        r
    })
}

fn op(session: u64, op: u8, rest: &[u8]) -> Option<Vec<u8>> {
    let mut m = vec![op];
    m.extend_from_slice(&session.to_le_bytes());
    m.extend_from_slice(rest);
    call(&m, 1 << 6)
}

/// An event from the driver (BT.md "Events").
enum Ev {
    /// A connectable advertisement (ADV_IND), with its signal strength (dBm).
    Adv { address_type: u8, address: [u8; 6], rssi: i8, data: Vec<u8> },
    Connected { ok: bool, link: u16 },
    Disconnected { link: u16 },
    Opened { link: u16, channel: u16, ok: bool },
    Sdu { link: u16, channel: u16, data: Vec<u8> },
    Closed { link: u16, channel: u16 },
    /// The session is gone (its EVENTS answered empty).
    Gone,
}

/// The events thread: EVENTS held, each reply's events sent on, until the session is gone or nobody listens.
fn events(session: u64, to: Sender<Ev>) {
    let mut m = vec![7u8];
    m.extend_from_slice(&session.to_le_bytes());
    m.extend_from_slice(&ROOM.to_le_bytes());
    loop {
        let Some(r) = call(&m, ROOM as usize) else {
            let _ = to.send(Ev::Gone);
            return;
        };
        let mut at = 0;
        // Each event [kind u8][length u16][body]; a reply holds whole events.
        while at + 3 <= r.len() {
            let (kind, len) = (r[at], le16(&r, at + 1) as usize);
            // WHY get: the driver's lengths; a body past the reply is no event (the reply holds whole ones, so this is a driver's bug, said and stopped).
            let Some(e) = r.get(at + 3..at + 3 + len) else {
                println!("lumis: mount: an event past its reply");
                break;
            };
            at += 3 + len;
            let ev = match kind {
                // [event type][address type][address 6][RSSI i8][data]: only ADV_IND (0), the connectable kind the accessories send.
                0 if e.len() >= 9 && e[0] == 0 => Ev::Adv { address_type: e[1], address: e[2..8].try_into().unwrap(), rssi: e[8] as i8, data: e[9..].to_vec() },
                1 if e.len() >= 3 => Ev::Connected { ok: e[0] == 0, link: le16(e, 1) },
                2 if e.len() >= 2 => Ev::Disconnected { link: le16(e, 0) },
                3 if e.len() >= 6 => Ev::Opened { link: le16(e, 0), channel: le16(e, 2), ok: le16(e, 4) == 0 },
                4 if e.len() >= 4 => Ev::Sdu { link: le16(e, 0), channel: le16(e, 2), data: e[4..].to_vec() },
                5 if e.len() >= 4 => Ev::Closed { link: le16(e, 0), channel: le16(e, 2) },
                _ => continue,
            };
            if to.send(ev).is_err() {
                return;
            }
        }
    }
}

/// An advertisement from an accessory of the family: its class byte, from manufacturer data company G#FFFF, the tag, then the class.
fn family_class(data: &[u8]) -> Option<u8> {
    let tag = tag();
    let mut at = 0;
    while at < data.len() {
        let len = data[at] as usize;
        // WHY get: the advertiser's bytes; a structure past the data is not one.
        let s = data.get(at + 1..at + 1 + len)?;
        if len >= 1 + 2 + 24 && s[0] == 0xFF && s[1] == 0xFF && s[2] == 0xFF && s[3..26] == tag {
            return Some(s[26]);
        }
        if len == 0 {
            return None;
        }
        at += 1 + len;
    }
    None
}

/// The mount thread, when Lumis's capsule declares the Bluetooth right (its slot exists, given or not): `spin`'s row shows CONNECT MOUNT from then, and nothing touches Bluetooth until it is tapped.
pub fn start() {
    if sys::grant_count() <= BT {
        return;
    }
    spin::set_mount(Mount::Idle);
    let _ = std::thread::Builder::new().name("lumis-mount".into()).spawn(|| loop {
        if spin::wait_ask() == Ask::Connect {
            let end = connect();
            spin::set_mount(end);
        }
    });
}

/// One tap's connection, from opening a `bt` session to its end: the row's state after it (CONNECT MOUNT again, or Bluetooth refused).
fn connect() -> Mount {
    // An empty slot: the person said no to Bluetooth for Lumis (the question at the tap, KISTS.md's gesture ticket, is not built: the answer is changed on Lumis's card).
    if !sys::held(BT) {
        println!("lumis: mount: Bluetooth not given to Lumis");
        return Mount::NoBluetooth;
    }
    let Some(r) = call(&[6], 1 << 4) else {
        println!("lumis: mount: the bt driver did not answer");
        return Mount::NoBluetooth;
    };
    if r.len() < 9 || r[0] != 0 {
        println!("lumis: mount: the bt driver refused a session (nobody attested?)");
        return Mount::NoBluetooth;
    }
    let session = u64::from_le_bytes(r[1..9].try_into().unwrap());
    let (tx, rx) = channel();
    if std::thread::Builder::new().name("lumis-mount-events".into()).spawn(move || events(session, tx)).is_err() {
        op(session, 15, &[]);
        return Mount::Idle;
    }
    run(session, rx);
    // The session closed, all of it with it (its scan, a pending connection, its link and channel); the events thread hears it gone and ends.
    op(session, 15, &[]);
    Mount::Idle
}

/// Where a connection is.
enum State {
    /// Listening since `since`: each mount of the class heard, its address and type and its signal as last heard.
    Looking { since: Instant, heard: Vec<([u8; 6], u8, i8)> },
    /// A connection asked.
    Connecting,
    /// Connected; the channel asked.
    Opening { link: u16 },
    /// The hello sent; the welcome awaited.
    Hello { link: u16, channel: u16, hello: session::Hello },
    /// A session: `verified` once the mount's first frame has.
    Session { link: u16, channel: u16, chains: Chains, rate: Option<i32>, verified: bool },
}

fn run(session: u64, rx: Receiver<Ev>) {
    if op(session, 8, &[0]).map(|r| r[0]) != Some(0) {
        println!("lumis: mount: SCAN refused");
        return;
    }
    let mut state = State::Looking { since: Instant::now(), heard: Vec::new() };
    loop {
        spin::set_mount(match &state {
            State::Looking { .. } => Mount::Looking,
            State::Session { verified: true, .. } => Mount::Connected,
            _ => Mount::Connecting,
        });
        // The person giving up while it looks or connects (nothing is asked of a tap once connected).
        if spin::take_ask() == Some(Ask::Cancel) && !matches!(state, State::Session { verified: true, .. }) {
            println!("lumis: mount: given up");
            return;
        }
        // Listened long enough, with a mount heard: the strongest.
        if let State::Looking { since, heard } = &state {
            if since.elapsed() >= LISTEN {
                if let Some(&(address, address_type, rssi)) = heard.iter().max_by_key(|h| h.2) {
                    op(session, 9, &[]);
                    println!("lumis: mount: of {} heard, connecting to the strongest ({rssi} dBm)", heard.len());
                    let mut m = vec![address_type];
                    m.extend_from_slice(&address);
                    for v in PARAMS {
                        m.extend_from_slice(&v.to_le_bytes());
                    }
                    if op(session, 10, &m).map(|r| r[0]) != Some(0) {
                        println!("lumis: mount: CONNECT refused");
                        return;
                    }
                    state = State::Connecting;
                }
            }
        }
        // The session's rate, when the slider moved it.
        if let State::Session { link, channel, chains, rate, verified: true } = &mut state {
            let now = spin::rate();
            if *rate != Some(now) {
                let frame = chains.send.mask(&Message::Rate { rate: now as i64, at: None }.encode(eagle_now()));
                if send(session, *link, *channel, &frame) {
                    *rate = Some(now);
                }
            }
        }
        let ev = match rx.recv_timeout(LOOK) {
            Ok(ev) => ev,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        match step(session, state, ev) {
            Some(s) => state = s,
            None => return,
        }
    }
}

/// An SDU sent whole (SEND held until it is in the transport): false when refused (the channel is gone).
fn send(session: u64, link: u16, channel: u16, sdu: &[u8]) -> bool {
    let mut m = link.to_le_bytes().to_vec();
    m.extend_from_slice(&channel.to_le_bytes());
    m.extend_from_slice(sdu);
    op(session, 13, &m).map(|r| r[0]) == Some(0)
}

fn open_channel(session: u64, link: u16) -> bool {
    let mut m = link.to_le_bytes().to_vec();
    m.extend_from_slice(&PSM.to_le_bytes());
    m.extend_from_slice(&MTU.to_le_bytes());
    op(session, 12, &m).map(|r| r[0]) == Some(0)
}

/// The next state on an event; None when the connection is over (the caller closes the session, and everything in it).
fn step(session: u64, state: State, ev: Ev) -> Option<State> {
    // An SDU, a close or a disconnection of a link or channel that is not the one under way is not this connection's: passed over.
    let (link_now, channel_now) = match &state {
        State::Opening { link } => (Some(*link), None),
        State::Hello { link, channel, .. } | State::Session { link, channel, .. } => (Some(*link), Some(*channel)),
        _ => (None, None),
    };
    match &ev {
        Ev::Sdu { link, channel, .. } | Ev::Closed { link, channel } if (Some(*link), Some(*channel)) != (link_now, channel_now) => return Some(state),
        Ev::Disconnected { link } if Some(*link) != link_now && !matches!(state, State::Connecting) => return Some(state),
        _ => {}
    }
    match (state, ev) {
        (_, Ev::Gone) => {
            println!("lumis: mount: the bt session is gone");
            None
        }
        // A mount heard while listening: kept with its signal as last heard.
        (State::Looking { since, mut heard }, Ev::Adv { address_type, address, rssi, data }) => {
            if family_class(&data) == Some(SPIN) {
                match heard.iter_mut().find(|h| h.0 == address && h.1 == address_type) {
                    Some(h) => h.2 = rssi,
                    None => heard.push((address, address_type, rssi)),
                }
            }
            Some(State::Looking { since, heard })
        }
        (s @ State::Looking { .. }, _) => Some(s),
        (State::Connecting, Ev::Connected { ok: true, link }) => open_channel(session, link).then_some(State::Opening { link }),
        (State::Connecting, Ev::Connected { ok: false, .. }) => {
            println!("lumis: mount: the connection did not come up");
            None
        }
        // The channel open: a fresh key exchange, the hello first.
        (State::Opening { link }, Ev::Opened { link: l, channel, ok: true }) if l == link => {
            let hello = session::hello(fresh(), fresh(), eagle_now());
            send(session, link, channel, &hello.doc).then_some(State::Hello { link, channel, hello })
        }
        (State::Opening { .. }, Ev::Opened { ok: false, .. }) => {
            println!("lumis: mount: the channel was refused");
            None
        }
        // The welcome: the session's chains; the first frame (a sync) proves them to the mount.
        (State::Hello { link, channel, hello }, Ev::Sdu { data, .. }) => {
            let Some((mut chains, class)) = hello.accept(&data) else {
                println!("lumis: mount: the welcome did not read (another version of the protocol?)");
                return None;
            };
            println!("lumis: mount: a welcome (class {class}): the session's keys made");
            let sync = chains.send.mask(&Message::Sync { sent: eagle_now().unwrap_or(0), counter: None }.encode(eagle_now()));
            send(session, link, channel, &sync).then_some(State::Session { link, channel, chains, rate: None, verified: false })
        }
        (State::Session { link, channel, mut chains, rate, verified }, Ev::Sdu { data, .. }) => {
            let Some(m) = chains.receive.unmask(&data).and_then(|m| Message::decode(&m)) else {
                println!("lumis: mount: a frame that did not verify: the session ends");
                return None;
            };
            if !verified {
                println!("lumis: mount: connected");
            }
            match m {
                Message::State { battery_mv, .. } => spin::set_battery_mv(battery_mv as i32),
                Message::Sync { sent, counter: Some(counter) } => {
                    if let Some(now) = eagle_now() {
                        let clock = chains.send.mask(&Message::Clock { counter, at: sent + (now - sent) / 2, drift_ppb: 0 }.encode(eagle_now()));
                        send(session, link, channel, &clock);
                    }
                }
                Message::Refused { words, .. } => println!("lumis: mount: refused: {words}"),
                _ => {}
            }
            Some(State::Session { link, channel, chains, rate, verified: true })
        }
        // The link or the channel gone.
        (_, Ev::Disconnected { .. } | Ev::Closed { .. }) => {
            println!("lumis: mount: the link went");
            None
        }
        (s, _) => Some(s),
    }
}
