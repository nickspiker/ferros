//! The relay's half of the SGP.22 client (docs/WATEO.md "Step 2's shape"): the profile server's TLS and JSON on this computer, the chip's half on a device reached over the cable.
//!
//! The device's half today is `rmnetctl` (payloads/rmnetctl): one ES10 command to the eUICC thru the modem driver, the chip's answer printed on the device's console and read back here.
//! That read is a development scaffold: the answer's path becomes a typed reply when the client's device half is a process of its own.
//!
//! Usage:
//!   esim-relay notices            the notifications the chip holds for profile servers: sequence number, operation, server
//!   esim-relay deliver            each of them sent to its server (ES9+ HandleNotification), and removed from the chip when the server took it
//!   esim-relay download <file> --tac <8 digits>   the profile an activation code names, downloaded and installed (left disabled); the file holds the code (`LPA:1$server$matching id`), the digits are the device model's type allocation code; `--device <file>` gives the unit's own DeviceInfo (SGP.22 section 4.2: the contents of the element, as the unit's Android declared them, its IMEI among them, so the file stays out of every repository) in place of the one built from the code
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
    chip_op(0x13, cmd)
}

/// The same with the driver's op named: G#13 a command on a channel of its own, G#15 a session's command (the channel kept open after it), G#17 the session's channel closed (no command, no answer).
fn chip_op(op: u8, cmd: &[u8]) -> Vec<u8> {
    let before = newest_reply(&bridge(&["diag", "console kept 64"])).map(|(t, _)| t);
    let mut hex = format!("{op:02X}");
    for b in cmd {
        hex.push_str(&format!("{b:02X}"));
    }
    let bin = repo().join("target/el0/aarch64-unknown-none/release/rmnetctl.bin");
    bridge(&["spawn", bin.to_str().unwrap(), &hex, "--name", "rmnetctl", "--use", "rmnet"]);
    // The answer is on the console once the chip has given it: asked for until a newer one than the last is there, for 2^5 s (the driver gives each of the exchange's messages 2^3 s, and a long command is several).
    // A read of the console that comes back with nothing is counted and said: the cable's session, not the chip, failed then.
    let t0 = std::time::Instant::now();
    let mut empty = 0;
    while t0.elapsed().as_secs() < 1 << 5 {
        let console = bridge(&["diag", "console kept 64"]);
        if console.is_empty() {
            empty += 1;
        }
        if let Some((t, r)) = newest_reply(&console) {
            if Some(t) != before {
                if op == 0x17 {
                    return r;
                }
                if r.len() < 3 || r[0] != 0 {
                    die(&format!("the modem driver's status for the command: {:02X?}", &r[..r.len().min(5)]));
                }
                if r[1] != 0x90 || r[2] != 0 {
                    die(&format!("the chip's status words: {:02X}{:02X}", r[1], r[2]));
                }
                return r[3..].to_vec();
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1 << 8));
    }
    die(&format!("no answer from the chip on the device's console in 2^5 s (A#{empty} reads of the console came back empty; the last answer's stamp before the command: {before:?})"))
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

/// Base64 read (RFC 4648, padding and line ends passed over). None when a character is not of its alphabet.
fn unbase64(t: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut v, mut bits) = (0u32, 0u32);
    for c in t.bytes() {
        let d = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' => continue,
            _ => return None,
        };
        v = v << 6 | d as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((v >> bits) as u8);
        }
    }
    Some(out)
}

/// A DER length.
fn der_len(n: usize) -> Vec<u8> {
    match n {
        0..=0x7F => vec![n as u8],
        0x80..=0xFF => vec![0x81, n as u8],
        _ => vec![0x82, (n >> 8) as u8, n as u8],
    }
}

/// One element: the tag's bytes, the length, the value.
fn element(tag: &[u8], value: &[u8]) -> Vec<u8> {
    let mut e = tag.to_vec();
    e.extend_from_slice(&der_len(value.len()));
    e.extend_from_slice(value);
    e
}

/// One ES9+ function on a profile server: the JSON sent, the JSON answered. A function the server did not execute ends the run with the server's own reason.
fn es9(agent: &ureq::Agent, server: &str, function: &str, body: serde_json::Value) -> serde_json::Value {
    let url = format!("https://{server}/gsma/rsp2/es9plus/{function}");
    let resp = agent.post(&url).set("Content-Type", "application/json").set("X-Admin-Protocol", "gsma/rsp/v2.2.0").set("User-Agent", "gsma-rsp-lpad").send_string(&body.to_string()).unwrap_or_else(|e| die(&format!("{function}: {e}")));
    let v: serde_json::Value = resp.into_string().ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| die(&format!("{function}: an answer that is not JSON")));
    let status = &v["header"]["functionExecutionStatus"];
    if status["status"] != "Executed-Success" {
        die(&format!("{function}: the server refused: {}", status));
    }
    v
}

