//! `ferros-bridge session`: this computer as an origin of the fleet session (docs/FLEET-SESSION.md "The first slice" and section 5).
//! The owner, 2026-12-07: "make the identity handle the auth, rustdesk style so we can control release builds with many of the same dev features"; "That way if I'm attested here you can get into this device"; "From anywhere. this whole cable plugged in thing is nice and all but :)".
//!
//! The session rides the attest this computer already holds (the owner, 2026-12-08: "have it ride on the local auth/attest"; "bridge asks for your handle when you're already attested? That seems top priority."; "No photon, no bridge, unless ferros").
//! The holder of that attest is the Photon running here as the same user: this program makes a fresh X25519 half, names the far device, and asks Photon's control socket for a hello signed over that half (fgtw `bridge::sign_request`); Photon answers only while its person is attested and has the bridge on, and the session's secret never leaves this process.
//! On that path this program holds no handle, no seed, no fleet key and no device key.
//! Photon answers that request since its `bridge::sign_asked` (run against husky 2026-12-29); a Photon that gives no answer at all (not running, or one from before) still leaves the older path below: the computer a device of the fleet with a key of its own (`session join`), the person typing their handle at each start.
//! What it holds while it runs, in memory only and overwritten when it ends: the identity seed, and the fleet's current key, opened from the fan-out with its own device key.
//! That key is what it proves to the far device (fgtw BRIDGE.md); no cable, no press on the far device, and a production build answers it as a development build does.
//!
//!   session join                         add this computer to the fleet: its device key made if there is none, a request posted, the words to type on a fleet device's Fleet page behind "Not in range?"
//!   session <verb> [--at ADDRESS[:PORT]] [OUT]
//!                                        attest, open a session over the first carrier that answers (the cable, then the network), ask, write the answer, end
//!   verbs: offers, log, console, facts, sources, screen, restart (ferros_session `verbs::table`)
//!   FERROS_AT=ADDRESS[:PORT] | cable    before any other bridge command: that command's cable commands carried by a session to the device named (`Carried`; docs/FLEET-SESSION.md "The cable's commands over a session")
//!   session stow CAPSULE [--at ADDRESS[:PORT]]
//!                                        the same, the kist's capsule carried as the request's blob: the device's stower checks it as any capsule and stows it with no tap (docs/FLEET-SESSION.md "The stow verb")
//!
//! The device key: one VSF document (ferros_kist::secret, as the developer key's), at `--key PATH`, else $FERROS_BRIDGE_KEY, else a default under the owner's keys directory, never in a repository and never printed.
//! The handle is read from the terminal at each start: never an argument, never the environment, never written anywhere.

use ferros_session::operator::{Got, OperatorEnd};
use ferros_session::verbs::{self, What};
use ferros_session::wire;
use fgtw::bridge::Verdict;
use fgtw::client::{FgtwResponse, FgtwTransport};
use fgtw::fleet::MembershipBlob;
use fgtw::pq::{FleetSigner, SigningBundle};
use fgtw::roots::Roots;
use photon_core::pt::{self, Addr, Event, Pt};
use std::io::Write;

/// Where this computer's device key lives unless $FERROS_BRIDGE_KEY says otherwise (the owner's rule: every secret in the keys directory, never in a repository).
const KEY_DEFAULT: &str = "/mnt/Harbor/Code/keys/bridge/device.key.vsf";
/// The key document's label, and the domain its post-quantum halves are derived under: fixed for as long as the key lives.
const KEY_LABEL: &str = "FERROS_BRIDGE_DEVICE";
/// fgtw.org, the bootstrap: asked for the chain and the fan-out, and where a bind request is posted for a sponsor that is not in range.
const SEED: &str = "https://fgtw.org";
/// The most bytes of a sealed blob one document carries, as the far device cuts them (payloads/fgtw session.rs).
const PIECE: usize = 1 << 16;

/// Bytes overwritten in a way the compiler keeps.
fn wipe(b: &mut [u8]) {
    for x in b.iter_mut() {
        // SAFETY: `x` is a live, exclusively borrowed byte; the volatile write keeps the overwrite from being removed as a dead store.
        unsafe { core::ptr::write_volatile(x, 0) };
    }
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
}

/// fgtw.org over HTTPS: the crate owns everything above the POST.
struct Seed;
impl FgtwTransport for Seed {
    fn post(&self, body: Vec<u8>) -> Result<FgtwResponse, String> {
        // WHY a deadline: a network one, as Photon's own POST has (15 s); a name that never resolves must not hold the command for good.
        let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(1 << 4)).build();
        match agent.post(SEED).set("Content-Type", "application/octet-stream").send_bytes(&body) {
            Ok(r) => {
                let status = r.status();
                let mut out = Vec::new();
                std::io::Read::read_to_end(&mut r.into_reader(), &mut out).map_err(|e| format!("fgtw.org: {e}"))?;
                Ok(FgtwResponse { status, body: out })
            }
            Err(ureq::Error::Status(status, _)) => Ok(FgtwResponse { status, body: Vec::new() }),
            Err(e) => Err(format!("no connection to fgtw.org: {e}")),
        }
    }
}

/// `--key PATH`, when given.
static KEY_FLAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Where the device key is: `--key`, else $FERROS_BRIDGE_KEY, else the default.
fn key_path() -> String {
    KEY_FLAG.get().cloned().or_else(|| std::env::var("FERROS_BRIDGE_KEY").ok()).unwrap_or_else(|| KEY_DEFAULT.to_string())
}

