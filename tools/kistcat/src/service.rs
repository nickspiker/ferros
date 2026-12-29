//! `kistcat service ...`: a service's signed address set in the phonebook (docs/SERVICES.md): made, signed with every egg of the service's key, published to fgtw.org, read back and checked.
//! The record, its set and their checks are the fgtw crate's (`fgtw::phonebook`), the same code a device reads them with.

use crate::{fail, hex, parse_hex32, short, signing_bundle};
use fgtw::client::{FgtwResponse, FgtwTransport, PbError};
use fgtw::phonebook::{EggPolicy, Record, SERVICE_EGGS, ServiceAddr, ServiceAt, ServiceWay, service_label};
use fgtw::pq::FleetSigner;
use std::path::PathBuf;

/// fgtw.org's phonebook over plain HTTP, as a device reaches it.
const SEED: &str = "http://fgtw.org/";

/// One POST to the phonebook: the request's bytes out, the answer's status and bytes back.
struct Seed(String);

impl FgtwTransport for Seed {
    fn post(&self, body: Vec<u8>) -> Result<FgtwResponse, String> {
        let mut r = ureq::post(&self.0).header("Content-Type", "application/vnd.vsf").config().http_status_as_error(false).build().send(&body[..]).map_err(|e| format!("{}: {e}", self.0))?;
        let status = r.status().as_u16();
        let body = r.body_mut().read_to_vec().map_err(|e| format!("{}: {e}", self.0))?;
        Ok(FgtwResponse { status, body })
    }
}

/// A way as a person types it, for the number the set carries.
fn way_number(s: &str) -> u64 {
    match s {
        "http" => ServiceWay::Http as u64,
        "https" => ServiceWay::Https as u64,
        "pt" => ServiceWay::PhotonTransport as u64,
        "phonebook" => ServiceWay::Phonebook as u64,
        other => fail(format!("--way {other}: one of http, https, pt, phonebook")),
    }
}

/// A way's number as a person reads it.
fn way_text(a: &ServiceAddr) -> &'static str {
    match a.way() {
        ServiceWay::Http => "http",
        ServiceWay::Https => "https",
        ServiceWay::PhotonTransport => "pt",
        ServiceWay::Phonebook => "phonebook",
        ServiceWay::Unknown => "a way this build does not know",
    }
}

/// Where an entry answers, as a person types it: a number with its port (`192.0.2.1:80`, `[2001:db8::1]:80`), else a name with its port (`kists.fgtw.org:80`).
fn at(s: &str) -> ServiceAt {
    if let Ok(n) = s.parse::<core::net::SocketAddr>() {
        return ServiceAt::Number(n);
    }
    let (host, port) = s.rsplit_once(':').unwrap_or_else(|| fail(format!("--at {s}: a number or a name, then a colon and the port")));
    let port = port.parse::<u16>().unwrap_or_else(|_| fail(format!("--at {s}: the port after the colon is a number below 65536")));
    if host.is_empty() {
        fail(format!("--at {s}: no name before the colon"));
    }
    ServiceAt::Name { host: host.to_string(), port }
}

fn entry_text(a: &ServiceAddr) -> String {
    let place = match &a.at {
        ServiceAt::Number(n) => n.to_string(),
        ServiceAt::Name { host, port } => format!("{host}:{port}"),
    };
    format!("{place} {}{}", way_text(a), a.path.as_deref().map(|p| format!(" {p}")).unwrap_or_default())
}

/// The service's key from its secret file, on the Spirix lattice scheme (owner, 2026-12-22: every key takes its lattice half there): the eggs are Ed25519, the Spirix lattice one and SLH-DSA, the three a device's pinned ferros bundle holds keys for.
fn spirix(path: &std::path::Path) -> fgtw::pq::SigningBundle {
    signing_bundle(path).on_spirix().unwrap_or_else(|| fail("this key file holds no seed for its Spirix lattice key"))
}

/// The bundle a device checks this service's eggs against: for the ferros key the one pinned in every build (`ferros_kist::native::ferros_bundle`), so a set a device would refuse is refused here before it is sent; for any other key its own.
fn reader_bundle(service: &[u8; 32], own: fgtw::pq::KeyBundle) -> fgtw::pq::KeyBundle {
    if *service == ferros_kist::native::FERROS_KEY { ferros_kist::native::ferros_bundle() } else { own }
}

