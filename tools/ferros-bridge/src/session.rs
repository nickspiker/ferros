//! `ferros-bridge session`: this computer as an origin of the fleet session (docs/FLEET-SESSION.md "The first slice" and section 5).
//! The owner, 2026-12-07: "make the identity handle the auth, rustdesk style so we can control release builds with many of the same dev features"; "That way if I'm attested here you can get into this device"; "From anywhere. this whole cable plugged in thing is nice and all but :)".
//!
//! The computer is a device of the person's fleet: it has a device key of its own, it was added to the fleet once (`session join`), and at each start the person attests on it by typing their handle.
//! What it holds while it runs, in memory only and overwritten when it ends: the identity seed, and the fleet's current key, opened from the fan-out with its own device key.
//! That key is what it proves to the far device (fgtw BRIDGE.md); no cable, no press on the far device, and a production build answers it as a development build does.
//!
//!   session join                         add this computer to the fleet: its device key made if there is none, a request posted, the words to type on a fleet device's Fleet page behind "Not in range?"
//!   session <verb> [--at ADDRESS[:PORT]] [OUT]
//!                                        attest, open a session over the first carrier that answers (the cable, then the network), ask, write the answer, end
//!   verbs: offers, log, console, facts, screen, restart (ferros_session `verbs::table`)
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

/// What an attest on this computer yields: the identity's roots. In memory only; overwritten when dropped.
struct Roots {
    identity_seed: [u8; 32],
    handle_proof: [u8; 32],
}
impl Drop for Roots {
    fn drop(&mut self) {
        wipe(&mut self.identity_seed);
    }
}

/// THE ATTEST, the one place a typed handle becomes the identity's roots (FLEET-SESSION.md section 5): the handle read from the terminal, the identity seed and the handle proof derived as every device derives them (ihi).
/// This is the piece the owner's identity sketch replaces (fgtw IDENTITY.md: the handle a key in a lookup table that returns an identity key which never changes): everything after it takes `Roots` and never sees a handle.
/// The handle is shown as it is typed (a handle is not a password), held only for the derivation, and overwritten.
fn attest() -> Result<Roots, String> {
    let mut tty = std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty").map_err(|e| format!("the handle is typed at a terminal, and there is none: {e}"))?;
    tty.write_all(b"Handle: ").and_then(|_| tty.flush()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(&tty), &mut line).map_err(|e| e.to_string())?;
    // The line's end is the terminal's, not the handle's; every other character is the handle's own (a space is a character of it).
    let handle = line.strip_suffix('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).unwrap_or(&line);
    let roots = if handle.is_empty() { None } else { Some(Roots { identity_seed: *ihi::handle_to_hash(handle).as_bytes(), handle_proof: *ihi::handle_to_proof(handle).as_bytes() }) };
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

/// A carrier of the session's documents: whole documents each way, in order, and nothing else.
enum Carrier {
    Cable(crate::usb::UsbLink),
    Net { socket: std::net::UdpSocket, pt: Box<Pt>, to: Addr, peer: std::net::SocketAddr, start: std::time::Instant },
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
            Carrier::Cable(link) => {
                let r = ferros_link::pt::call(link, &ferros_link::pt::command(ferros_pt::command::caps::SESSION, ferros_pt::Op::Write, &doc)).await?;
                match r.split_first() {
                    Some((0, _)) => Ok(()),
                    Some((_, words)) => Err(format!("the device on the cable: {}", String::from_utf8_lossy(words).trim_end())),
                    None => Err("the device on the cable gave an empty answer".into()),
                }
            }
            Carrier::Net { socket, pt, to, peer, start } => {
                for (_, d) in pt.send(*to, doc, start.elapsed().as_micros() as u64, vsf::eagle_time_oscillations()) {
                    socket.send_to(&d, *peer).map_err(|e| e.to_string())?;
                }
                Ok(())
            }
        }
    }

    /// The next document from the far device. Each wait is the carrier's own: a read the device holds on the cable, Photon Transport's deadlines on the network.
    async fn recv(&mut self) -> Result<Vec<u8>, String> {
        match self {
            Carrier::Cable(link) => loop {
                let r = ferros_link::pt::call(link, &ferros_link::pt::command(ferros_pt::command::caps::SESSION, ferros_pt::Op::Read, &[])).await?;
                match r.split_first() {
                    Some((0, doc)) => return Ok(doc.to_vec()),
                    // The device held the read for its lease and has nothing yet: read again, held again.
                    Some((&ferros_pt::command::held::STILL, _)) => continue,
                    Some((_, words)) => return Err(format!("the device on the cable: {}", String::from_utf8_lossy(words).trim_end())),
                    None => return Err("the device on the cable gave an empty answer".into()),
                }
            },
            Carrier::Net { socket, pt, to, peer, start } => {
                let mut buf = vec![0u8; 1 << 11];
                loop {
                    let now = start.elapsed().as_micros() as u64;
                    let time = vsf::eagle_time_oscillations();
                    // The socket's read deadline is Photon Transport's tick: its resends are due on its own measured deadlines.
                    let mut out = match socket.recv_from(&mut buf) {
                        Ok((n, from)) if from == *peer => pt.receive(*to, &buf[..n], now, time),
                        Ok(_) => Vec::new(),
                        Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Vec::new(),
                        Err(e) => return Err(e.to_string()),
                    };
                    out.extend(pt.tick(now, time));
                    for (_, d) in out {
                        socket.send_to(&d, *peer).map_err(|e| e.to_string())?;
                    }
                    for e in pt.take_events() {
                        match e {
                            Event::Frame { bytes, signer, .. } => {
                                // A frame in one datagram is acknowledged here, as every reliable frame is; a transfer's DONE already said so.
                                if signer.is_none() {
                                    socket.send_to(&pt::packet_ack(time, &bytes), *peer).map_err(|e| e.to_string())?;
                                }
                                if wire::kind(&bytes).is_some() {
                                    return Ok(bytes);
                                }
                            }
                            Event::Sent { ok: false, .. } => return Err("no answer from that address: Photon Transport gave up on a document".into()),
                            _ => {}
                        }
                    }
                }
            }
        }
    }
}

