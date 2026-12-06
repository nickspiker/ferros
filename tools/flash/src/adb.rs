//! ADB, natively (docs/FLASHER.md "The agreed road": in Android first), so the executable needs no platform-tools: Android's own wire protocol over any bulk pipe (usb.rs over nusb, as fastboot is; a script in the tests).
//! What it is used for, and nothing else: the facts of the device in Android (`shell:getprop`) and `reboot:bootloader`.
//! The wire: every message is a 24-byte header (command, two arguments, the payload's length and byte sum, the command's complement), little-endian, then its payload.
//! A connection opens with CNXN; a device that wants proof answers AUTH with a 20-byte token, which the host signs with its RSA key (PKCS#1 v1.5 over the token as if it were a SHA-1 digest, as adb does); a device that does not know the key gets the public key and shows the person its Allow prompt, and the person's tap answers.
//! The key is this tool's own, RSA-2048 (adbd takes no other size), kept with the tool's state as one VSF document (`adb_key`: `signing` the primes p ‖ q as `kgr`, `verification` the modulus as `kvr`, as tools/mkimg keeps the AVB key), so the device asks once per computer.

use crate::fastboot::Transport;
use rsa::traits::{PrivateKeyParts, PublicKeyParts};
use rsa::{BigUint, Pkcs1v15Sign, RsaPrivateKey};
use std::time::Duration;
use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};
use vsf::VsfType;

pub const A_CNXN: u32 = 0x4E58_4E43;
pub const A_AUTH: u32 = 0x4854_5541;
pub const A_OPEN: u32 = 0x4E45_504F;
pub const A_OKAY: u32 = 0x5941_4B4F;
pub const A_CLSE: u32 = 0x4553_4C43;
pub const A_WRTE: u32 = 0x4554_5257;
/// The protocol version that lets either side skip the payload sum (adb's A_VERSION since 2016); the sum is still sent.
pub const VERSION: u32 = 0x0100_0001;
/// The largest payload this host takes in one message.
pub const MAX_DATA: u32 = 1 << 18;
const AUTH_TOKEN: u32 = 1;
const AUTH_SIGNATURE: u32 = 2;
const AUTH_RSAPUBLICKEY: u32 = 3;
const HEADER: usize = 24;

/// How long an ordinary answer may take.
pub const WAIT: Duration = Duration::from_secs(1 << 4);
/// How long the Allow prompt waits for the person's tap.
pub const WAIT_PERSON: Duration = Duration::from_secs(1 << 7);

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// The device did not take the key: the person has not tapped Allow (or tapped Deny) in the time given.
    NotAllowed,
    /// The USB pipe failed.
    Pipe(String),
    /// A message the protocol does not have, or one out of turn.
    Garbled(String),
    /// The device refused a service (`shell:`, `reboot:`).
    Refused(String),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self {
            Error::NotAllowed => write!(f, "the device has not allowed this computer (tap Allow on its screen)"),
            Error::Pipe(s) => write!(f, "USB: {s}"),
            Error::Garbled(s) => write!(f, "an answer ADB does not have: {s}"),
            Error::Refused(s) => write!(f, "the device refused {s}"),
        }
    }
}

/// One message.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub cmd: u32,
    pub arg0: u32,
    pub arg1: u32,
    pub data: Vec<u8>,
}

impl Message {
    pub fn new(cmd: u32, arg0: u32, arg1: u32, data: &[u8]) -> Message {
        Message { cmd, arg0, arg1, data: data.to_vec() }
    }