fn pb_text(e: PbError) -> String {
    e.to_string()
}

/// What both verbs take: whose service, which label, which one of the label, and where the phonebook is.
#[derive(Default)]
struct Common {
    key: Option<PathBuf>,
    service: Option<[u8; 32]>,
    label: Option<String>,
    of: Option<u64>,
    to: Option<String>,
    out: Option<PathBuf>,
    bundle_out: Option<PathBuf>,
    dry: bool,
    entries: Vec<ServiceAddr>,
}

fn parse(args: &[String]) -> Common {
    let mut c = Common::default();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let mut val = || it.next().cloned().unwrap_or_else(|| fail(format!("{flag} needs a value")));
        match flag.as_str() {
            "--key" => c.key = Some(val().into()),
            "--service" => c.service = Some(parse_hex32(&val()).unwrap_or_else(|e| fail(format!("--service: {e}")))),
            "--label" => c.label = Some(val()),
            "--of" => {
                let v = val();
                c.of = Some(v.parse::<u64>().unwrap_or_else(|_| fail(format!("--of {v}: a number"))));
            }
            "--to" => c.to = Some(val()),
            "--out" => c.out = Some(val().into()),
            "--bundle" => c.bundle_out = Some(val().into()),
            "--dry" => c.dry = true,
            "--at" => c.entries.push(ServiceAddr { at: at(&val()), way: u64::MAX, path: None }),
            "--way" => {
                let w = way_number(&val());
                c.entries.last_mut().unwrap_or_else(|| fail("--way follows the --at it belongs to")).way = w;
            }
            "--path" => {
                let p = val();
                c.entries.last_mut().unwrap_or_else(|| fail("--path follows the --at it belongs to")).path = Some(p);
            }
            other => fail(format!("unknown argument {other}")),
        }
    }
    c
}

/// `kistcat service put --key <secret .key.vsf> --label PHRASE [--of N] (--at PLACE --way WAY [--path P])... [--to URL] [--out FILE] [--bundle FILE] [--dry]`.
/// The set is signed with every egg of the key, checked here as a device that ships the key's bundle checks it, sent, then read back from the phonebook and checked again; `--out` keeps the answer read back, the copy a release or a capsule ships.
/// `--dry` signs and checks and sends nothing.
fn put(args: &[String]) {
    let c = parse(args);
    let key = spirix(&c.key.clone().unwrap_or_else(|| fail("--key <the service's secret .key.vsf>")));
    let phrase = c.label.clone().unwrap_or_else(|| fail("--label PHRASE (English, e.g. \"satellite images\")"));
    if c.entries.is_empty() {
        fail("a set needs at least one --at PLACE --way WAY");
    }
    if let Some(e) = c.entries.iter().find(|e| e.way == u64::MAX) {
        fail(format!("{}: its --way is not given", entry_text(e)));
    }
    let service = key.public().ed25519();
    let bundle = reader_bundle(&service, key.public());
    let label = service_label(&phrase);
    let made = vsf::eagle_time_oscillations();
    let (rec, eggs, set) = Record::sign_service_address_set(&service, &label, c.of, &c.entries, made, |msg| key.eggs(msg, SERVICE_EGGS));
    let policy = EggPolicy { for_signer: &|who| (who == &service).then(|| (bundle.clone(), SERVICE_EGGS)) };
    if !rec.verify_service_set_with(&eggs, &set, &policy) {
        fail("the set just signed does not verify with all three eggs: nothing sent");
    }
    println!("service {} \"{phrase}\"{}: label {}, {} entries, record {} bytes, eggs {} bytes, set {} bytes, every egg verified", short(&service), c.of.map(|n| format!(" of {n}")).unwrap_or_default(), hex(&label[..8]), c.entries.len(), rec.0.len(), eggs.len(), set.len());
    for e in &c.entries {
        println!("  {}", entry_text(e));
    }
    if let Some(out) = &c.bundle_out {
        // The key's public halves (`KeyBundle::to_bytes`): what an asker that is not asking for the ferros key's service hands the identity service with its ask (payloads/fgtw service.rs).
        let b = bundle.to_bytes();
        std::fs::write(out, &b).unwrap_or_else(|e| fail(format!("{}: {e}", out.display())));
        println!("{}: the key's public bundle, {} bytes", out.display(), b.len());
    }
    if c.dry {
        println!("dry: nothing sent");
        return;
    }
    let seed = Seed(c.to.clone().unwrap_or_else(|| SEED.to_string()));
    fgtw::client::pb_put(&seed, &rec, &eggs, Some(&set)).unwrap_or_else(|e| fail(format!("not published: {}", pb_text(e))));
    let doc = fgtw::client::pb_service_doc(&service, &label, c.of).unwrap_or_else(|e| fail(e));
    let answer = seed.post(doc).unwrap_or_else(|e| fail(e));
    let bytes = fgtw::client::pb_answer(answer.status, answer.body).unwrap_or_else(|e| fail(format!("published, but not read back: {}", pb_text(e))));
    let back = fgtw::client::pb_service_read(&bytes, &service, &label, c.of, &policy).unwrap_or_else(|e| fail(format!("published, but what came back does not check: {}", pb_text(e))));
    if back.published != made || back.addrs != c.entries {
        fail("published, but the phonebook answers with another set than the one just sent");
    }
    println!("published to {} and read back the same, every egg verified", seed.0);
    if let Some(out) = &c.out {
        std::fs::write(out, &bytes).unwrap_or_else(|e| fail(format!("{}: {e}", out.display())));
        println!("{}: the answer as read back, {} bytes", out.display(), bytes.len());
    }
}

