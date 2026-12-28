//! The relay's half of the SGP.22 client (docs/WATEO.md "Step 2's shape"): the profile server's TLS and JSON on this computer, the chip's half on a device reached over the cable.
//!
//! The device's half today is `rmnetctl` (payloads/rmnetctl): one ES10 command to the eUICC thru the modem driver, the chip's answer printed on the device's console and read back here.
//! That read is a development scaffold: the answer's path becomes a typed reply when the client's device half is a process of its own.
//!
//! Usage:
//!   esim-relay notices            the notifications the chip holds for profile servers: sequence number, operation, server
//!   esim-relay deliver            each of them sent to its server (ES9+ HandleNotification), and removed from the chip when the server took it
//!
//! The trust store holds one certificate, the GSMA's RSP2 Root CI1 (gsma-rsp2-root-ci1.der), and its key identifier must be among those the chip itself names (EuiccInfo1) before anything is sent.
//! Nothing here is kept: no file is written.

use std::process::Command;
use std::sync::Arc;

/// The GSMA's root for consumer profile servers (SGP.22 version 2 and 3), as published; a profile server's certificate is issued under it and under no public web authority.
const ROOT: &[u8] = include_bytes!("../gsma-rsp2-root-ci1.der");
/// The root's subject key identifier, which the chip lists among the issuers it verifies servers by (EuiccInfo1, `euiccCiPKIdListForVerification`).
const ROOT_KEY_ID: [u8; 20] = [0x81, 0x37, 0x0F, 0x51, 0x25, 0xD0, 0xB1, 0xD4, 0x08, 0xD4, 0xC3, 0xB2, 0x32, 0xE6, 0xD2, 0x5E, 0x79, 0x5B, 0xEB, 0xFB];

fn repo() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn bridge(args: &[&str]) -> Vec<u8> {
    let out = Command::new(repo().join("target/debug/ferros-bridge")).args(args).env_remove("ANDROID_SERIAL").output().unwrap_or_else(|e| die(&format!("ferros-bridge did not run: {e}")));
    out.stdout
}

fn die(why: &str) -> ! {
    eprintln!("esim-relay: {why}");
    std::process::exit(1)
}

/// The console's newest `rmnetctl` answer: the device's stamp on its first line, and the bytes.
fn newest_reply(console: &[u8]) -> Option<(u64, Vec<u8>)> {
    let text = String::from_utf8_lossy(console);
    let mut got: Option<(u64, String)> = None;
    for l in text.lines() {
        // A line is `t<stamp> rmnetctl: <what rmnetctl wrote>`.
        let Some((stamp, said)) = l.strip_prefix('t').and_then(|r| r.split_once(" rmnetctl: ")) else { continue };
        if let Some(hex) = said.strip_prefix("rmnetctl: reply G#") {
            got = stamp.parse().ok().map(|t| (t, hex.to_string()));
        } else if let (Some(hex), Some(g)) = (said.strip_prefix('+'), got.as_mut()) {
            g.1.push_str(hex);
        }
    }
    let (t, hex) = got?;
    let b = hex.as_bytes();
    // WHY the checks: the text is the device's console, which other processes write to as well; a line that is not whole hex is not an answer.
    if b.len() % 2 != 0 || !b.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    Some((t, b.chunks(2).map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap()).collect()))
}

/// One ES10 command to the chip on the device's second stack (the modem driver's `rmnet` op G#13), its answer after the driver's status and the card's two status bytes.
fn chip(cmd: &[u8]) -> Vec<u8> {
    let before = newest_reply(&bridge(&["diag", "console kept 64"])).map(|(t, _)| t);
    let mut hex = String::from("13");
    for b in cmd {
        hex.push_str(&format!("{b:02X}"));
    }
    let bin = repo().join("target/el0/aarch64-unknown-none/release/rmnetctl.bin");
    bridge(&["spawn", bin.to_str().unwrap(), &hex, "--name", "rmnetctl", "--use", "rmnet"]);
    // The answer is on the console once the chip has given it: asked for until a newer one than the last is there (the driver gives each of the exchange's messages 2^3 s).
    for _ in 0..1 << 5 {
        if let Some((t, r)) = newest_reply(&bridge(&["diag", "console kept 64"])) {
            if Some(t) != before {
                if r.len() < 3 || r[0] != 0 {
                    die(&format!("the modem driver's status for the command: {:02X?}", &r[..r.len().min(5)]));
                }
                if r[1] != 0x90 || r[2] != 0 {
                    die(&format!("the chip's status words: {:02X}{:02X}", r[1], r[2]));
                }
                return r[3..].to_vec();
            }
        }
    }
    die("no answer from the chip on the device's console")
}

/// One BER element at the start of `b`: its tag, its value, and what follows it. None when `b` does not hold one whole.
fn tlv(b: &[u8]) -> Option<(u32, &[u8], &[u8])> {
    // WHY every `get` and length check here: the bytes are the chip's or a server's, external to this program.
    let mut i = 1;
    let mut tag = *b.first()? as u32;
    if tag & 0x1F == 0x1F {
        loop {
            let c = *b.get(i)?;
            i += 1;
            tag = tag << 8 | c as u32;
            if c & 0x80 == 0 {
                break;
            }
        }
    }
    let l = *b.get(i)? as usize;
    i += 1;
    let len = if l < 0x80 {
        l
    } else {
        let n = l & 0x7F;
        let mut v = 0usize;
        for _ in 0..n {
            v = v << 8 | *b.get(i)? as usize;
            i += 1;
        }
        v
    };
    let end = i.checked_add(len)?;
    if end > b.len() {
        return None;
    }
    Some((tag, &b[i..end], &b[end..]))
}