    /// The 24-byte header for this message.
    pub fn header(&self) -> [u8; HEADER] {
        let sum = self.data.iter().map(|&b| b as u32).fold(0u32, u32::wrapping_add);
        let mut h = [0u8; HEADER];
        for (i, v) in [self.cmd, self.arg0, self.arg1, self.data.len() as u32, sum, !self.cmd].iter().enumerate() {
            h[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        h
    }
}

/// A command word for the words: G# hex as it reads as a little-endian number, and its four letters when they are printable (G#45534C43 is `CLSE`).
pub fn word(c: u32) -> String {
    let b = c.to_le_bytes();
    if b.iter().all(|x| x.is_ascii_graphic()) {
        format!("G#{c:08X} `{}`", String::from_utf8_lossy(&b))
    } else {
        format!("G#{c:08X}")
    }
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// A header read off the wire: the command, its arguments and its payload's length, checked by the command's complement.
pub fn parse_header(h: &[u8]) -> Result<(u32, u32, u32, usize), Error> {
    if h.len() != HEADER {
        return Err(Error::Garbled(format!("a header of A#{} bytes", h.len())));
    }
    let cmd = le32(h, 0);
    if le32(h, 20) != !cmd {
        return Err(Error::Garbled(format!("a header whose check word is not its command's complement (G#{cmd:08X})")));
    }
    let len = le32(h, 12);
    // Checked because the length comes off the wire: a device may send no more than this host said it takes (MAX_DATA, in CNXN), and a larger number would size the read from a stranger's word.
    if len > MAX_DATA {
        return Err(Error::Garbled(format!("a payload of A#{len} bytes, more than the A#{MAX_DATA} asked for")));
    }
    Ok((cmd, le32(h, 4), le32(h, 8), len as usize))
}

/// The host's key.
pub struct Key {
    key: RsaPrivateKey,
}

const KEY_SECTION: &str = "adb_key";

fn key_schema() -> SectionSchema {
    SectionSchema::new(KEY_SECTION).field("signing", TypeConstraint::RsaSigningKey).field("verification", TypeConstraint::RsaVerificationKey)
}

fn be_fixed(x: &BigUint, len: usize) -> Vec<u8> {
    let v = x.to_bytes_be();
    let mut b = vec![0u8; len - v.len()];
    b.extend_from_slice(&v);
    b
}

/// The DigestInfo prefix of a SHA-1 digest (RFC 8017 9.2): adb signs the token as one.
const SHA1_PREFIX: [u8; 15] = [0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2B, 0x0E, 0x03, 0x02, 0x1A, 0x05, 0x00, 0x04, 0x14];

impl Key {
    /// A fresh RSA-2048 key and its VSF document.
    pub fn generate() -> Result<(Key, Vec<u8>), String> {
        let key = RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).map_err(|e| e.to_string())?;
        let k = Key { key };
        let doc = k.document()?;
        Ok((k, doc))
    }

    #[allow(deprecated)]
    fn document(&self) -> Result<Vec<u8>, String> {
        let primes = self.key.primes();
        if primes.len() != 2 {
            return Err("expected two primes".into());
        }
        let mut pq = be_fixed(&primes[0], 128);
        pq.extend_from_slice(&be_fixed(&primes[1], 128));
        let section = key_schema()
            .build()
            .set("signing", VsfType::kgr(pq))
            .and_then(|b| b.set("verification", VsfType::kvr(be_fixed(self.key.n(), 256))))
            .and_then(|b| b.encode())
            .map_err(|e| format!("{e:?}"))?;
        vsf::VsfBuilder::new().creation_time_oscillations(vsf::eagle_time_oscillations()).provenance_only().add_unboxed(KEY_SECTION, section).build()
    }

    /// The key from its document: provenance checked, the primes rebuilt into a key, the stored modulus checked against it.
    #[allow(deprecated)]
    pub fn load(doc: &[u8]) -> Result<Key, String> {
        let s = SectionBuilder::parse_document(key_schema(), doc, None).map_err(|e| format!("{e:?}"))?;
        let first = |name: &str| s.get_fields(name).first().and_then(|f| f.values.first()).cloned();
        let (Some(VsfType::kgr(pq)), Some(VsfType::kvr(n))) = (first("signing"), first("verification")) else {
            return Err("no signing (kgr) and verification (kvr) key in the document".into());
        };
        if pq.len() != 256 {
            return Err(format!("signing key is A#{} bytes, not 256 (p ‖ q of RSA-2048)", pq.len()));
        }
        let (p, q) = (BigUint::from_bytes_be(&pq[..128]), BigUint::from_bytes_be(&pq[128..]));
        let key = RsaPrivateKey::from_p_q(p, q, BigUint::from(65537u32)).map_err(|e| e.to_string())?;
        if key.n().bits() != 2048 || be_fixed(key.n(), 256) != n {
            return Err("the primes do not make the stored modulus".into());
        }
        Ok(Key { key })
    }

    /// The key kept at `path`, or a new one made and written there (on the disk before this returns) when there is none.
    pub fn load_or_make(path: &std::path::Path) -> Result<Key, String> {
        match std::fs::read(path) {
            Ok(doc) => Key::load(&doc).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let (k, doc) = Key::generate()?;
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
                }
                write_private(path, &doc)?;
                Ok(k)
            }
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// The token signed as adb signs it.
    pub fn sign(&self, token: &[u8]) -> Result<Vec<u8>, String> {
        let scheme = Pkcs1v15Sign { hash_len: Some(20), prefix: SHA1_PREFIX.to_vec().into_boxed_slice() };
        self.key.sign(scheme, token).map_err(|e| e.to_string())
    }

    /// The public key in Android's own layout (mincrypt's `RSAPublicKey`, libcrypto_utils android_pubkey.cpp): the modulus's word count, n0inv = -1/n mod 2^32, the modulus, R² mod n with R = 2^2048, the exponent; every word little-endian, least significant first.
    pub fn android_pubkey(&self) -> Vec<u8> {
        let n = self.key.n();
        let le = n.to_bytes_le();
        let n0 = u32::from_le_bytes([le[0], le[1], le[2], le[3]]);
        // Newton's iteration for the inverse of n's low word mod 2^32 (n is odd): five steps from 1, each doubling the correct bits; then negated.
        let mut inv: u32 = 1;
        for _ in 0..5 {
            inv = inv.wrapping_mul(2u32.wrapping_sub(n0.wrapping_mul(inv)));
        }
        let rr = (BigUint::from(1u8) << 4096usize) % n;
        let words = |x: &BigUint| {
            let mut b = x.to_bytes_le();
            b.resize(256, 0);
            b
        };
        let mut out = Vec::with_capacity(4 + 4 + 256 + 256 + 4);
        out.extend_from_slice(&64u32.to_le_bytes());
        out.extend_from_slice(&inv.wrapping_neg().to_le_bytes());
        out.extend_from_slice(&words(n));
        out.extend_from_slice(&words(&rr));
        out.extend_from_slice(&65537u32.to_le_bytes());
        out
    }

    /// What AUTH(RSAPUBLICKEY) carries: the key as adbd reads it, base64 then a space and a name, NUL-ended (adbd's own wire: adb_auth.cpp; the one base64 the tool writes, because adbd takes the key no other way).
    pub fn auth_payload(&self, name: &str) -> Vec<u8> {
        let mut p = base64(&self.android_pubkey()).into_bytes();
        p.push(b' ');
        p.extend_from_slice(name.as_bytes());
        p.push(0);
        p
    }
}

/// A private key's file, readable by its owner alone where the system has such modes.
fn write_private(path: &std::path::Path, doc: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(doc).and_then(|_| f.sync_all()).map_err(|e| format!("{}: {e}", path.display()))
}

/// RFC 4648 base64 with padding: only for the public key adbd demands in it.
fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                s.push(A[(v >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// A connected device in Android.
pub struct Adb<T: Transport> {
    pub t: T,
    /// What the device said of itself in its CNXN (`device::ro.product.name=…;ro.product.device=…;features=…`).
    pub banner: String,
    next_id: u32,
    /// Stream messages that named no stream of ours, passed over since the caller last took them (`take_passed`), for the log.
    passed: Vec<Message>,
}

/// Android's system properties, as `getprop` lists them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Props(pub Vec<(String, String)>);

impl Props {
    /// `getprop`'s listing, one `[name]: [value]` a line (Android's own text, read for the values it names, never written back).
    pub fn parse(text: &str) -> Props {
        Props(
            text.lines()
                .filter_map(|l| {
                    let l = l.trim_end_matches('\r');
                    let (k, v) = l.strip_prefix('[')?.split_once("]: [")?;
                    Some((k.to_string(), v.strip_suffix(']')?.to_string()))
                })
                .collect(),
        )
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

fn send<T: Transport>(t: &mut T, m: &Message) -> Result<(), Error> {
    t.write(&m.header()).map_err(|e| Error::Pipe(format!("sending a header: {e}")))?;
    if !m.data.is_empty() {
        t.write(&m.data).map_err(|e| Error::Pipe(format!("sending a payload: {e}")))?;
    }
    Ok(())
}

fn recv<T: Transport>(t: &mut T, wait: Duration) -> Result<Message, Error> {
    let h = t.read(HEADER, wait).map_err(|e| Error::Pipe(format!("waiting for the device: {e}")))?;
    let (cmd, arg0, arg1, len) = parse_header(&h)?;
    let mut data = Vec::with_capacity(len);
    while data.len() < len {
        let p = t.read(len - data.len(), WAIT).map_err(|e| Error::Pipe(format!("reading a payload: {e}")))?;
        if p.is_empty() {
            return Err(Error::Garbled("an empty read inside a payload".into()));
        }
        data.extend_from_slice(&p);
    }
    if data.len() != len {
        return Err(Error::Garbled(format!("A#{} payload bytes where A#{len} were due", data.len())));
    }
    Ok(Message { cmd, arg0, arg1, data })
}

impl<T: Transport> Adb<T> {
    /// Connect: CNXN, then the AUTH exchange; `name` is what the device's Allow prompt shows for this computer. When the device does not know the key, `on_prompt` is called once (the person must tap Allow now) and the answer is awaited up to `wait_person`.
    /// No stream is ours until the device's CNXN, so every stream message before it (OKAY, WRTE, CLSE, OPEN) belongs to an earlier host and is passed over unanswered, as adb's own handle_packet does while the transport is not online; `on_passed` sees each one, for the log.
    /// Where they come from: on our CNXN adbd's handle_new_connection takes the link offline and closes every stream the earlier host had open (an adb server killed moments before, its streams still open on the device), and each close goes out as a CLSE ahead of the AUTH or CNXN that answers ours (the owner's run of 2026-12-05, run log 23b16b85361617ec: a CLSE stopped the station).
    /// Our CNXN is not sent again: adbd answers it after the closes, and a second one would only take the link offline anew and restart the exchange.
    pub fn connect(mut t: T, key: &Key, name: &str, wait_person: Duration, mut on_prompt: impl FnMut(), mut on_passed: impl FnMut(&Message)) -> Result<Adb<T>, Error> {
        send(&mut t, &Message::new(A_CNXN, VERSION, MAX_DATA, b"host::\0"))?;
        let (mut signed, mut offered) = (false, false);
        loop {
            let m = recv(&mut t, if offered { wait_person } else { WAIT }).map_err(|e| match e {
                Error::Pipe(_) if offered => Error::NotAllowed,
                e => e,
            })?;
            match (m.cmd, m.arg0) {
                (A_CNXN, _) => {
                    let banner = String::from_utf8_lossy(&m.data).trim_end_matches('\0').to_string();
                    return Ok(Adb { t, banner, next_id: 1, passed: Vec::new() });
                }
                (A_AUTH, AUTH_TOKEN) if !signed => {
                    let sig = key.sign(&m.data).map_err(Error::Garbled)?;
                    send(&mut t, &Message::new(A_AUTH, AUTH_SIGNATURE, 0, &sig))?;
                    signed = true;
                }
                (A_AUTH, AUTH_TOKEN) if !offered => {
                    send(&mut t, &Message::new(A_AUTH, AUTH_RSAPUBLICKEY, 0, &key.auth_payload(name)))?;
                    offered = true;
                    on_prompt();
                }
                // A token after the key was offered: the person said no, or the prompt went away.
                (A_AUTH, AUTH_TOKEN) => return Err(Error::NotAllowed),
                (A_OKAY | A_WRTE | A_CLSE | A_OPEN, _) => on_passed(&m),
                (c, a) => return Err(Error::Garbled(format!("{} ({a}) while connecting", word(c)))),
            }
        }
    }

    /// The stream messages passed over since the last call (each named no stream of ours), for the log.
    pub fn take_passed(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.passed)
    }

    /// The banner's value for `name` (`ro.product.device`, `features`).
    pub fn banner_value(&self, name: &str) -> Option<&str> {
        let rest = self.banner.split_once("::").map(|(_, r)| r)?;
        rest.split(';').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v))
    }

    /// Open `service` (`shell:getprop`), read all it writes until the device closes it.
    pub fn service(&mut self, service: &str) -> Result<Vec<u8>, Error> {
        let local = self.next_id;
        self.next_id += 1;
        let mut name = service.as_bytes().to_vec();
        name.push(0);
        send(&mut self.t, &Message::new(A_OPEN, local, 0, &name))?;
        let mut remote = 0u32;
        let mut out = Vec::new();
        loop {
            let m = recv(&mut self.t, WAIT)?;
            // Only this stream's messages: one for an earlier stream is passed over (2026-12-04, the Pro: after getprop's stream closed, adbd answered our OKAY for its last write with CLSE(0, 1), and the reboot's stream took that for a refusal of its own OPEN).
            // Once the device has named its end, a message from another of its ends is not ours either (adb's handle_packet: "Invalid A_OKAY" when the peer id differs); a WRTE passed over gets no OKAY, as adb sends none for a stream it does not have.
            if m.arg1 != local || (remote != 0 && m.arg0 != remote) {
                if !matches!(m.cmd, A_OKAY | A_WRTE | A_CLSE) {
                    return Err(Error::Garbled(format!("{} inside `{service}`", word(m.cmd))));
                }
                self.passed.push(m);
                continue;
            }
            match m.cmd {
                A_OKAY => remote = m.arg0,
                A_WRTE => {
                    remote = m.arg0;
                    out.extend_from_slice(&m.data);
                    send(&mut self.t, &Message::new(A_OKAY, local, remote, &[]))?;
                }
                // CLSE before OKAY: the OPEN refused (adbd's handle_open_packet: send_close(0, our id)).
                A_CLSE if remote == 0 => return Err(Error::Refused(format!("`{service}`: closed without being opened"))),
                A_CLSE => {
                    send(&mut self.t, &Message::new(A_CLSE, local, remote, &[]))?;
                    return Ok(out);
                }
                c => return Err(Error::Garbled(format!("{} inside `{service}`", word(c)))),
            }
        }
    }

    /// Every system property.
    pub fn getprop(&mut self) -> Result<Props, Error> {
        self.service("shell:getprop").map(|b| Props::parse(&String::from_utf8_lossy(&b)))
    }

    /// Restart into the bootloader, as adb's own client does it (AOSP commandline.cpp: `reboot:` reads nothing and takes a closed stream as done; adbd's reboot_service in daemon/services.cpp sets sys.powerctl and writes only when that fails, "reboot (…) failed"). After the OPEN: the stream closed, the link dropping, or nothing within `REBOOT_WAIT` is the request taken (the bootloader appearing on USB is the proof, the next station's); anything the device writes on the stream is its refusal, kept verbatim. The words say which, for the log.
    pub fn reboot_bootloader(&mut self) -> Result<String, Error> {
        let service = "reboot:bootloader";
        let local = self.next_id;
        self.next_id += 1;
        let mut name = service.as_bytes().to_vec();
        name.push(0);
        send(&mut self.t, &Message::new(A_OPEN, local, 0, &name))?;
        let (mut opened, mut text, mut passed) = (false, Vec::new(), 0u32);
        let refused = |text: &[u8]| Error::Refused(format!("`{service}`: {}", String::from_utf8_lossy(text).trim_end()));
        let how = |what: String, opened: bool, passed: u32| format!("{what}{}{}", if opened { "" } else { " (before it acknowledged the stream)" }, if passed > 0 { format!("; A#{passed} messages of an earlier stream passed over") } else { String::new() });
        loop {
            let m = match recv(&mut self.t, REBOOT_WAIT) {
                Ok(m) => m,
                Err(Error::Pipe(e)) if text.is_empty() => return Ok(how(format!("the link went down or went quiet ({e})"), opened, passed)),
                Err(Error::Pipe(_)) => return Err(refused(&text)),
                Err(e) => return Err(e),
            };
            if m.arg1 != local {
                passed += 1;
                self.passed.push(m);
                continue;
            }
            match m.cmd {
                A_OKAY => opened = true,
                A_WRTE => {
                    opened = true;
                    text.extend_from_slice(&m.data);
                    // The device may already be going down: an acknowledgement that cannot go is no matter.
                    let _ = send(&mut self.t, &Message::new(A_OKAY, local, m.arg0, &[]));
                }
                A_CLSE if !opened => return Err(Error::Refused(format!("`{service}`: closed without being opened"))),
                A_CLSE if text.is_empty() => return Ok(how("the device closed the stream".into(), opened, passed)),
                A_CLSE => return Err(refused(&text)),
                c => return Err(Error::Garbled(format!("{} inside `{service}`", word(c)))),
            }
        }
    }
}

/// How long the reboot's stream is watched after its OPEN for the device's refusal: a device going down closes it or drops off the bus well within this.
pub const REBOOT_WAIT: Duration = Duration::from_secs(1 << 3);

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A device played from a script: each read returns the next chunk; what was sent is kept.
    struct Script {
        answers: VecDeque<Vec<u8>>,
        sent: Vec<Vec<u8>>,
    }

    impl Transport for Script {
        fn write(&mut self, data: &[u8]) -> Result<(), String> {
            self.sent.push(data.to_vec());
            Ok(())
        }
        fn read(&mut self, max: usize, _wait: Duration) -> Result<Vec<u8>, String> {
            let a = self.answers.pop_front().ok_or_else(|| String::from("timed out"))?;
            assert!(a.len() <= max, "the script answered more than was asked for");
            Ok(a)
        }
    }

    fn msg(cmd: u32, a0: u32, a1: u32, data: &[u8]) -> Vec<Vec<u8>> {
        let m = Message::new(cmd, a0, a1, data);
        let mut v = vec![m.header().to_vec()];
        if !data.is_empty() {
            v.push(data.to_vec());
        }
        v
    }

    fn script(msgs: Vec<Vec<Vec<u8>>>) -> Script {
        Script { answers: msgs.into_iter().flatten().collect(), sent: Vec::new() }
    }

    fn key() -> Key {
        // A small fixed key for the tests would not be 2048 bits; one is made once per test run.
        Key::generate().unwrap().0
    }

    #[test]
    fn header_layout() {
        let m = Message::new(A_CNXN, VERSION, MAX_DATA, b"host::\0");
        let h = m.header();
        assert_eq!(&h[0..4], b"CNXN");
        assert_eq!(le32(&h, 4), 0x0100_0001);
        assert_eq!(le32(&h, 8), 1 << 18);
        assert_eq!(le32(&h, 12), 7);
        assert_eq!(le32(&h, 16), b"host::\0".iter().map(|&b| b as u32).sum::<u32>());
        assert_eq!(le32(&h, 20), !A_CNXN);
        assert_eq!(parse_header(&h).unwrap(), (A_CNXN, VERSION, MAX_DATA, 7));
        let mut bad = h;
        bad[20] ^= 1;
        assert!(parse_header(&bad).is_err());
        let mut big = Message::new(A_WRTE, 1, 2, &[]).header();
        big[12..16].copy_from_slice(&(MAX_DATA + 1).to_le_bytes());
        big[20..24].copy_from_slice(&(!A_WRTE).to_le_bytes());
        assert!(parse_header(&big).is_err());
    }

    #[test]
    fn known_key_connects_with_a_signature() {
        let k = key();
        let token = [7u8; 20];
        let banner = b"device::ro.product.name=akita;ro.product.model=Pixel 8a;ro.product.device=akita;features=shell_v2\0";
        let s = script(vec![msg(A_AUTH, AUTH_TOKEN, 0, &token), msg(A_CNXN, VERSION, 4096, banner)]);
        let mut prompted = false;
        let a = Adb::connect(s, &k, "test@host", WAIT_PERSON, || prompted = true, |_| {}).unwrap();
        assert!(!prompted);
        assert_eq!(a.banner_value("ro.product.device"), Some("akita"));
        assert_eq!(a.banner_value("ro.product.model"), Some("Pixel 8a"));
        // CNXN, then AUTH(SIGNATURE) header and payload: the signature verifies as adbd checks it (RSA_verify, NID_sha1, the token as the digest).
        assert_eq!(&a.t.sent[0][0..4], b"CNXN");
        assert_eq!(&a.t.sent[2][0..4], b"AUTH");
        assert_eq!(le32(&a.t.sent[2], 4), AUTH_SIGNATURE);
        let sig = &a.t.sent[3];
        assert_eq!(sig.len(), 256);
        let public = k.key.to_public_key();
        let scheme = Pkcs1v15Sign { hash_len: Some(20), prefix: SHA1_PREFIX.to_vec().into_boxed_slice() };
        public.verify(scheme, &token, sig).unwrap();
    }

    #[test]
    fn unknown_key_is_offered_then_allowed_or_not() {
        let k = key();
        let t = [1u8; 20];
        let s = script(vec![msg(A_AUTH, AUTH_TOKEN, 0, &t), msg(A_AUTH, AUTH_TOKEN, 0, &t), msg(A_CNXN, VERSION, 4096, b"device::ro.product.device=akita\0")]);
        let mut prompted = 0;
        let a = Adb::connect(s, &k, "ferros-flash@pc", WAIT_PERSON, || prompted += 1, |_| {}).unwrap();
        assert_eq!(prompted, 1);
        // The offered key: base64 of the 524-byte Android layout, a space, the name, NUL.
        let offer = &a.t.sent[5];
        assert_eq!(le32(&a.t.sent[4], 4), AUTH_RSAPUBLICKEY);
        assert!(offer.ends_with(b" ferros-flash@pc\0"));
        assert_eq!(offer.iter().position(|&b| b == b' ').unwrap(), 524usize.div_ceil(3) * 4);
        // The person does not tap: the pipe times out while the prompt waits.
        let s = script(vec![msg(A_AUTH, AUTH_TOKEN, 0, &t), msg(A_AUTH, AUTH_TOKEN, 0, &t)]);
        assert_eq!(Adb::connect(s, &k, "x", WAIT_PERSON, || {}, |_| {}).err(), Some(Error::NotAllowed));
        // The person taps Deny: another token comes.
        let s = script(vec![msg(A_AUTH, AUTH_TOKEN, 0, &t), msg(A_AUTH, AUTH_TOKEN, 0, &t), msg(A_AUTH, AUTH_TOKEN, 0, &t)]);
        assert_eq!(Adb::connect(s, &k, "x", WAIT_PERSON, || {}, |_| {}).err(), Some(Error::NotAllowed));
    }

    #[test]
    fn android_pubkey_layout() {
        let k = key();
        let p = k.android_pubkey();
        assert_eq!(p.len(), 524);
        assert_eq!(le32(&p, 0), 64);
        let n = BigUint::from_bytes_le(&p[8..264]);
        assert_eq!(&n, k.key.n());
        // n0inv · n0 = -1 mod 2^32.
        assert_eq!(le32(&p, 4).wrapping_mul(le32(&p, 8)), u32::MAX);
        let rr = BigUint::from_bytes_le(&p[264..520]);
        assert_eq!(rr, (BigUint::from(1u8) << 4096usize) % k.key.n());
        assert_eq!(le32(&p, 520), 65537);
    }

    #[test]
    fn key_document_round_trip() {
        let (k, doc) = Key::generate().unwrap();
        let back = Key::load(&doc).unwrap();
        assert_eq!(back.android_pubkey(), k.android_pubkey());
        let mut bad = doc.clone();
        let at = bad.len() - 3;
        bad[at] ^= 1;
        assert!(Key::load(&bad).is_err());
    }

    #[test]
    fn base64_vectors() {
        // RFC 4648 section 10.
        for (i, o) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(i.as_bytes()), o);
        }
    }

    #[test]
    fn getprop_and_reboot() {
        let text = b"[ro.build.id]: [CP2A.260805.005]\n[ro.product.device]: [akita]\n[ro.boot.flash.locked]: [1]\r\n[sys.oem_unlock_allowed]: [0]\n[weird line\n";
        let s = script(vec![
            msg(A_AUTH, AUTH_TOKEN, 0, &[0; 20]),
            msg(A_CNXN, VERSION, 4096, b"device::\0"),
            msg(A_OKAY, 9, 1, &[]),
            msg(A_WRTE, 9, 1, &text[..40]),
            msg(A_WRTE, 9, 1, &text[40..]),
            msg(A_CLSE, 9, 1, &[]),
            // reboot:bootloader: the device opens the stream, then is gone.
            msg(A_OKAY, 10, 2, &[]),
        ]);
        let mut a = Adb::connect(s, &key(), "x", WAIT_PERSON, || {}, |_| {}).unwrap();
        let p = a.getprop().unwrap();
        assert_eq!(p.get("ro.build.id"), Some("CP2A.260805.005"));
        assert_eq!(p.get("ro.boot.flash.locked"), Some("1"));
        assert_eq!(p.get("sys.oem_unlock_allowed"), Some("0"));
        assert_eq!(p.0.len(), 4);
        assert!(a.reboot_bootloader().unwrap().contains("went down"));
        let sent: Vec<&[u8]> = a.t.sent.iter().map(|v| v.as_slice()).collect();
        assert!(sent.contains(&&b"shell:getprop\0"[..]));
        assert!(sent.contains(&&b"reboot:bootloader\0"[..]));
    }

    fn connected(after: Vec<Vec<Vec<u8>>>) -> Adb<Script> {
        let mut all = vec![msg(A_CNXN, VERSION, 4096, b"device::\0")];
        all.extend(after);
        Adb::connect(script(all), &key(), "x", WAIT_PERSON, || {}, |_| {}).unwrap()
    }

    /// The Pro's run of 2026-12-04: getprop's stream closed, then adbd's CLSE(0, 1) for our acknowledgement of its last write; the reboot's own stream opened and closed. Taken, the stale message passed over.
    #[test]
    fn reboot_after_a_stale_close() {
        let mut a = connected(vec![
            msg(A_OKAY, 9, 1, &[]),
            msg(A_WRTE, 9, 1, b"[ro.product.device]: [husky]\n"),
            msg(A_CLSE, 9, 1, &[]),
            msg(A_CLSE, 0, 1, &[]),
            msg(A_OKAY, 10, 2, &[]),
            msg(A_CLSE, 10, 2, &[]),
        ]);
        assert_eq!(a.getprop().unwrap().get("ro.product.device"), Some("husky"));
        let how = a.reboot_bootloader().unwrap();
        assert!(how.contains("closed the stream") && how.contains("A#1 messages"), "{how}");
    }

    /// adbd's refusal: the reason written on the stream, kept verbatim; and an OPEN refused outright.
    #[test]
    fn reboot_refused() {
        let mut a = connected(vec![msg(A_OKAY, 10, 1, &[]), msg(A_WRTE, 10, 1, b"reboot (reboot,bootloader) failed\n"), msg(A_CLSE, 10, 1, &[])]);
        match a.reboot_bootloader() {
            Err(Error::Refused(t)) => assert!(t.ends_with("reboot (reboot,bootloader) failed"), "{t}"),
            other => panic!("{other:?}"),
        }
        let mut a = connected(vec![msg(A_CLSE, 0, 1, &[])]);
        assert!(matches!(a.reboot_bootloader(), Err(Error::Refused(_))));
        // The reason written, then the link gone: still the refusal.
        let mut a = connected(vec![msg(A_OKAY, 10, 1, &[]), msg(A_WRTE, 10, 1, b"no\n")]);
        assert!(matches!(a.reboot_bootloader(), Err(Error::Refused(_))));
    }

    /// The owner's run of 2026-12-05 (run log 23b16b85361617ec): an adb server killed moments before left a stream open on the device, and adbd closed it with a CLSE ahead of its answer to our CNXN. Passed over unanswered, seen by `on_passed`; then the AUTH and CNXN connect as ever, and getprop runs.
    #[test]
    fn earlier_hosts_streams_while_connecting() {
        let s = script(vec![
            msg(A_CLSE, 2, 1, &[]),
            msg(A_WRTE, 3, 7, b"left over"),
            msg(A_OKAY, 4, 9, &[]),
            msg(A_CLSE, 0, 9, &[]),
            msg(A_AUTH, AUTH_TOKEN, 0, &[0; 20]),
            msg(A_CLSE, 5, 2, &[]),
            msg(A_CNXN, VERSION, 4096, b"device::ro.product.device=husky\0"),
            msg(A_OKAY, 9, 1, &[]),
            msg(A_WRTE, 9, 1, b"[ro.product.device]: [husky]\n"),
            msg(A_CLSE, 9, 1, &[]),
        ]);
        let mut seen = Vec::new();
        let mut a = Adb::connect(s, &key(), "x", WAIT_PERSON, || {}, |m| seen.push((m.cmd, m.arg0, m.arg1))).unwrap();
        assert_eq!(seen, vec![(A_CLSE, 2, 1), (A_WRTE, 3, 7), (A_OKAY, 4, 9), (A_CLSE, 0, 9), (A_CLSE, 5, 2)]);
        // Sent: CNXN and AUTH(SIGNATURE), each a header and a payload; nothing for the passed-over messages (no OKAY for the stray WRTE, no CLSE back).
        assert_eq!(a.t.sent.len(), 4);
        assert_eq!(&a.t.sent[0][0..4], b"CNXN");
        assert_eq!(&a.t.sent[2][0..4], b"AUTH");
        assert_eq!(a.banner_value("ro.product.device"), Some("husky"));
        assert_eq!(a.getprop().unwrap().get("ro.product.device"), Some("husky"));
        assert!(a.take_passed().is_empty());
    }

    /// A word ADB does not have still stops the connect, named in hex and in letters.
    #[test]
    fn a_word_adb_does_not_have_stops() {
        let s = script(vec![msg(u32::from_le_bytes(*b"WHAT"), 2, 0, &[])]);
        match Adb::connect(s, &key(), "x", WAIT_PERSON, || {}, |_| panic!("passed over")) {
            Err(Error::Garbled(t)) => assert_eq!(t, "G#54414857 `WHAT` (2) while connecting"),
            other => panic!("{:?}", other.err()),
        }
        assert_eq!(word(A_CLSE), "G#45534C43 `CLSE`");
        assert_eq!(word(1), "G#00000001");
    }

    /// Inside a stream: a message from another of the device's ends is passed over, kept for the log, and a stray WRTE gets no OKAY.
    #[test]
    fn a_stray_inside_a_stream() {
        let mut a = connected(vec![
            msg(A_OKAY, 9, 1, &[]),
            msg(A_WRTE, 8, 1, b"not ours\n"),
            msg(A_WRTE, 9, 1, b"[ro.product.device]: [akita]\n"),
            msg(A_CLSE, 9, 1, &[]),
        ]);
        let p = a.getprop().unwrap();
        assert_eq!(p.0.len(), 1);
        let passed = a.take_passed();
        assert_eq!(passed.len(), 1);
        assert_eq!((passed[0].cmd, passed[0].arg0), (A_WRTE, 8));
        // OPEN, OKAY for the one write, CLSE: no OKAY to end 8.
        let okays: Vec<u32> = a.t.sent.iter().filter(|h| h.len() == HEADER && &h[0..4] == b"OKAY").map(|h| le32(h, 8)).collect();
        assert_eq!(okays, vec![9]);
    }

    #[test]
    fn a_refused_service() {
        let s = script(vec![msg(A_CNXN, VERSION, 4096, b"device::\0"), msg(A_CLSE, 0, 1, &[])]);
        let mut a = Adb::connect(s, &key(), "x", WAIT_PERSON, || {}, |_| {}).unwrap();
        assert!(matches!(a.service("shell:nothing"), Err(Error::Refused(_))));
    }
}
