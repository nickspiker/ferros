//! fetch: the one process that speaks TLS on the device (docs/RADIO-CONTROLS.md "Naming the carrier"; docs/SERVICES.md 5a).
//! Today it is a test of the handshake from the device and nothing more: each of three carriers' own icon, asked of the carrier's own host over HTTPS, and what came back said on the console.
//! Nothing is kept and nothing is shown: the bytes are counted, the pictures inside are measured, and the process ends.
//! Spawn: `ferros-bridge spawn fetch.bin --name fetch --use udp --entropy`: slot 0 the console, 1 the `udp` endpoint (`UDP_SLOT`).
//! The exit code is the number of hosts that failed (0 all answered).
//! No redirect is followed (owner, 2026-12-29: "No redirects!"): an answer that is not a 200 is a failure, said with its status line.

use std::io::{Read, Write};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod service;

use ferros_rt::tcp::{Conn, Family, Ip, Until};

/// The `udp` endpoint's grant slot: first after the console in the spawn line above.
const UDP_SLOT: u64 = 1;
/// The identity service, for a service test (`--use fgtw` after `--use udp`).
const FGTW_SLOT: u64 = 2;
/// One host's whole exchange, name to close (WHY a deadline: a server gone silent mid-reply would hold the read for ever).
const EXCHANGE: Duration = Duration::from_secs(1 << 5);
/// The three carriers' own hosts, and the place of each one's icon on it (measured 2026-12-27 and 2026-12-29: each answers there over HTTPS with no redirect).
const HOSTS: [(&str, &str); 3] = [("www.att.com", "/favicon.ico"), ("www.t-mobile.com", "/favicon.ico"), ("www.verizon.com", "/favicon.ico")];

/// The runtime's connection as the reader and writer rustls drives, every call held to the exchange's one deadline.
struct Line {
    conn: Conn,
    until: Until,
}

impl Read for Line {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.conn.read(buf, self.until).map_err(|e| std::io::Error::other(format!("{e:?}")))
    }
}