/// `kistcat service get (--key <secret .key.vsf> | --service HEX64) --label PHRASE [--of N] [--to URL] [--out FILE]`.
/// With the key, all three eggs are checked against its bundle; with the service's public key alone, its Ed25519 egg.
fn get(args: &[String]) {
    let c = parse(args);
    let phrase = c.label.clone().unwrap_or_else(|| fail("--label PHRASE"));
    let label = service_label(&phrase);
    let held = c.key.as_ref().map(|k| spirix(k).public());
    let service = match (&held, c.service) {
        (Some(b), _) => b.ed25519(),
        (None, Some(s)) => s,
        (None, None) => fail("--key <secret .key.vsf> or --service HEX64"),
    };
    // The ferros key's services are checked against the pinned bundle with no key file at all.
    let bundle = held.map(|b| reader_bundle(&service, b)).or_else(|| (service == ferros_kist::native::FERROS_KEY).then(ferros_kist::native::ferros_bundle));
    let policy = EggPolicy { for_signer: &|who| bundle.as_ref().filter(|_| who == &service).map(|b| (b.clone(), SERVICE_EGGS)) };
    let seed = Seed(c.to.clone().unwrap_or_else(|| SEED.to_string()));
    let doc = fgtw::client::pb_service_doc(&service, &label, c.of).unwrap_or_else(|e| fail(e));
    let answer = seed.post(doc).unwrap_or_else(|e| fail(e));
    let bytes = fgtw::client::pb_answer(answer.status, answer.body).unwrap_or_else(|e| fail(pb_text(e)));
    let set = fgtw::client::pb_service_read(&bytes, &service, &label, c.of, &policy).unwrap_or_else(|e| fail(pb_text(e)));
    println!("service {} \"{phrase}\"{}: {} entries, published {}, {}", short(&service), c.of.map(|n| format!(" of {n}")).unwrap_or_default(), set.addrs.len(), crate::day(set.published), if bundle.is_some() { "every egg verified" } else { "its Ed25519 egg verified" });
    for e in &set.addrs {
        println!("  {}", entry_text(e));
    }
    if let Some(out) = &c.out {
        std::fs::write(out, &bytes).unwrap_or_else(|e| fail(format!("{}: {e}", out.display())));
        println!("{}: the answer as read, {} bytes", out.display(), bytes.len());
    }
}

pub fn service(args: &[String]) {
    match args.first().map(String::as_str) {
        Some("put") => put(&args[1..]),
        Some("get") => get(&args[1..]),
        _ => crate::usage(),
    }
}