/// This computer's device key from its document, or None when there is no file. The file's bytes and the seed are wiped once the signer is derived.
fn device_key() -> Result<Option<SigningBundle>, String> {
    let path = key_path();
    let mut doc = match std::fs::read(&path) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{path}: {e}")),
    };
    let read = ferros_kist::secret::read(&doc);
    wipe(&mut doc);
    let (label, mut seed) = read.map_err(|e| format!("{path}: {e}"))?;
    if label != KEY_LABEL {
        wipe(&mut seed);
        return Err(format!("{path}: a key labelled {label}, not this computer's device key ({KEY_LABEL})"));
    }
    let signer = SigningBundle::developer(&seed, KEY_LABEL);
    wipe(&mut seed);
    Ok(Some(signer))
}

/// A new device key for this computer, written once, owner-only, never over a file that exists.
fn make_device_key() -> Result<SigningBundle, String> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let path = key_path();
    // The modes: the directory and the file are their owner's alone (7 << 6 is read, write and enter for the owner; 6 << 6 is read and write).
    if let Some(dir) = std::path::Path::new(&path).parent() {
        std::fs::DirBuilder::new().recursive(true).mode(7 << 6).create(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut seed = fgtw::random32();
    let doc = ferros_kist::secret::document(KEY_LABEL, &seed, vsf::eagle_time_oscillations());
    let signer = SigningBundle::developer(&seed, KEY_LABEL);
    wipe(&mut seed);
    let mut doc = doc?;
    let written = std::fs::OpenOptions::new().write(true).create_new(true).mode(6 << 6).open(&path).and_then(|mut f| f.write_all(&doc).and_then(|_| f.sync_all()));
    wipe(&mut doc);
    written.map_err(|e| format!("{path}: {e}"))?;
    Ok(signer)
}

/// THE ATTEST, the one place a typed handle becomes the identity's roots (FLEET-SESSION.md section 5): the handle read from the terminal, the identity seed and the handle proof derived by fgtw's own function (`fgtw::roots::Roots::from_handle`, the seed overwritten when the roots are dropped).
/// This is the piece the owner's identity sketch replaces (fgtw IDENTITY.md: the handle a key in a lookup table that returns an identity key which never changes): everything after it takes `Roots` and never sees a handle.
/// The handle is shown as it is typed (a handle is not a password), held only for the derivation, and overwritten.
fn attest() -> Result<Roots, String> {
    let mut tty = std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty").map_err(|e| format!("the handle is typed at a terminal, and there is none: {e}"))?;
    tty.write_all(b"Handle: ").and_then(|_| tty.flush()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(&tty), &mut line).map_err(|e| e.to_string())?;
    // The line's end is the terminal's, not the handle's; every other character is the handle's own (a space is a character of it).
    let handle = line.strip_suffix('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).unwrap_or(&line);
    let roots = if handle.is_empty() { None } else { Some(Roots::from_handle(handle)) };
    // SAFETY: the bytes are overwritten with zeros, which are valid UTF-8, and the string is dropped at once.
    wipe(unsafe { line.as_bytes_mut() });
    roots.ok_or_else(|| "no handle typed".to_string())
}

/// The fleet as this computer holds it while attested: the chain, and the fleet's current key. Overwritten when dropped.
struct Attested {
    chain: MembershipBlob,
    fleet_key: [u8; 32],
}
impl Drop for Attested {
    fn drop(&mut self) {
        wipe(&mut self.fleet_key);
    }
}

/// The chain and the fleet's current key for `roots`, this computer a current member: the chain folded here, the key opened from the fan-out with this device's own key.
fn fleet(roots: &Roots, device: &SigningBundle) -> Result<Attested, String> {
    let me = device.keypair().public.to_bytes();
    let chain = fgtw::client::fetch(&Seed, &roots.handle_proof)?.ok_or("fgtw.org holds no fleet for that handle")?;
    let members = chain.fold().map_err(|e| format!("the fleet's chain does not fold: {e:?}"))?;
    if !members.contains(&me) {
        return Err("this computer is not a member of that fleet: add it with `ferros-bridge session join`".into());
    }
    let fleet_key = fgtw::client::recover_fleet_key(&Seed, &roots.handle_proof, device.keypair(), &roots.identity_seed)?.ok_or("the fleet's fan-out holds no wrap for this computer: locked out, or added and not yet confirmed on the device that added it")?;
    Ok(Attested { chain, fleet_key })
}

/// `session join`: this computer asks to be added. The add itself is a fleet device's, with its person's approve (docs/AUTH.md "Device add rules"): this posts the request and says the words.
fn join() -> Result<(), String> {
    let device = match device_key()? {
        Some(d) => d,
        None => {
            let d = make_device_key()?;
            eprintln!("A device key for this computer was made at {}", key_path());
            d
        }
    };
    let roots = attest()?;
    let me = device.keypair().public.to_bytes();
    if let Some(chain) = fgtw::client::fetch(&Seed, &roots.handle_proof)? {
        if chain.fold().map_err(|e| format!("the fleet's chain does not fold: {e:?}"))?.contains(&me) {
            println!("This computer is already a member of that fleet.");
            return Ok(());
        }
    } else {
        return Err("fgtw.org holds no fleet for that handle (a fleet is made on a device, never here)".into());
    }
    // No tap and no beacon from a computer: the request goes to fgtw.org's registry, where a fleet device finds it by the words.
    fgtw::client::bindreq_put(&Seed, &device, &roots.identity_seed, &roots.handle_proof, &[0u8; 32])?;
    println!("The request is posted (it lapses in 5 minutes; run this again to post another).");
    println!("On a device of the fleet: Fleet, bind new device, Not in range?, and type these words:");
    println!();
    println!("  {}", fgtw::pair::masked_device_words(&me, &roots.identity_seed));
    println!();
    println!("Once that device shows this computer added and confirmed, `ferros-bridge session facts` opens a session.");
    Ok(())
}

/// Where the Photon of this user listens: fgtw's one rule for the name (`fgtw::bridge::socket`, fgtw fe1f3cf), which Photon binds by.
/// None when the environment names no runtime directory or no home: Photon then listens somewhere this program does not look.
fn photon_socket() -> Option<std::path::PathBuf> {
    fgtw::bridge::socket()
}

/// One request document to this user's Photon, and its answer: written whole, the writing half closed (Photon reads to the end), the answer read to its end.
/// None when nobody answers: no socket, no Photon behind it, or a Photon that closes without a word (one that does not serve documents).
/// No deadline of this program's: the read ends when Photon closes, and Photon answers its own user at once or not at all.
fn ask_photon(request: &[u8]) -> Result<Option<Vec<u8>>, String> {
    match photon_socket() {
        Some(path) => ask_at(&path, request),
        None => Ok(None),
    }
}

/// `ask_photon` at a socket named.
fn ask_at(path: &std::path::Path, request: &[u8]) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    let Ok(mut s) = std::os::unix::net::UnixStream::connect(path) else { return Ok(None) };
    s.write_all(request).and_then(|_| s.shutdown(std::net::Shutdown::Write)).map_err(|e| format!("Photon's control socket: {e}"))?;
    let mut answer = Vec::new();
    s.read_to_end(&mut answer).map_err(|e| format!("Photon's control socket: {e}"))?;
    Ok((!answer.is_empty()).then_some(answer))
}

/// What the older path holds while it runs: this computer's device key, the roots from the typed handle, and the fleet as opened with them.
struct Typed {
    device: SigningBundle,
    roots: Roots,
    attested: Attested,
}

/// The older path's attest: the device key from its file, the handle typed, the fleet's key opened.
fn typed() -> Result<Typed, String> {
    let device = device_key()?.ok_or_else(|| format!("this computer has no device key at {}: `ferros-bridge session join` makes one and asks the fleet to add it", key_path()))?;
    let roots = attest()?;
    let attested = fleet(&roots, &device)?;
    Ok(Typed { device, roots, attested })
}

/// A carrier of the session's documents: whole documents each way, in order, and nothing else.
enum Carrier {
    Cable(crate::usb::UsbLink),
    /// `inbox`: the far device's documents that came while one of ours was still on its way (`send` waits for each to be taken), oldest first, for `recv`.
    Net { socket: std::net::UdpSocket, pt: Box<Pt>, to: Addr, peer: std::net::SocketAddr, start: std::time::Instant, inbox: std::collections::VecDeque<Vec<u8>> },
}

/// One turn of the network carrier: what the socket holds read into Photon Transport, its resends sent, the far device's documents put in `inbox`. The word on the document `sent` names (its BLAKE3), if Photon Transport gave one this turn.
/// The socket's read deadline is Photon Transport's tick: its resends are due on its own measured deadlines.
fn net_turn(socket: &std::net::UdpSocket, pt: &mut Pt, to: Addr, peer: std::net::SocketAddr, start: std::time::Instant, inbox: &mut std::collections::VecDeque<Vec<u8>>, sent: Option<&[u8; 32]>) -> Result<Option<bool>, String> {
    let mut buf = vec![0u8; 1 << 11];
    let now = start.elapsed().as_micros() as u64;
    let time = vsf::eagle_time_oscillations();
    let mut out = match socket.recv_from(&mut buf) {
        Ok((n, from)) if from == peer => pt.receive(to, &buf[..n], now, time),
        Ok(_) => Vec::new(),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Vec::new(),
        Err(e) => return Err(e.to_string()),
    };
    out.extend(pt.tick(now, time));
    for (_, d) in out {
        socket.send_to(&d, peer).map_err(|e| e.to_string())?;
    }
    let mut word = None;
    for e in pt.take_events() {
        match e {
            Event::Frame { bytes, signer, .. } => {
                // A frame in one datagram is acknowledged here, as every reliable frame is; a transfer's DONE already said so.
                if signer.is_none() {
                    socket.send_to(&pt::packet_ack(time, &bytes), peer).map_err(|e| e.to_string())?;
                }
                if wire::kind(&bytes).is_some() {
                    inbox.push_back(bytes);
                }
            }
            Event::Sent { hash, ok, .. } if Some(&hash) == sent => word = Some(ok),
            Event::Sent { ok: false, .. } => return Err("no answer from that address: Photon Transport gave up on a document".into()),
            _ => {}
        }
    }
    Ok(word)
}

fn addr_of(a: std::net::SocketAddr) -> Addr {
    let mut ip = [0u8; 16];
    match a.ip() {
        std::net::IpAddr::V4(v4) => {
            ip[..4].copy_from_slice(&v4.octets());
            Addr { fam: 4, ip, port: a.port() }
        }
        std::net::IpAddr::V6(v6) => Addr { fam: 6, ip: v6.octets(), port: a.port() },
    }
}

impl Carrier {
    fn name(&self) -> &'static str {
        match self {
            Carrier::Cable(_) => "the cable",
            Carrier::Net { .. } => "the network",
        }
    }

    async fn send(&mut self, doc: Vec<u8>) -> Result<(), String> {
        match self {
            Carrier::Cable(link) => loop {
                let r = ferros_link::pt::call(link, &ferros_link::pt::command(ferros_cable::command::caps::SESSION, ferros_cable::Op::Write, &doc)).await?;
                match r.split_first() {
                    Some((0, _)) => return Ok(()),
                    // The device held the write for its lease while its identity service had not taken the document before (a capsule's pieces come one behind the other): written again, held again. Never a poll here: each wait is one held command.
                    Some((&ferros_cable::command::held::STILL, _)) => continue,
                    Some((_, words)) => return Err(format!("the device on the cable: {}", String::from_utf8_lossy(words).trim_end())),
                    None => return Err("the device on the cable gave an empty answer".into()),
                }
            },
            // One document at a time, each taken before the next goes: Photon Transport names a peer's transfers in flight by one of 26 letters, and a capsule is more pieces than that (the far device sends its own the same way, payloads/fgtw session.rs).
            Carrier::Net { socket, pt, to, peer, start, inbox } => {
                let hash = *blake3::hash(&doc).as_bytes();
                for (_, d) in pt.send(*to, doc, start.elapsed().as_micros() as u64, vsf::eagle_time_oscillations()) {
                    socket.send_to(&d, *peer).map_err(|e| e.to_string())?;
                }
                loop {
                    match net_turn(socket, pt, *to, *peer, *start, inbox, Some(&hash))? {
                        Some(true) => return Ok(()),
                        Some(false) => return Err("no answer from that address: Photon Transport gave up on a document".into()),
                        None => {}
                    }
                }
            }
        }
    }

    /// The next document from the far device. Each wait is the carrier's own: a read the device holds on the cable, Photon Transport's deadlines on the network.
    async fn recv(&mut self) -> Result<Vec<u8>, String> {
        match self {
            Carrier::Cable(link) => loop {
                let r = ferros_link::pt::call(link, &ferros_link::pt::command(ferros_cable::command::caps::SESSION, ferros_cable::Op::Read, &[])).await?;
                match r.split_first() {
                    Some((0, doc)) => return Ok(doc.to_vec()),
                    // The device held the read for its lease and has nothing yet: read again, held again.
                    Some((&ferros_cable::command::held::STILL, _)) => continue,
                    Some((_, words)) => return Err(format!("the device on the cable: {}", String::from_utf8_lossy(words).trim_end())),
                    None => return Err("the device on the cable gave an empty answer".into()),
                }
            },
            Carrier::Net { socket, pt, to, peer, start, inbox } => loop {
                if let Some(doc) = inbox.pop_front() {
                    return Ok(doc);
                }
                net_turn(socket, pt, *to, *peer, *start, inbox, None)?;
            },
        }
    }
}