impl Write for Line {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.conn.write(buf, self.until).map_err(|e| std::io::Error::other(format!("{e:?}")))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A little-endian number of `n` bytes at `at`, or None where the bytes are not there.
/// WHY the checked read: `b` is what a server on the public network sent.
/// PROOF: an icon cut short, or a directory entry pointing past the end, would index past the reply and end the process on a carrier's word.
fn le(b: &[u8], at: usize, n: usize) -> Option<usize> {
    let s = b.get(at..at.checked_add(n)?)?;
    Some(s.iter().rev().fold(0usize, |v, &x| v << 8 | x as usize))
}

/// What an ICO file holds, said: each picture's side, its bits a pixel, and whether it is a plain bitmap or a PNG.
fn say_icon(host: &str, body: &[u8]) {
    if le(body, 0, 2) != Some(0) || le(body, 2, 2) != Some(1) {
        println!("fetch: {host}: the body is not an icon file (its first bytes say otherwise)");
        return;
    }
    let count = le(body, 4, 2).unwrap_or(0);
    for i in 0..count {
        let e = 6 + 16 * i;
        let (Some(w), Some(h), Some(bits), Some(size), Some(off)) = (le(body, e, 1), le(body, e + 1, 1), le(body, e + 6, 2), le(body, e + 8, 4), le(body, e + 12, 4)) else {
            println!("fetch: {host}: picture A#{i}: its directory entry is cut short");
            return;
        };
        // A side of zero is the format's own way to write 256.
        let side = |v: usize| if v == 0 { 1 << 8 } else { v };
        let kind = match body.get(off..off.saturating_add(4)) {
            Some([0x89, b'P', b'N', b'G']) => "a PNG",
            Some(_) => "a plain bitmap",
            None => "past the end of the file",
        };
        println!("fetch: {host}: picture A#{i}: A#{} by A#{}, A#{bits} bits a pixel, A#{size} bytes, {kind}", side(w), side(h));
    }
}

/// One host: its name, a connection, the handshake, one GET, read to the close. The body on a 200.
fn one(ip: Ip, config: &Arc<rustls::ClientConfig>, host: &str, path: &str) -> Result<Vec<u8>, String> {
    let until = Until::after(EXCHANGE);
    let t = Instant::now();
    let addr = ip.resolve(host, Family::Any, until).map_err(|e| format!("its name: {e:?}"))?;
    let named = t.elapsed();
    let conn = Conn::connect(ip, SocketAddr::new(addr, 443), until).map_err(|e| format!("the connection: {e:?}"))?;
    let connected = t.elapsed();
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|e| format!("the name for TLS: {e}"))?;
    let mut tls = rustls::ClientConnection::new(config.clone(), name).map_err(|e| format!("the TLS client: {e}"))?;
    let mut line = Line { conn, until };
    while tls.is_handshaking() {
        tls.complete_io(&mut line).map_err(|e| format!("the handshake: {e}"))?;
    }
    let shaken = t.elapsed();
    let suite = tls.negotiated_cipher_suite().map(|s| format!("{:?}", s.suite())).unwrap_or_default();
    let version = tls.protocol_version().map(|v| format!("{v:?}")).unwrap_or_default();
    let mut stream = rustls::Stream::new(&mut tls, &mut line);
    // The agent says what this is and no more. Measured 2026-12-29: www.t-mobile.com answers 403 to any agent with "fetch" in it ("ferros fetch", "ferros-fetch", "fetch") and 200 to "ferros", to none, and to a browser's.
    let ask = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: ferros\r\nAccept: */*\r\nConnection: close\r\n\r\n");
    stream.write_all(ask.as_bytes()).map_err(|e| format!("the request: {e}"))?;
    let mut got = Vec::new();
    // A peer that closes without TLS's own goodbye is an error to rustls; what came before it is still the reply, and its length is checked against the header below.
    let ended = stream.read_to_end(&mut got).err();
    let whole = t.elapsed();
    let head_end = got.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| format!("no end of the reply's head in A#{} bytes ({ended:?})", got.len()))?;
    let head = String::from_utf8_lossy(&got[..head_end]).into_owned();
    let status = head.lines().next().unwrap_or("").to_string();
    let body = got[head_end + 4..].to_vec();
    println!(
        "fetch: {host}: IPv{} named in A#{} ms, connected at A#{}, TLS up at A#{} ({version}, {suite}), the reply whole at A#{} ms: \"{status}\", a body of A#{} bytes",
        if addr.is_ipv4() { 4 } else { 6 },
        named.as_millis(),
        connected.as_millis(),
        shaken.as_millis(),
        whole.as_millis(),
        body.len()
    );
    if !status.starts_with("HTTP/1.1 200") {
        return Err(format!("not a 200: \"{status}\""));
    }
    let said = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()));
    if said.is_some_and(|n| n != body.len()) {
        return Err(format!("the body is A#{} bytes and the head said A#{}", body.len(), said.unwrap_or(0)));
    }
    Ok(body)
}

/// Bytes built in as a test of the identity service's answer for a service (`service::ask`): `[flags: bit 1 `of` stated][service key 32][label 32][of u64 LE][the key's bundle, or nothing for the ferros key]`.
/// Asked twice: as a process asks at first, then as one whose addresses all failed.
#[cfg(feature = "service-test")]
fn where_is(input: &[u8]) -> i32 {
    // WHY the check: the input is a file named at build, sliced below at fixed offsets.
    if input.len() < 73 {
        println!("fetch: a service test's input is A#73 bytes or more, and this is A#{}", input.len());
        return 1;
    }
    let service: [u8; 32] = input[1..33].try_into().unwrap();
    let label: [u8; 32] = input[33..65].try_into().unwrap();
    let of = (input[0] & 2 != 0).then(|| u64::from_le_bytes(input[65..73].try_into().unwrap()));
    let bundle = (input.len() > 73).then(|| &input[73..]);
    let mut failed = 0;
    // Before the two asks, the last address of the set as kept is named as the one that answered, so the asks after show it first.
    if let Ok(a) = service::ask(FGTW_SLOT, &service, &label, of, bundle, &[], false) {
        if let Some(last) = a.written.last() {
            service::answered(FGTW_SLOT, &service, &label, of, bundle, &a, last);
        }
    }
    for anew in [false, true] {
        let t = Instant::now();
        match service::ask(FGTW_SLOT, &service, &label, of, bundle, &[], anew) {
            Ok(a) => {
                println!("fetch: service ask (anew {anew}): {}, A#{} addresses, in A#{} ms", service::status_text(a.status), a.addrs.len(), t.elapsed().as_millis());
                failed += (a.status > service::NEWER) as i32;
                for e in &a.addrs {
                    let place = match &e.at {
                        fgtw::phonebook::ServiceAt::Number(n) => n.to_string(),
                        fgtw::phonebook::ServiceAt::Name { host, port } => format!("{host} port A#{port}"),
                    };
                    println!("fetch:   {place}, way A#{}{}", e.way, e.path.as_deref().map(|p| format!(", path {p}")).unwrap_or_default());
                }
            }
            Err(e) => {
                println!("fetch: service ask (anew {anew}): {e}");
                failed += 1;
            }
        }
    }
    failed
}

fn main() {
    // A std program has no way to its spawn input yet (the runtime's copy that ran the entry is std's own), so the test's bytes are built in: `FETCH_SERVICE_TEST=<file> tools/std-build.sh std/fetch --features service-test`.
    #[cfg(feature = "service-test")]
    std::process::exit(where_is(include_bytes!(env!("FETCH_SERVICE_TEST"))));
    let ip = Ip::at(UDP_SLOT);
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = match rustls::ClientConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider())).with_safe_default_protocol_versions() {
        Ok(b) => Arc::new(b.with_root_certificates(roots).with_no_client_auth()),
        Err(e) => {
            println!("fetch: the TLS configuration: {e}");
            std::process::exit(1 << 2);
        }
    };
    println!("fetch: a TLS client on the pure-Rust provider, A#{} roots of the public web compiled in", webpki_roots::TLS_SERVER_ROOTS.len());
    let mut failed = 0;
    for (host, path) in HOSTS {
        match one(ip, &config, host, path) {
            Ok(body) => say_icon(host, &body),
            Err(e) => {
                println!("fetch: {host}: {e}");
                failed += 1;
            }
        }
    }
    println!("fetch: done, A#{failed} of A#{} failed", HOSTS.len());
    std::process::exit(failed);
}