/// The network carrier to `peer`, Photon Transport signed with this device's key.
fn net(device: &SigningBundle, peer: std::net::SocketAddr) -> Result<Carrier, String> {
    let socket = std::net::UdpSocket::bind(if peer.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).map_err(|e| e.to_string())?;
    // WHY 2^6 ms: the tick Photon Transport's resend deadlines are looked at on; a network deadline, never a poll of the device.
    socket.set_read_timeout(Some(std::time::Duration::from_millis(1 << 6))).map_err(|e| e.to_string())?;
    let key = ed25519_dalek::SigningKey::from_bytes(&device.keypair().secret.to_bytes());
    Ok(Carrier::Net { socket, pt: Box::new(Pt::new(key)), to: addr_of(peer), peer, start: std::time::Instant::now() })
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

fn write_out(out: &str, doc: &[u8]) -> Result<(), String> {
    if let Some(dir) = std::path::Path::new(out).parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(out, doc).map_err(|e| format!("{out}: {e}"))?;
    eprintln!("Wrote {} bytes to {out}", doc.len());
    Ok(())
}

/// `session <verb>`: attest, open, ask, write the answer, end.
async fn run(name: &str, at: Option<std::net::SocketAddr>, out: Option<&str>) -> Result<(), String> {
    let (verb, what) = verbs::named(name).ok_or_else(|| format!("`{name}` is not a verb of the session: {}", verbs::table().iter().map(|(v, _)| v.name).collect::<Vec<_>>().join(", ")))?;
    let device = device_key()?.ok_or_else(|| format!("this computer has no device key at {}: `ferros-bridge session join` makes one and asks the fleet to add it", key_path()))?;
    let me = device.keypair().public.to_bytes();
    let roots = attest()?;
    let attested = fleet(&roots, &device)?;

    // The carriers in their order: the cable when a device is on it, then the network. A device named with --at is asked there.
    let (mut carrier, known) = match at {
        Some(peer) => (net(&device, peer)?, None),
        None => match crate::usb::UsbLink::open().await {
            Ok(link) => (Carrier::Cable(link), None),
            Err(_) => {
                let (peer, key) = beacon(&roots.handle_proof, &me)?;
                (net(&device, peer)?, Some(key))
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

    let (mut op, hello) = OperatorEnd::open(&device, &attested.fleet_key, &attested.chain, &host, PIECE).map_err(|r| format!("no hello could be made: {r:?}"))?;
    match exchange(&mut carrier, &mut op, vec![hello]).await? {
        Got::Open => {}
        Got::Refused(why) => return Err(format!("refused: {}", why.words())),
        Got::Broken(why) => return Err(why.to_string()),
        other => return Err(format!("the session did not open: {other:?}")),
    }
    let docs = op.ask(&verb, None).ok_or("the request could not be made")?;
    let got = exchange(&mut carrier, &mut op, docs).await?;
    // The session ends here, whatever came: its keys are overwritten before the answer is shown.
    op.lock();
    drop(attested);
    drop(roots);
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
        (What::Screen, Some(doc)) => {
            // The screen is one VSF visual, the document tools/screencap writes (ferros_session `screen`): read here as a viewer reads it, written as it came, and said as screencap says its own (it shows nothing itself; any VSF viewer opens the file).
            let v = vsf::visual::Visual::read(&doc).map_err(|e| format!("the answer is not a VSF visual: {e:?}"))?;
            let plane = v.planes.first().ok_or("the visual holds no plane")?;
            let path = out.map(str::to_string).unwrap_or_else(|| format!("target/screen/{:x}.vsf", vsf::eagle_time_oscillations()));
            write_out(&path, &doc)?;
            println!("{path}: {}x{}, {} bytes, the frame before the panel's present stage", plane.width, plane.height, doc.len());
        }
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
            at = a.parse::<std::net::SocketAddr>().ok().or_else(|| a.parse::<std::net::IpAddr>().ok().map(|ip| std::net::SocketAddr::new(ip, photon_core::join::PORT)));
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