/// The value of the first element with `tag` among the elements of `b`.
fn find(mut b: &[u8], tag: u32) -> Option<&[u8]> {
    while let Some((t, v, rest)) = tlv(b) {
        if t == tag {
            return Some(v);
        }
        b = rest;
    }
    None
}

/// A notification the chip holds: the element whole as the server takes it, its sequence number's bytes, its operation bits, and its server's address.
struct Notice {
    whole: Vec<u8>,
    seq: Vec<u8>,
    operation: Vec<u8>,
    address: String,
}

/// ES10b RetrieveNotificationsList with no filter (`BF2B00`): every pending notification, each a signed one (a SEQUENCE opening with its `BF2F` body) or a profile installation result (`BF37`, its `BF27` data holding the `BF2F`).
fn notices() -> Vec<Notice> {
    let r = chip(&[0xBF, 0x2B, 0x00]);
    let Some(list) = tlv(&r).filter(|t| t.0 == 0xBF2B).and_then(|t| find(t.1, 0xA0)) else { die("the chip's notification list does not read") };
    let mut out = Vec::new();
    let mut b = list;
    while let Some((tag, v, rest)) = tlv(b) {
        let whole = b[..b.len() - rest.len()].to_vec();
        let meta = match tag {
            0x30 => find(v, 0xBF2F),
            0xBF37 => find(v, 0xBF27).and_then(|d| find(d, 0xBF2F)),
            _ => None,
        };
        let Some(meta) = meta else { die("a pending notification of a shape this relay does not know") };
        let (Some(seq), Some(op), Some(addr)) = (find(meta, 0x80), find(meta, 0x81), find(meta, 0x0C)) else { die("a notification without its sequence number, operation or address") };
        out.push(Notice { whole, seq: seq.to_vec(), operation: op.to_vec(), address: String::from_utf8_lossy(addr).into_owned() });
        b = rest;
    }
    out
}

/// The operation bits' names (SGP.22 `NotificationEvent`): bit 0 install, 1 enable, 2 disable, 3 delete, counted from the bit string's first bit.
fn operation(bits: &[u8]) -> &'static str {
    // A BIT STRING's value: the count of unused bits, then the bits.
    match bits.get(1) {
        Some(0x80) => "install",
        Some(0x40) => "enable",
        Some(0x20) => "disable",
        Some(0x10) => "delete",
        _ => "?",
    }
}

fn seq_text(seq: &[u8]) -> String {
    format!("G#{}", seq.iter().map(|b| format!("{b:02X}")).collect::<String>())
}

/// Base64 as the profile server's JSON carries binary (RFC 4648, padded): the server's language, spoken here and nowhere on the device.
fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            // A group of one byte fills two characters, of two bytes three; the rest is padding.
            if k <= c.len() {
                s.push(A[(v >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// The agent every profile server is reached by: TLS trusting the GSMA's root and nothing else.
fn agent() -> ureq::Agent {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(rustls::pki_types::CertificateDer::from(ROOT)).unwrap_or_else(|e| die(&format!("the GSMA root does not load: {e}")));
    let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().unwrap_or_else(|e| die(&format!("TLS: {e}"))).with_root_certificates(roots).with_no_client_auth();
    ureq::AgentBuilder::new().tls_config(Arc::new(cfg)).build()
}

/// The chip must itself verify servers by the root this relay trusts: its EuiccInfo1 (`BF2000`) lists the issuers' key identifiers (`A9`).
fn check_root() {
    let r = chip(&[0xBF, 0x20, 0x00]);
    let listed = tlv(&r).filter(|t| t.0 == 0xBF20).and_then(|t| find(t.1, 0xA9)).is_some_and(|mut ids| {
        while let Some((_, id, rest)) = tlv(ids) {
            if id == ROOT_KEY_ID {
                return true;
            }
            ids = rest;
        }
        false
    });
    if !listed {
        die("the chip does not name this relay's root among the issuers it verifies servers by: nothing sent");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("notices") => {
            let all = notices();
            println!("{} pending", all.len());
            for n in &all {
                println!("{} {} for {}", seq_text(&n.seq), operation(&n.operation), n.address);
            }
        }
        Some("deliver") => {
            check_root();
            let agent = agent();
            for n in notices() {
                let url = format!("https://{}/gsma/rsp2/es9plus/handleNotification", n.address);
                let body = format!("{{\"pendingNotification\":\"{}\"}}", base64(&n.whole));
                let sent = agent.post(&url).set("Content-Type", "application/json").set("X-Admin-Protocol", "gsma/rsp/v2.2.0").set("User-Agent", "gsma-rsp-lpad").send_string(&body);
                match sent {
                    // The server took it (204 by SGP.22; any 2xx is its acceptance): removed from the chip (ES10b RemoveNotificationFromList, `BF30` with the sequence number).
                    Ok(resp) => {
                        let mut cmd = vec![0xBF, 0x30, n.seq.len() as u8 + 2, 0x80, n.seq.len() as u8];
                        cmd.extend_from_slice(&n.seq);
                        let r = chip(&cmd);
                        let result = tlv(&r).filter(|t| t.0 == 0xBF30).and_then(|t| find(t.1, 0x80)).map(|v| v.to_vec());
                        println!("{} {} for {}: the server answered {}, removal result {:02X?}", seq_text(&n.seq), operation(&n.operation), n.address, resp.status(), result);
                    }
                    Err(e) => println!("{} {} for {}: not delivered, kept on the chip: {e}", seq_text(&n.seq), operation(&n.operation), n.address),
                }
            }
        }
        _ => die("usage: esim-relay notices | deliver"),
    }
}