/// A field of a server's answer as the bytes its base64 holds.
fn field(v: &serde_json::Value, name: &str) -> Vec<u8> {
    v[name].as_str().and_then(unbase64).unwrap_or_else(|| die(&format!("the server's answer lacks {name}")))
}

/// The device's radio capabilities as Android's client declared them for husky (its AuthenticateServer of 2026-12-27): GSM release 8, UTRAN 9, and release 15 for LTE and the three 5G cores.
const CAPABILITIES: [u8; 30] = [0x80, 0x03, 0x08, 0, 0, 0x81, 0x03, 0x09, 0, 0, 0x85, 0x03, 0x0F, 0, 0, 0x88, 0x03, 0x0F, 0, 0, 0x89, 0x03, 0x0F, 0, 0, 0x8A, 0x03, 0x0F, 0, 0];

/// The profile an activation code names, downloaded to the chip and installed (SGP.22 section 3.1.3): the chip and the server authenticate each other thru this relay, the server seals the profile to the chip, and the sealed package goes to the chip in its pieces.
fn download(code: &str, tac: &str, declared: Option<Vec<u8>>) {
    let mut parts = code.trim().split('$');
    let (Some("LPA:1"), Some(server), Some(matching)) = (parts.next(), parts.next(), parts.next()) else { die("the activation code does not read (LPA:1$server$matching id)") };
    if tac.len() != 8 || !tac.bytes().all(|c| c.is_ascii_digit()) {
        die("the type allocation code is 8 digits");
    }
    // The code's digits two to a byte, the first of each pair in the low half (as Android sent husky's).
    let tac: Vec<u8> = tac.as_bytes().chunks(2).map(|p| (p[1] - b'0') << 4 | (p[0] - b'0')).collect();
    check_root();
    let agent = agent();
    // The chip's challenge and what it will verify a server by.
    let r = chip_op(0x15, &[0xBF, 0x2E, 0x00]);
    let Some(challenge) = tlv(&r).filter(|t| t.0 == 0xBF2E).and_then(|t| find(t.1, 0x80)) else { die("the chip's challenge does not read") };
    let info1 = chip_op(0x15, &[0xBF, 0x20, 0x00]);
    let a = es9(&agent, server, "initiateAuthentication", serde_json::json!({ "euiccChallenge": base64(challenge), "euiccInfo1": base64(&info1), "smdpAddress": server }));
    let transaction = a["transactionId"].as_str().unwrap_or_else(|| die("no transaction id")).to_string();
    println!("the server answered the chip's challenge; transaction {transaction}");
    // AuthenticateServer: the server's four signed parts as it gave them, then what this device is and which profile is wanted.
    // What the device is: the unit's own declaration when one is given (`--device`), else the model's code with husky's capabilities.
    // Measured 2026-12-31 (komodo): with husky's capabilities, another code and no IMEI the chip gave the CP no answer to AuthenticateServer, where Android's own declaration on that unit was answered in 2.5 s the day before.
    let device = declared.unwrap_or_else(|| {
        let mut d = element(&[0x80], &tac);
        d.extend_from_slice(&element(&[0xA1], &CAPABILITIES));
        d
    });
    let mut ctx = element(&[0x80], matching.as_bytes());
    ctx.extend_from_slice(&element(&[0xA1], &device));
    let mut body = Vec::new();
    for name in ["serverSigned1", "serverSignature1", "euiccCiPKIdToBeUsed", "serverCertificate"] {
        body.extend_from_slice(&field(&a, name));
    }
    body.extend_from_slice(&element(&[0xA0], &ctx));
    let r = chip_op(0x15, &element(&[0xBF, 0x38], &body));
    if tlv(&r).filter(|t| t.0 == 0xBF38).and_then(|t| find(t.1, 0xA0)).is_none() {
        die(&format!("the chip did not accept the server: {:02X?}", &r[..r.len().min(16)]));
    }
    println!("the chip verified the server and signed its answer");
    let c = es9(&agent, server, "authenticateClient", serde_json::json!({ "transactionId": transaction, "authenticateServerResponse": base64(&r) }));
    let meta = field(&c, "profileMetadata");
    let names = tlv(&meta).filter(|t| t.0 == 0xBF25).map(|t| (find(t.1, 0x91).map(|v| String::from_utf8_lossy(v).into_owned()), find(t.1, 0x92).map(|v| String::from_utf8_lossy(v).into_owned())));
    println!("the server offers: {names:?}");
    let signed2 = field(&c, "smdpSigned2");
    // A confirmation code asked for (the signed part's flag): not carried by this relay.
    if tlv(&signed2).and_then(|t| find(t.1, 0x01)).is_some_and(|f| f != [0]) {
        die("the server asks for a confirmation code, which this relay does not carry");
    }
    let mut body = signed2;
    body.extend_from_slice(&field(&c, "smdpSignature2"));
    body.extend_from_slice(&field(&c, "smdpCertificate"));
    let r = chip_op(0x15, &element(&[0xBF, 0x21], &body));
    if tlv(&r).filter(|t| t.0 == 0xBF21).and_then(|t| find(t.1, 0xA0)).is_none() {
        die(&format!("the chip did not prepare the download: {:02X?}", &r[..r.len().min(16)]));
    }
    println!("the chip prepared the download");
    let g = es9(&agent, server, "getBoundProfilePackage", serde_json::json!({ "transactionId": transaction, "prepareDownloadResponse": base64(&r) }));
    let bpp = field(&g, "boundProfilePackage");
    println!("the sealed package: A#{} bytes", bpp.len());
    // The package's pieces (SGP.22 section 2.5.5): its own header with the secure channel's opening; the first sequence whole; the second's header, then each of its elements; the optional third whole; the last's header, then each of its elements.
    let Some((0xBF36, inner, _)) = tlv(&bpp) else { die("the package does not read") };
    let mut pieces: Vec<Vec<u8>> = Vec::new();
    let mut b = inner;
    while let Some((tag, v, rest)) = tlv(b) {
        let whole = &b[..b.len() - rest.len()];
        let head = &whole[..whole.len() - v.len()];
        match tag {
            0xBF23 => {
                let mut first = bpp[..bpp.len() - inner.len()].to_vec();
                first.extend_from_slice(whole);
                pieces.push(first);
            }
            0xA0 | 0xA2 => pieces.push(whole.to_vec()),
            0xA1 | 0xA3 => {
                pieces.push(head.to_vec());
                let mut e = v;
                while let Some((_, _, r2)) = tlv(e) {
                    pieces.push(e[..e.len() - r2.len()].to_vec());
                    e = r2;
                }
            }
            _ => die(&format!("a piece of the package this relay does not know: tag G#{tag:X}")),
        }
        b = rest;
    }
    let mut last = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        last = chip_op(0x15, piece);
        println!("piece A#{i} of A#{}: A#{} bytes, the chip answered A#{}", pieces.len(), piece.len(), last.len());
        // The chip's result before the last piece is its refusal.
        if !last.is_empty() {
            break;
        }
    }
    chip_op(0x17, &[]);
    // The installation's result (`BF37`): its data's final result is success (`A0`) or an error (`A1`: the command and the reason).
    let result = tlv(&last).filter(|t| t.0 == 0xBF37).and_then(|t| find(t.1, 0xBF27)).and_then(|d| find(d, 0xA2));
    match result.and_then(tlv) {
        Some((0xA0, _, _)) => println!("installed"),
        Some((0xA1, e, _)) => println!("the chip refused the profile: {e:02X?}"),
        _ => println!("no installation result read: {:02X?}", &last[..last.len().min(16)]),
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
        Some("download") => {
            let (Some(file), Some("--tac"), Some(tac)) = (args.get(2), args.get(3).map(String::as_str), args.get(4)) else { die("usage: esim-relay download <file holding the activation code> --tac <8 digits> [--device <file>]") };
            let code = std::fs::read_to_string(file).unwrap_or_else(|e| die(&format!("{file}: {e}")));
            let declared = match (args.get(5).map(String::as_str), args.get(6)) {
                (Some("--device"), Some(f)) => Some(std::fs::read(f).unwrap_or_else(|e| die(&format!("{f}: {e}")))),
                (None, _) => None,
                _ => die("usage: esim-relay download <file holding the activation code> --tac <8 digits> [--device <file>]"),
            };
            download(&code, tac, declared);
        }
        _ => die("usage: esim-relay notices | deliver | download <file> --tac <8 digits> [--device <file>]"),
    }
}