/// The network carrier to `peer`, Photon Transport signed with a key made for this run.
/// The far device holds the transport's signer to nothing (payloads/fgtw takes a session's documents by where they came from, and the hello inside is what it checks), so the key names nobody and this program needs no device key to carry.
fn net(peer: std::net::SocketAddr) -> Result<Carrier, String> {
    let socket = std::net::UdpSocket::bind(if peer.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).map_err(|e| e.to_string())?;
    // WHY 2^6 ms: the tick Photon Transport's resend deadlines are looked at on; a network deadline, never a poll of the device.
    socket.set_read_timeout(Some(std::time::Duration::from_millis(1 << 6))).map_err(|e| e.to_string())?;
    let key = ed25519_dalek::SigningKey::from_bytes(&fgtw::random32());
    Ok(Carrier::Net { socket, pt: Box::new(Pt::new(key)), to: addr_of(peer), peer, start: std::time::Instant::now(), inbox: std::collections::VecDeque::new() })
}

/// The first beacon of this fleet from a device that is not this one (the fleet's devices say where they are on the beacon port while attested): its address and its device key.
fn beacon(handle_proof: &[u8; 32], me: &[u8; 32]) -> Result<(std::net::SocketAddr, [u8; 32]), String> {
    use photon_core::join;
    let socket = std::net::UdpSocket::bind(("0.0.0.0", join::BEACON_PORT)).map_err(|e| format!("the beacon port: {e} (is Photon running here? name the device with --at ADDRESS)"))?;
    let group = std::net::Ipv4Addr::from(join::BEACON_V4);
    socket.join_multicast_v4(&group, &std::net::Ipv4Addr::UNSPECIFIED).map_err(|e| e.to_string())?;
    eprintln!("No device on the cable; listening for a device of the fleet on this network (name one with --at ADDRESS to skip this)");
    let mut buf = vec![0u8; 1 << 11];
    loop {
        let (n, from) = socket.recv_from(&mut buf).map_err(|e| e.to_string())?;
        if let Some((hp, port, Some(key))) = join::parse_beacon(&buf[..n]) {
            if hp == *handle_proof && key != *me {
                return Ok((std::net::SocketAddr::new(from.ip(), port), key));
            }
        }
    }
}

/// One exchange: send `docs`, then read until the origin's end makes something of what comes back.
async fn exchange(carrier: &mut Carrier, op: &mut OperatorEnd, docs: Vec<Vec<u8>>) -> Result<Got, String> {
    for d in docs {
        carrier.send(d).await?;
    }
    loop {
        match op.on_message(&carrier.recv().await?) {
            Got::Waiting | Got::Noise => continue,
            got => return Ok(got),
        }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn show_facts(f: &ferros_session::facts::Facts) {
    let yes = |v: Option<bool>| v.map_or("not known", |b| if b { "yes" } else { "no" });
    let num = |v: Option<u64>| v.map_or("not known".to_string(), |n| format!("A#{n}"));
    println!("kernel          {}", f.kernel.map_or("not known".into(), |k| hex(&k)));
    println!("board           {}", match f.board {
        Some(1) => "husky",
        Some(2) => "akita",
        _ => "not known",
    });
    println!("slot            {}", match f.slot {
        Some(0) => "a",
        Some(1) => "b",
        _ => "not known",
    });
    println!("programs        {}", f.programs.map_or("the plain names".into(), |p| hex(&p)));
    println!("up              {}", f.up_microseconds.map_or("not known".into(), |u| format!("A#{} s", u / 1_000_000)));
    println!("person present  {}", yes(f.person_present));
    println!("processes       {}", num(f.processes));
    println!("vault keys      {}", num(f.vault_keys));
    println!("battery         {}", f.battery_percent.map_or("not known".into(), |p| format!("A#{p} %")));
    println!("usb link        {}", yes(f.usb_link));
    println!("route, IPv4     {}", yes(f.route_ipv4));
    println!("route, IPv6     {}", yes(f.route_ipv6));
}

/// The sources as a table for a person (ferros_sources; docs/KOHI.md "The measurement verb"): a line a source, then what kohi's `Rule::KEY` would look at.
/// Every number is the device's own measure of readings it takes anyway; nothing in it is a key or was near one.
fn sources_table(s: &ferros_sources::Sources) -> String {
    use std::fmt::Write as _;
    let mut t = String::new();
    use ferros_sources::{Kind, State, KEY_BITS, KEY_EACH, KEY_FAMILIES};
    // A fraction to three places from whole numbers: `n / d`.
    // WHY the test for 0: the divisor is a span of time from the document, and a source with one reading or none spans none; it has no rate, said as "-".
    let thousandths = |n: u128, d: u128| if d == 0 { "-".to_string() } else { format!("A#{}.{:03}", n / d, n % d * 1000 / d) };
    // WHY max: the columns are as wide as their widest word, the heading among them; a width, not a limit on a value.
    let name = s.lines.iter().map(|l| l.name.len()).max().unwrap_or(0).max("source".len());
    let family = s.lines.iter().map(|l| l.family.len()).max().unwrap_or(0).max("family".len());
    let _ = writeln!(t, "kernel {}, up A#{} s; a window is A#{} readings, a part in A#{} of the measure is credited", s.kernel.map_or("not known".into(), |k| hex(&k)), s.up_microseconds / 1_000_000, 1u64 << s.window_log2, 1u64 << s.derate_log2);
    let _ = writeln!(t, "{:name$}  {:family$}  {:>12}  {:>14}  {:>12}  {:>12}  state", "source", "family", "readings", "readings/s", "bits/reading", "credited");
    for l in &s.lines {
        let state = match (l.kind, l.state) {
            (Kind::Generator, State::Answered) => format!("answered A#{} bytes in A#{} us{}; a generator, by claim and never measured", l.bytes.unwrap_or(0), l.over_microseconds, match l.healthy {
                Some(true) => ", healthy at this boot's gather",
                Some(false) => ", FAILED its health tests at this boot's gather",
                None => "",
            }),
            (Kind::Generator, state) => format!("{}; a generator, by claim and never measured", state.words()),
            (Kind::Asked, state) => format!("{} (taken for this ask, in A#{} us)", state.words(), l.over_microseconds),
            (Kind::Standing, state) => state.words().to_string(),
        };
        if l.kind == Kind::Generator {
            let _ = writeln!(t, "{:name$}  {:family$}  {:>12}  {:>14}  {:>12}  {:>12}  {state}", l.name, l.family, "-", "-", "-", "-");
            continue;
        }
        // Readings a second over the time they span; the measure in thousandths of a bit a reading, only once a window is whole.
        let rate = thousandths(l.readings as u128 * 1_000_000, l.over_microseconds as u128);
        let measured = if l.windows == 0 { "-".to_string() } else { thousandths(l.measured_q16 as u128, 1 << 16) };
        let _ = writeln!(t, "{:name$}  {:family$}  {:>12}  {:>14}  {:>12}  {:>12}  {state}", l.name, l.family, format!("A#{}", l.readings), rate, measured, format!("A#{}", l.credited_bits));
    }
    let held = s.tally(KEY_EACH);
    let _ = writeln!(
        t,
        "A#{} of the families hold A#{KEY_EACH} bits or more, A#{} bits in all: kohi's rule for a key (A#{KEY_BITS} bits from A#{KEY_FAMILIES} families of A#{KEY_EACH} each) would {} on these alone. Measured only: nothing here feeds a key.",
        held.families,
        held.bits,
        if s.meets_key() { "be met" } else { "not be met" }
    );
    t
}

fn write_out(out: &str, doc: &[u8]) -> Result<(), String> {
    if let Some(dir) = std::path::Path::new(out).parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(out, doc).map_err(|e| format!("{out}: {e}"))?;
    eprintln!("Wrote {} bytes to {out}", doc.len());
    Ok(())
}

/// A session open to one device: its carrier, the origin's end, and the older path's keys when that path was taken.
struct Opened {
    carrier: Carrier,
    op: OperatorEnd,
    held: Option<Typed>,
}

impl Opened {
    /// One request and what came of it.
    async fn ask(&mut self, verb: &fgtw::bridge::Verb, argument: Option<&[u8]>) -> Result<Got, String> {
        let docs = self.op.ask(verb, argument).ok_or("the request could not be made")?;
        exchange(&mut self.carrier, &mut self.op, docs).await
    }

    /// The session's end: its keys are overwritten.
    fn end(&mut self) {
        self.op.lock();
        self.held = None;
    }
}

/// Attest and open a session over the first carrier that answers (the cable, then the network), or at the address named.
/// `cable`: the device on the cable and no other.
async fn open(at: Option<std::net::SocketAddr>) -> Result<Opened, String> {
    // The older path's keys, once it has been taken.
    let mut held: Option<Typed> = None;

    // The carriers in their order: the cable when a device is on it, then the network. A device named with --at is asked there.
    let (mut carrier, known) = match at {
        Some(peer) => (net(peer)?, None),
        None => match crate::usb::UsbLink::open_usb().await {
            Ok(link) => (Carrier::Cable(link), None),
            // With a Photon here the fleet's devices are Photon's to list, and its listing is not built: the device is named.
            // (Photon holds the beacon port while it runs, so the listening below never worked beside it.)
            Err(_) if photon_socket().is_some_and(|p| p.exists()) => return Err("no device on the cable: name one with --at ADDRESS (picking a device of the fleet by its name is Photon's to answer here, and is not built yet)".into()),
            Err(_) => {
                let t = typed()?;
                let (peer, key) = beacon(&t.roots.handle_proof, &t.device.keypair().public.to_bytes())?;
                held = Some(t);
                (net(peer)?, Some(key))
            }
        },
    };
    // Which device the carrier reached: a beacon said; a cable or a bare address is asked. Its word is not trusted: the welcome proves it.
    let host = match known {
        Some(k) => k,
        None => {
            carrier.send(wire::who()).await?;
            loop {
                if let Some(k) = wire::read_here(&carrier.recv().await?) {
                    break k;
                }
            }
        }
    };
    eprintln!("A device of the fleet on {} ({}...)", carrier.name(), hex(&host[..4]));

    // The hello: Photon's, over a half made here, when Photon answers; the older path's when it gives no answer at all.
    // A Photon that answers and signs nothing is the end of it: no other way in is tried.
    let (half, public) = fgtw::bridge::Half::new();
    let request = fgtw::bridge::sign_request(&host, &public).map_err(|r| format!("no request could be made: {r:?}"))?;
    let (mut op, hello) = match ask_photon(&request)? {
        Some(answer) => {
            use fgtw::bridge::Unsigned;
            match fgtw::bridge::unsigned_why(&answer) {
                Some(Unsigned::NobodyAttested) => return Err("nobody is attested in Photon on this computer: attest there, and ask again".into()),
                Some(Unsigned::BridgeOff) => return Err("the bridge is off in Photon on this computer: its person turns it on there".into()),
                Some(Unsigned::Refused) => return Err("Photon is attested and could sign no hello for that device: this computer is not a member of the fleet, is locked out of it, or holds no key or chain for it".into()),
                None => {}
            }
            let op = OperatorEnd::riding(half, &answer, &host, PIECE).map_err(|r| format!("Photon's answer is no hello for this session: {r:?}"))?;
            eprintln!("Riding the attest Photon holds on this computer");
            (op, answer)
        }
        None => {
            eprintln!("Photon on this computer gave no answer for the bridge (not running, or it does not answer this yet): the older path, this computer's own key and the handle typed. It goes once Photon answers.");
            let t = match held.take() {
                Some(t) => t,
                None => typed()?,
            };
            let made = OperatorEnd::open(&t.device, &t.attested.fleet_key, &t.attested.chain, &host, PIECE).map_err(|r| format!("no hello could be made: {r:?}"))?;
            held = Some(t);
            made
        }
    };
    match exchange(&mut carrier, &mut op, vec![hello]).await? {
        Got::Open => {}
        Got::Refused(why) => return Err(format!("refused: {}", why.words())),
        Got::Broken(why) => return Err(why.to_string()),
        other => return Err(format!("the session did not open: {other:?}")),
    }
    Ok(Opened { carrier, op, held })
}

/// THE CABLE'S COMMANDS OVER A SESSION (docs/FLEET-SESSION.md; ferros_session `verbs::CABLE`): the carrier `ferros_link` hands every command to when `FERROS_AT` names where the device is.
/// One session for the whole run, opened at the first `UsbLink::open` and ended with the process; each command is one request, its blob the command as the cable carries it, and the answer's blob the device's reply.
struct Carried(tokio::sync::Mutex<Opened>);

impl ferros_link::usb::Carried for Carried {
    fn call<'a>(&'a self, command: &'a [u8]) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Option<Vec<u8>>, String>> + 'a>> {
        Box::pin(async move {
            let mut s = self.0.lock().await;
            match s.ask(&verbs::CABLE, Some(command)).await? {
                Got::Answer { verdict: Verdict::Done, blob: Some(doc), .. } => ferros_session::cable::read(&doc).map_err(|e| format!("the answer is not a whole reply document: {e}")),
                Got::Answer { verdict: Verdict::Failed, .. } => Err("the device took the command over the session and could not hand it to its kernel (nobody present, device remote control off, more than its link takes in one command, or one already with it); its console has the words".into()),
                Got::Answer { verdict: Verdict::Nothing, .. } => Err("the device does not carry the cable's commands over a session (a build from before 2026-12-29)".into()),
                Got::Refused(why) => Err(format!("refused: {}", why.words())),
                Got::Broken(why) => Err(why.to_string()),
                other => Err(format!("no answer: {other:?}")),
            }
        })
    }
}

/// Where `FERROS_AT` says the device is: `cable` for the device on the cable (its session, not its raw commands), else an address, or an address and a port.
/// None when it is not set; the process ends on a value that is neither.
static AT: std::sync::OnceLock<Option<std::net::SocketAddr>> = std::sync::OnceLock::new();

/// `ferros_link`'s opener: the session to the device `FERROS_AT` names.
fn carried() -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Box<dyn ferros_link::usb::Carried>, String>>>> {
    Box::pin(async {
        let at = AT.get().copied().flatten();
        let opened = open(at).await?;
        Ok(Box::new(Carried(tokio::sync::Mutex::new(opened))) as Box<dyn ferros_link::usb::Carried>)
    })
}

/// `FERROS_AT` read, once, at the bridge's start: when it is set, every command that would go to the USB device is carried by a fleet session to the device it names.
pub fn carry_from_env() {
    let Ok(v) = std::env::var("FERROS_AT") else { return };
    let at = if v == "cable" { None } else { Some(address(&v).unwrap_or_else(|| {
            eprintln!("FERROS_AT={v}: not `cable`, an address, or an address and a port");
            std::process::exit(1)
        })) };
    let _ = AT.set(at);
    ferros_link::usb::carry(carried);
}

/// An address, or an address and a port; a bare address is asked on the fleet's frame port.
fn address(a: &str) -> Option<std::net::SocketAddr> {
    a.parse::<std::net::SocketAddr>().ok().or_else(|| a.parse::<std::net::IpAddr>().ok().map(|ip| std::net::SocketAddr::new(ip, photon_core::join::PORT)))
}

/// `session <verb>`: attest, open, ask, write the answer, end.
async fn run(name: &str, at: Option<std::net::SocketAddr>, out: Option<&str>) -> Result<(), String> {
    let (verb, what) = verbs::named(name).filter(|(_, w)| *w != What::Cable).ok_or_else(|| format!("`{name}` is not a verb of the session a person asks by name: {}", verbs::table().iter().filter(|(_, w)| *w != What::Cable).map(|(v, _)| v.name).collect::<Vec<_>>().join(", ")))?;
    let mut session = open(at).await?;
    // A verb that takes a blob (stow: a kist's capsule) reads it from the file named; the others take nothing.
    let argument = match (verb.takes, out) {
        (fgtw::bridge::Takes::Blob, Some(path)) => Some(std::fs::read(path).map_err(|e| format!("{path}: {e}"))?),
        (fgtw::bridge::Takes::Blob, None) => return Err(format!("`{name}` takes a file: ferros-bridge session {name} FILE")),
        _ => None,
    };
    let got = session.ask(&verb, argument.as_deref()).await;
    // The session ends here, whatever came: its keys are overwritten before the answer is shown.
    session.end();
    let got = got?;
    let blob = match got {
        Got::Answer { verdict: Verdict::Done, blob, .. } => blob,
        Got::Answer { verdict: Verdict::Failed, .. } => return Err(format!("the device has `{name}` and it did not succeed there (its console says why: `ferros-bridge session console`)")),
        Got::Answer { verdict: Verdict::Nothing, .. } => return Err(format!("the device does not offer `{name}` (`ferros-bridge session offers` lists what it does)")),
        Got::Refused(why) => return Err(format!("refused: {}", why.words())),
        Got::Broken(why) => return Err(why.to_string()),
        other => return Err(format!("no answer: {other:?}")),
    };
    match (what, blob) {
        (What::Restart, _) => println!("The device is restarting."),
        (What::Stow, _) => println!("Stowed on the device, with no tap there."),
        (What::Offers, Some(ids)) => {
            let table = verbs::table();
            for id in ids.chunks_exact(32) {
                match table.iter().find(|(v, _)| v.id() == id) {
                    Some((v, _)) => println!("{} ({})", v.name, v.domain),
                    None => println!("{} (a verb this bridge does not know)", hex(id)),
                }
            }
        }
        (What::Log | What::Console, Some(doc)) => {
            let d = ferros_ledger::devlog::read(&doc).map_err(|e| format!("the answer is not a whole device log: {e}"))?;
            if let Some(out) = out {
                write_out(out, &doc)?;
            }
            crate::ledger::show_device_log(&d);
        }
        (What::Facts, Some(doc)) => {
            let f = ferros_session::facts::read(&doc).map_err(|e| format!("the answer is not a whole facts document: {e}"))?;
            if let Some(out) = out {
                write_out(out, &doc)?;
            }
            show_facts(&f);
        }
        (What::Sources, Some(doc)) => {
            let s = ferros_sources::read(&doc).map_err(|e| format!("the answer is not a whole sources document: {e}"))?;
            if let Some(out) = out {
                write_out(out, &doc)?;
            }
            print!("{}", sources_table(&s));
        }
        (What::Screen, Some(doc)) => {
            // The screen is one VSF visual, the document tools/screencap writes (ferros_session `screen`): read here as a viewer reads it, written as it came, and said as screencap says its own (it shows nothing itself; any VSF viewer opens the file).
            let v = vsf::visual::Visual::read(&doc).map_err(|e| format!("the answer is not a VSF visual: {e:?}"))?;
            let plane = v.planes.first().ok_or("the visual holds no plane")?;
            let path = out.map(str::to_string).unwrap_or_else(|| format!("target/screen/{:x}.vsf", vsf::eagle_time_oscillations()));
            write_out(&path, &doc)?;
            println!("{path}: {}x{}, {} bytes, the frame before the panel's present stage", plane.width, plane.height, doc.len());
        }
        // Never asked by name here: the cable's commands go through `Carried`.
        (What::Cable, _) => {}
        (_, None) => return Err("the answer came without its document".into()),
    }
    Ok(())
}

pub async fn cmd(args: &[String]) {
    let mut at = None;
    let mut rest: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--at" {
            let Some(a) = args.get(i + 1) else {
                eprintln!("--at takes an address, or an address and a port");
                std::process::exit(1);
            };
            // A bare address is asked on the fleet's frame port.
            at = address(a);
            if at.is_none() {
                eprintln!("--at {a}: not an address");
                std::process::exit(1);
            }
            i += 2;
        } else if args[i] == "--key" {
            let Some(p) = args.get(i + 1) else {
                eprintln!("--key takes the path of this computer's device key");
                std::process::exit(1);
            };
            let _ = KEY_FLAG.set(p.clone());
            i += 2;
        } else {
            rest.push(&args[i]);
            i += 1;
        }
    }
    let r = match rest.as_slice() {
        ["join"] => join(),
        [verb] => run(verb, at, None).await,
        [verb, out] => run(verb, at, Some(out)).await,
        _ => {
            eprintln!("Usage: ferros-bridge session join [--key PATH]");
            eprintln!("       ferros-bridge session <{}> [--at ADDRESS[:PORT]] [--key PATH] [out.vsf]", verbs::table().iter().map(|(v, _)| v.name).collect::<Vec<_>>().join("|"));
            std::process::exit(1);
        }
    };
    if let Err(e) = r {
        eprintln!("session: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use ferros_sources::{Kind, Line, Sources, State};

    fn line(name: &str, family: &str, kind: Kind, state: State, readings: u64, windows: u64, measured_q16: u64, credited_bits: u64, over_microseconds: u64) -> Line {
        Line { name: name.into(), family: family.into(), kind, state, readings, windows, measured_q16, credited_bits, over_microseconds, bytes: None, healthy: None }
    }

    #[test]
    fn the_sources_table_says_each_source_and_what_the_rule_would_see() {
        let s = Sources {
            kernel: Some([0xab; 20]),
            up_microseconds: 7_200_000_000,
            window_log2: 10,
            derate_log2: 2,
            lines: vec![
                // A reading every two seconds for two hours, 1.5 bits a reading as measured.
                line("gauge CURRENT", "battery", Kind::Standing, State::Measured, 3600, 3, 3 << 15, 768, 7_198_000_000),
                line("gauge VCELL", "battery", Kind::Standing, State::Stuck, 3600, 3, 0, 0, 7_198_000_000),
                line("zone BIG", "SoC thermal", Kind::Standing, State::Filling, 900, 0, 0, 0, 899_000_000),
                line("irq touch-int", "interrupt timing", Kind::Standing, State::Silent, 0, 0, 0, 0, 0),
                line("cycle counter around 4 loads", "processor", Kind::Asked, State::Measured, 1 << 13, 8, 5 << 16, 8960, 2_000),
                Line { bytes: Some(24), healthy: Some(true), ..line("firmware TRNG", "firmware generator", Kind::Generator, State::Answered, 0, 0, 0, 0, 1_100) },
            ],
        };
        let t = super::sources_table(&s);
        let row = |name: &str| t.lines().find(|l| l.starts_with(name)).unwrap_or_else(|| panic!("no row for {name}:\n{t}")).split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(row("gauge CURRENT"), "gauge CURRENT battery A#3600 A#0.500 A#1.500 A#768 measured");
        assert_eq!(row("gauge VCELL"), "gauge VCELL battery A#3600 A#0.500 A#0.000 A#0 stuck");
        // No whole window: no measure is said. No readings: no rate either.
        assert_eq!(row("zone BIG"), "zone BIG SoC thermal A#900 A#1.001 - A#0 filling");
        assert_eq!(row("irq touch-int"), "irq touch-int interrupt timing A#0 - - A#0 silent");
        assert_eq!(row("cycle counter"), "cycle counter around 4 loads processor A#8192 A#4096000.000 A#5.000 A#8960 measured (taken for this ask, in A#2000 us)");
        assert_eq!(row("firmware TRNG"), "firmware TRNG firmware generator - - - - answered A#24 bytes in A#1100 us, healthy at this boot's gather; a generator, by claim and never measured");
        let last = t.lines().last().unwrap();
        assert!(last.starts_with("A#2 of the families hold A#64 bits or more, A#9728 bits in all: kohi's rule for a key (A#512 bits from A#2 families of A#64 each) would be met"), "{last}");
        assert!(!t.contains("0x"));
        // One family alone does not meet it, whatever it holds.
        let mut one = s.clone();
        one.lines.truncate(2);
        assert!(super::sources_table(&one).lines().last().unwrap().contains("A#1 of the families hold A#64 bits or more, A#768 bits in all") && super::sources_table(&one).contains("would not be met"));
    }
    /// A holder of an attest at a socket: it reads one request to its end, checks it is the bridge's, and gives `answer`.
    fn holder(path: &std::path::Path, answer: Option<Vec<u8>>) -> std::thread::JoinHandle<([u8; 32], [u8; 32])> {
        use std::io::{Read, Write};
        let l = std::os::unix::net::UnixListener::bind(path).unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut request = Vec::new();
            s.read_to_end(&mut request).unwrap();
            if let Some(a) = answer {
                s.write_all(&a).unwrap();
            }
            fgtw::bridge::sign_asked(&request).unwrap()
        })
    }

    #[test]
    fn the_ask_reaches_the_holder_whole_and_its_answer_comes_back_or_nobody_answered() {
        use fgtw::bridge::{self, Unsigned};
        let dir = std::env::temp_dir().join(format!("ferros-bridge-test-{:x}", vsf::eagle_time_oscillations()));
        std::fs::create_dir_all(&dir).unwrap();
        let (host, x) = ([7u8; 32], [9u8; 32]);
        let request = bridge::sign_request(&host, &x).unwrap();

        // Nobody listening: nobody answered.
        assert_eq!(super::ask_at(&dir.join("none.sock"), &request).unwrap(), None);

        // A holder that signs nothing says why, and saw the host and the key asked for.
        let path = dir.join("off.sock");
        let h = holder(&path, Some(bridge::unsigned(Unsigned::BridgeOff).unwrap()));
        let answer = super::ask_at(&path, &request).unwrap().unwrap();
        assert_eq!(bridge::unsigned_why(&answer), Some(Unsigned::BridgeOff));
        assert_eq!(h.join().unwrap(), (host, x));

        // A holder that closes without a word (a Photon that serves no documents): nobody answered.
        let path = dir.join("mute.sock");
        let h = holder(&path, None);
        assert_eq!(super::ask_at(&path, &request).unwrap(), None);
        h.join().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
