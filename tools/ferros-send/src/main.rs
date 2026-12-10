//! `ferros send <kist.capsule.vsf>`: stow a kist on a ferros device over USB (docs/KISTS.md "Stowing"; owner, 2026-11-11: "how do we install kists over USB? Can we make a standard method so the end user doesn't have to get them from the [catalog]", "Just seems to me that we should just make a proper checked path and start using it", and "the proper term for installing a kist is stow").
//!
//! The device does the checking, as it checks a kist from the directory: every egg of its signature against its developer's keys and the person's trust in them, then the kernel's gate, the sandbox checker and the seal. Nothing is stowed until the person says Stow on the device's screen, or, on a device in developer mode, until every check has passed (below). This tool carries the capsule in, offers it, follows the device's checks, and lets the USB link go once the offer waits on the person. It holds no development command (the capability it uses, `ferros.kist.offer`, is one a production build answers too).
//!
//! **It never holds the link while the person decides** (owner, 2026-11-12: a stow left waiting on the Pro while the owner was in Mahere held the device's USB interface, and every other host tool was shut out). The claim on the interface is exclusive, and nothing the device does when the person answers reaches a host that holds no claim, so the only waits with no claim and no timer are the person's own: `ferros send` ends at "waiting on the person" (exit 3) with the link released, and `ferros sent <capsule>` asks the device once, at once, how that offer stands (the device keeps an offer's end until another offer replaces it). Meanwhile the device's Deck button is red (docs/NOTIFY.md "System questions"), and one tap on it opens the offer. A `ferros send` of a capsule the device is still asking about carries nothing again: it says so.
//!
//! **Developer mode** (docs/KISTS.md "Stowing", auto-stow; owner, 2026-11-17: "Should be a way to auto-stow in developer mode, just sayin'"): a device in developer mode (a development build, or Developer made a page on a release build) stows an offer that passes every check without the tap. The device decides; this tool asks for nothing. It then never says "waiting on the person": it follows the offer to its end and says "stowed automatically (developer mode)" (the state's `offer::AUTO` flag), exit 0 as any stow; `ferros sent` says the same of that offer afterwards. The exit code alone does not tell a tap from developer mode; the line does.
//!
//! **A signed offer** (docs/KISTS.md "A signed offer", ferros_kist::host; owner, 2026-12-09: "get that tap to stow thing gone so you can do it without me. Ideally proper thru photon transport"): `ferros admit <name>` asks the device's person to admit this computer, by its own Ed25519 key (the file ferros-bridge keeps for the fleet session, made here if this computer has none), and the person approves it on the attest screen against the number both show. From then `ferros send` signs the offer over a challenge the device gives that key, and the device stows it with no tap when it is an update of a kist already stowed, not older than it, with every check it always ran; anything else signed is refused, never put to the person.
//! A computer with a key the device has not admitted is told so and sends nothing: this tool never falls back to an unsigned offer by itself. `ferros send --unsigned` is the offer with no signature, for the person's tap, and it is what a computer with no key file always sends.
//!
//! The device: the first ferros device on USB (VID G#1209, PID G#4665), the one on bus `FERROS_BUS` (lsusb's number), or the one in socket `FERROS_PORT` (sysfs's `1-2.4`) when several are plugged in. Exit 0 stowed, 1 refused or failed, 2 cancelled, 3 waiting on the person (the link let go). `admit`: 0 admitted already, 3 asked and waiting on the person, 1 refused.
//!
//! The wire (docs/USB.md "Offering a kist", ferros_cable `caps::OFFER`, ferros_kist::offer): parts of 4 MiB (Write), the offer (Exec), then the offer's state read and held by the device until it changes (Read), each answer printed as it comes, until it asks the person or ends. A signed offer reads the challenge first (`caps::HOST` Read [this computer's key]) and puts its `host_offer` document after the length in the Exec; an admit is `caps::HOST` Exec [a `host_admit` document].

use ferros_kist::offer;
use ferros_kist::tatau::{Base, Fmt, Style};
use ferros_link::{pt, usb::UsbLink};
use ferros_cable::command::caps::{HOST, OFFER};
use ferros_cable::Op;
use std::io::Write;
use std::process::exit;

fn usage() -> ! {
    eprintln!("Usage: ferros send [--unsigned] <kist.capsule.vsf>");
    eprintln!("       ferros sent <kist.capsule.vsf>");
    eprintln!("       ferros admit <this computer's name>");
    eprintln!();
    eprintln!("send: offers a kist to the ferros device on USB and lets the link go once it waits on the person, who stows or cancels it on the device's screen (its Deck button turns red: a tap opens it).");
    eprintln!("sent: how that offer stands now: stowed, refused, cancelled, or still waiting.");
    eprintln!("A device in developer mode stows an offer that passes every check without the tap: send then ends at \"stowed automatically (developer mode)\", exit 0.");
    eprintln!("admit: asks the device's person to admit this computer. The device shows this computer's number on its approve screen; approve it there only if it is the number printed here. Exit 0 admitted already, 3 asked and waiting on the person, 1 refused.");
    eprintln!("Once admitted, send signs the offer with this computer's key ($FERROS_BRIDGE_KEY, else {KEY_DEFAULT}; made at the first admit): an update of a kist already stowed, not older than it, is stowed with no tap, and anything else signed is refused, never put to the person.");
    eprintln!("A computer with a key the device has not admitted is told so and nothing is sent; send --unsigned offers with no signature, for the person's tap, as a computer with no key always does.");
    eprintln!("Exit 0 stowed, 1 refused or failed, 2 cancelled, 3 waiting on the person.");
    eprintln!("FERROS_BUS=<bus number> or FERROS_PORT=<bus>-<port path> picks the device when more than one is plugged in.");
    exit(1);
}

/// The exit codes.
const STOWED: i32 = 0;
const FAILED: i32 = 1;
const CANCELLED: i32 = 2;
const WAITING: i32 = 3;

/// The offer of `address`'s state on the device: [state, why, flags]. The device answers at once when its state is not `seen`, else holds the answer until it changes or its lease (`offer::HOLD_SECONDS`) ends. `u8::MAX` is no state, answered at once.
async fn state(link: &UsbLink, address: &[u8; 32], seen: u8) -> [u8; 3] {
    let mut p = Vec::with_capacity(33);
    p.extend_from_slice(address);
    p.push(seen);
    let r = pt::call(link, &pt::command(OFFER, Op::Read, &p)).await.unwrap_or_else(|e| {
        eprintln!("the link failed: {e}");
        exit(FAILED);
    });
    match r[..] {
        [s, w, f, ..] => [s, w, f],
        _ => {
            eprintln!("the device's answer does not read ({} bytes)", r.len());
            exit(FAILED);
        }
    }
}

/// A state said, and the exit code it ends with (None: not ended, the device still working on it).
fn tell(state: u8, why: u8, flags: u8) -> Option<i32> {
    match state {
        offer::OFFERED => say("waiting for the device's stower to take it"),
        offer::CHECKING => say("the device is checking it: its signature, then its code"),
        offer::ASKING => {
            if flags & offer::NATIVE != 0 {
                say("unchecked code, development build only");
            }
            say("waiting for the person to say Stow or Cancel on the device: its Deck button is red, and a tap on it opens the offer");
            say("the USB link is free meanwhile; `ferros sent <capsule>` says how it ended");
            return Some(WAITING);
        }
        offer::STOWED => {
            // The device in developer mode stowed it without the person's tap, every check passed (`offer::AUTO`; docs/KISTS.md "Stowing", auto-stow): the same exit, the line says how.
            // Or it took this computer's signed offer (`offer::HOST`; docs/KISTS.md "A signed offer"): an update of a kist already stowed, every check passed, no tap.
            say(if flags & offer::HOST != 0 {
                "stowed with no tap: the offer was signed by this computer, which the device's person admitted, and every check passed"
            } else if flags & offer::AUTO != 0 {
                "stowed automatically (developer mode): every check passed, no tap asked"
            } else {
                "stowed"
            });
            return Some(STOWED);
        }
        offer::REFUSED => {
            say(&format!("refused: {}", offer::words(why)));
            return Some(FAILED);
        }
        offer::CANCELLED => {
            say("cancelled");
            return Some(CANCELLED);
        }
        offer::GONE => {
            say("refused: the device has no such offer (another replaced it, the device restarted, or the person left)");
            return Some(FAILED);
        }
        _ => {
            say(&format!("refused: the device answered a state this tool does not know ({state})"));
            return Some(FAILED);
        }
    }
    None
}

/// The offer followed from state `seen` until it asks the person or ends: each state said as the device tells it (it holds each read until the state changes, so nothing here waits on a timer of its own). The exit code.
async fn follow(link: &UsbLink, address: &[u8; 32], mut seen: u8) -> i32 {
    loop {
        let [s, why, flags] = state(link, address, seen).await;
        if s != seen {
            seen = s;
            if let Some(code) = tell(s, why, flags) {
                return code;
            }
        }
    }
}

/// Numbers as a terminal reads them: decimal, words for units.
fn fmt() -> Fmt {
    Fmt::new(Base::Arabic, Style::Words)
}

fn size(bytes: u64) -> String {
    let mut s = String::new();
    let _ = ferros_kist::tatau::size_bits(&mut s, fmt(), bytes << 3, 1);
    s
}

/// A line said and flushed at once, whatever stdout is (a pipe, a file, a terminal): a person or a script watching it sees each stage as it happens.
fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// A command's plain answer: Ok for [0], else the device's words after its status.
fn plain(r: &[u8]) -> Result<(), String> {
    match r.split_first() {
        Some((0, _)) => Ok(()),
        // A part the device's vault did not keep comes back as its status alone (2026-11-12, Photon on the 8a: "not sent: " and nothing after it).
        Some((s, [])) => Err(format!("the device answered status A#{s} and no words (`ferros-bridge diag log` says which step)")),
        Some((_, words)) => Err(String::from_utf8_lossy(words).into_owned()),
        None => Err("the device gave no answer".into()),
    }
}

/// Where this computer's key lives unless $FERROS_BRIDGE_KEY says otherwise: the one ferros-bridge keeps for the fleet session (tools/ferros-bridge session.rs `KEY_DEFAULT`), the same file, so a computer has one key (the owner's rule: every secret in the keys directory, never in a repository).
const KEY_DEFAULT: &str = "/mnt/Harbor/Code/keys/bridge/device.key.vsf";
/// The key document's label, as ferros-bridge writes it (`KEY_LABEL`): a file under another label is another key and is refused.
const KEY_LABEL: &str = "FERROS_BRIDGE_DEVICE";

/// Where the key is: $FERROS_BRIDGE_KEY, else the default.
fn key_path() -> String {
    std::env::var("FERROS_BRIDGE_KEY").unwrap_or_else(|_| KEY_DEFAULT.to_string())
}

/// Bytes overwritten in a way the compiler keeps.
fn wipe(b: &mut [u8]) {
    for x in b.iter_mut() {
        // SAFETY: `x` is a live, exclusively borrowed byte; the volatile write keeps the overwrite from being removed as a dead store.
        unsafe { core::ptr::write_volatile(x, 0) };
    }
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
}

/// This computer's key: the Ed25519 seed (the key document's 32 bytes, the same half ferros-bridge signs with) and the public key the device admits. The seed is wiped when it is dropped.
struct Key {
    seed: [u8; 32],
    public: [u8; 32],
}

impl Drop for Key {
    fn drop(&mut self) {
        wipe(&mut self.seed);
    }
}

impl Key {
    fn of(seed: [u8; 32]) -> Self {
        let public = ed25519_dalek::SigningKey::from_bytes(&seed).verifying_key().to_bytes();
        Key { seed, public }
    }

    /// The key's number in the words the device's attest screen and Fleet page show (ahau_core::approve::host_words): the person compares the two before approving.
    fn number(&self) -> String {
        let mut s = String::new();
        let _ = ahau_core::approve::host_words(ahau_core::approve::host_arg(&self.public), &mut s);
        s
    }

    /// A document of ferros_kist::host signed with this key (vsf's Ed25519 signer over the whole file, its provenance hash filled first).
    fn sign(&self, unsigned: Vec<u8>) -> Result<Vec<u8>, String> {
        vsf::verification::sign_file(unsigned, &self.seed)
    }
}

/// The key from its document at `path`, or None when there is no file. The file's bytes are wiped once the seed is read.
fn key_read(path: &str) -> Result<Option<Key>, String> {
    let mut doc = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{path}: {e}")),
    };
    let read = ferros_kist::secret::read(&doc);
    wipe(&mut doc);
    let (label, mut seed) = read.map_err(|e| format!("{path}: {e}"))?;
    if label != KEY_LABEL {
        wipe(&mut seed);
        return Err(format!("{path}: a key labelled {label}, not this computer's key ({KEY_LABEL})"));
    }
    let key = Key::of(seed);
    wipe(&mut seed);
    Ok(Some(key))
}

/// A new key for this computer at `path`, written once, owner-only, never over a file that exists: what ferros-bridge's `make_device_key` writes, byte for byte in form (ferros_kist::secret::document under `KEY_LABEL`, the seed from the OS's random source).
fn key_make(path: &str) -> Result<Key, String> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    // The modes: the directory and the file are their owner's alone (7 << 6 is read, write and enter for the owner; 6 << 6 is read and write).
    if let Some(dir) = std::path::Path::new(path).parent() {
        std::fs::DirBuilder::new().recursive(true).mode(7 << 6).create(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut seed: [u8; 32] = rand::random();
    let doc = ferros_kist::secret::document(KEY_LABEL, &seed, vsf::eagle_time_oscillations());
    let key = Key::of(seed);
    wipe(&mut seed);
    let mut doc = doc?;
    let written = std::fs::OpenOptions::new().write(true).create_new(true).mode(6 << 6).open(path).and_then(|mut f| f.write_all(&doc).and_then(|_| f.sync_all()));
    wipe(&mut doc);
    written.map_err(|e| format!("{path}: {e}"))?;
    Ok(key)
}

/// The signed `host_admit` document: this computer's name under its own key (ferros_kist::host; the device checks the signature, then asks its person).
fn admit_document(key: &Key, name: &str) -> Result<Vec<u8>, String> {
    key.sign(ferros_kist::host::admit_unsigned(&key.public, name, vsf::eagle_time_oscillations())?)
}

/// The signed `host_offer` document for the capsule at `address` of `len` bytes, over the challenge the device gave this key.
fn offer_document(key: &Key, address: &[u8; 32], len: u64, challenge: &[u8; 32]) -> Result<Vec<u8>, String> {
    key.sign(ferros_kist::host::offer_unsigned(&key.public, address, len, challenge, vsf::eagle_time_oscillations())?)
}

/// `ferros admit <name>`: ask the device's person to admit this computer. The exit code: 0 admitted already, 3 asked and waiting on the person (the link let go), 1 refused or failed.
/// The key is made here when this computer has none, and only once the device is on the link, so a run with no device writes nothing.
async fn admit(name: &str) -> i32 {
    if !ferros_kist::host::name_ok(name) {
        eprintln!("not asked: {}", ferros_kist::host::Refused::Name.words());
        return FAILED;
    }
    let link = UsbLink::open().await.unwrap_or_else(|e| {
        eprintln!("{e}");
        exit(FAILED);
    });
    let path = key_path();
    let key = match key_read(&path) {
        Ok(Some(key)) => key,
        Ok(None) => match key_make(&path) {
            Ok(key) => {
                say(&format!("a new key for this computer is written to {path} (yours alone to read; it is this computer, keep it)"));
                key
            }
            Err(e) => {
                eprintln!("no key made: {e}");
                return FAILED;
            }
        },
        Err(e) => {
            eprintln!("{e}");
            return FAILED;
        }
    };
    let doc = match admit_document(&key, name) {
        Ok(doc) => doc,
        Err(e) => {
            eprintln!("not asked: {e}");
            return FAILED;
        }
    };
    say(&format!("this computer is \"{name}\", its number {}", key.number()));
    let r = pt::call(&link, &pt::command(HOST, Op::Exec, &doc)).await.unwrap_or_else(|e| {
        eprintln!("the link failed: {e}");
        exit(FAILED);
    });
    drop(link);
    match r[..] {
        [0, 0, ref words @ ..] => {
            say(&String::from_utf8_lossy(words));
            say("the USB link is free meanwhile; `ferros admit` again says whether it is admitted");
            WAITING
        }
        [0, 1, ref words @ ..] => {
            say(&String::from_utf8_lossy(words));
            say("`ferros send <capsule>` from this computer is signed, and an update of a kist already stowed needs no tap");
            STOWED
        }
        _ => {
            eprintln!("not asked: {}", plain(&r).err().unwrap_or_else(|| "the device's answer does not read".into()));
            FAILED
        }
    }
}

/// The device's challenge for a signed offer by `key`: 32 of its own random bytes, given only to a key its person admitted. Err is the device's own words for why not.
async fn challenge(link: &UsbLink, key: &Key) -> Result<[u8; 32], String> {
    let r = pt::call(link, &pt::command(HOST, Op::Read, &key.public)).await.unwrap_or_else(|e| {
        eprintln!("the link failed: {e}");
        exit(FAILED);
    });
    plain(&r)?;
    // The answer is the device's: a challenge is exactly 32 bytes after the status, and anything else is refused here.
    <[u8; 32]>::try_from(&r[1..]).map_err(|_| format!("the device's challenge does not read ({} bytes)", r.len()))
}

/// The capsule's Write parts, in order, each with the offset it starts at: [address 32][offset u64 LE][more u8][bytes], `more` 0 on the last alone (the device offers nothing it has not had whole).
fn parts(address: &[u8; 32], capsule: &[u8]) -> Vec<(u64, Vec<u8>)> {
    let n = capsule.len().div_ceil(offer::PART);
    capsule
        .chunks(offer::PART)
        .enumerate()
        .map(|(k, part)| {
            let at = (k * offer::PART) as u64;
            let mut p = Vec::with_capacity(41 + part.len());
            p.extend_from_slice(address);
            p.extend_from_slice(&at.to_le_bytes());
            p.push((k + 1 < n) as u8);
            p.extend_from_slice(part);
            (at, p)
        })
        .collect()
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let words: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
    // `unsigned`: the person asked for an offer with no signature, whatever key this computer has (`send --unsigned`).
    let (sent, unsigned, path) = match words[..] {
        ["send", p] if p != "--unsigned" => (false, false, p.to_string()),
        ["send", "--unsigned", p] | ["send", p, "--unsigned"] => (false, true, p.to_string()),
        ["sent", p] => (true, false, p.to_string()),
        ["admit", name] => exit(admit(name).await),
        _ => usage(),
    };
    let capsule = std::fs::read(&path).unwrap_or_else(|e| {
        eprintln!("{path}: {e}");
        exit(FAILED);
    });
    // What it says it is, read from its own first bytes before anything is sent (the device checks it all again, and more).
    let decl = ferros_kist::declaration(&capsule).unwrap_or_else(|e| {
        eprintln!("{path}: not a kist ({e})");
        exit(FAILED);
    });
    let mut what = decl.name.clone();
    if let Ok(Some(v)) = ferros_kist::version_of(&capsule) {
        what.push(' ');
        let _ = ferros_kist::write_version(&mut what, fmt(), &v.0);
    }
    let address = *blake3::hash(&capsule).as_bytes();
    let len = capsule.len() as u64;
    let link = UsbLink::open().await.unwrap_or_else(|e| {
        eprintln!("{e}");
        exit(FAILED);
    });

    // How the device has this capsule's offer now, answered at once: `sent` says it and ends; `send` carries nothing again for an offer the device still has under way.
    let [s, why, flags] = state(&link, &address, u8::MAX).await;
    if sent {
        say(&format!("{what}: the device's offer of it is {}", offer::state_name(s)));
        let code = tell(s, why, flags).unwrap_or(WAITING);
        drop(link);
        exit(code);
    }
    if !offer::finished(s) {
        say(&format!("{what} is offered already ({}): nothing is carried again", offer::state_name(s)));
        let code = match tell(s, why, flags) {
            Some(code) => code,
            None => follow(&link, &address, s).await,
        };
        drop(link);
        exit(code);
    }
    // A signed offer (docs/KISTS.md "A signed offer"): with a key on this computer and no `--unsigned`, the offer is signed or it is not made.
    // The device's challenge is asked for before a byte of the capsule is carried, so a computer the device has not admitted hears so at once.
    // It never falls back to an unsigned offer by itself: that would put to the person what the sender meant to be stowed or refused.
    // With no key file this computer never asked to be admitted, and the offer goes exactly as it always has.
    let key_at = key_path();
    let key = if unsigned {
        None
    } else {
        key_read(&key_at).unwrap_or_else(|e| {
            eprintln!("not signed: {e}");
            eprintln!("(`ferros send --unsigned <capsule>` offers it with no signature, for the person's tap)");
            exit(FAILED);
        })
    };
    let signing = match &key {
        None => None,
        Some(key) => match challenge(&link, key).await {
            Ok(c) => Some((key, c)),
            Err(why) => {
                eprintln!("not signed, and nothing sent: {why}");
                eprintln!("(this computer's key is {key_at}, its number {}; `ferros admit <name>` asks the device's person to admit it, and `ferros send --unsigned <capsule>` offers the kist with no signature, for the person's tap)", key.number());
                exit(FAILED);
            }
        },
    };
    say(&format!("offering {what} ({}) to the device{}", size(len), if signing.is_some() { ", signed by this computer" } else { "" }));

    // The parts, in order, each kept by the device before the next goes; each said as the device keeps it (a part is a few seconds: the device writes it to its vault before it answers).
    let ps = parts(&address, &capsule);
    let n = ps.len();
    for (k, (at, p)) in ps.into_iter().enumerate() {
        let part_len = p.len() as u64 - 41;
        let r = pt::call_held(&link, &pt::command(OFFER, Op::Write, &p)).await.unwrap_or_else(|e| {
            eprintln!("the link failed: {e}");
            exit(FAILED);
        });
        if let Err(w) = plain(&r) {
            eprintln!("not sent: {w}");
            if r.first() == Some(&2) {
                eprintln!("(another kist waits on the person: the device's Deck button is red, and a tap on it opens that offer; Stow or Cancel it there first)");
            }
            exit(FAILED);
        }
        say(&format!("  part {} of {n} kept: {} of {}", k + 1, size(at + part_len), size(len)));
    }

    let mut p = Vec::with_capacity(40);
    p.extend_from_slice(&address);
    p.extend_from_slice(&len.to_le_bytes());
    // Signed: the `host_offer` document after the length, over this capsule, its length and the challenge. Unsigned: nothing after the length, as ever.
    if let Some((key, challenge)) = &signing {
        let doc = offer_document(key, &address, len, challenge).unwrap_or_else(|e| {
            eprintln!("not signed: {e}");
            exit(FAILED);
        });
        p.extend_from_slice(&doc);
    }
    let r = pt::call(&link, &pt::command(OFFER, Op::Exec, &p)).await.unwrap_or_else(|e| {
        eprintln!("the link failed: {e}");
        exit(FAILED);
    });
    if let Err(w) = plain(&r) {
        eprintln!("not offered: {w}");
        // Status 5 is the device refusing the signature itself: nothing was offered, signed or not.
        if r.first() == Some(&5) {
            eprintln!("(the device refused the signed offer and offered nothing; `ferros send` again asks it for a fresh challenge)");
        }
        exit(FAILED);
    }
    say("offered");

    // Followed while the device works on it (its stower taking it, its checks), then the link let go as soon as it asks the person, or ends.
    let code = follow(&link, &address, u8::MAX).await;
    drop(link);
    exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each part is read by the kernel as [address 32][offset u64 LE][more u8][bytes] (service.rs, the `ferros.kist.offer` Write): the offsets run on without a gap, and only the last says no more.
    #[test]
    fn parts_frame_as_the_kernel_reads_them() {
        let address = [7u8; 32];
        for len in [1, offer::PART - 1, offer::PART, offer::PART + 1, 3 * offer::PART] {
            let capsule: Vec<u8> = (0..len).map(|i| i as u8).collect();
            let ps = parts(&address, &capsule);
            assert_eq!(ps.len(), len.div_ceil(offer::PART), "{len}");
            let mut next = 0u64;
            let mut whole = Vec::new();
            for (k, (at, p)) in ps.iter().enumerate() {
                assert_eq!(&p[..32], &address);
                assert_eq!(u64::from_le_bytes(p[32..40].try_into().unwrap()), *at);
                assert_eq!(*at, next);
                assert_eq!(p[40], (k + 1 < ps.len()) as u8);
                assert!(p.len() > 41 && p.len() - 41 <= offer::PART);
                next += (p.len() - 41) as u64;
                whole.extend_from_slice(&p[41..]);
            }
            assert_eq!(whole, capsule);
        }
    }

    #[test]
    fn plain_answers() {
        assert_eq!(plain(&[0]), Ok(()));
        assert_eq!(plain(&[1, b'n', b'o']), Err("no".into()));
        assert!(plain(&[4]).is_err_and(|w| w.contains("A#4")));
        assert!(plain(&[]).is_err());
    }

    /// Every state the device answers either ends the wait or is one this tool says, and every reason has words.
    #[test]
    fn states_and_reasons() {
        for s in [offer::STOWED, offer::REFUSED, offer::CANCELLED, offer::GONE] {
            assert!(offer::finished(s));
        }
        for s in [offer::OFFERED, offer::CHECKING, offer::ASKING] {
            assert!(!offer::finished(s));
        }
        // The link is let go at the person's question: asking ends this tool's part (waiting), the device's own work does not.
        assert_eq!(tell(offer::ASKING, 0, 0), Some(WAITING));
        assert_eq!(tell(offer::OFFERED, 0, 0), None);
        assert_eq!(tell(offer::CHECKING, 0, 0), None);
        assert_eq!(tell(offer::STOWED, 0, 0), Some(STOWED));
        // Auto-stow (developer mode) ends as a stow does: exit 0, only the line differs.
        assert_eq!(tell(offer::STOWED, 0, offer::AUTO | offer::NATIVE), Some(STOWED));
        // A signed offer stowed with no tap ends as a stow does too.
        assert_eq!(tell(offer::STOWED, 0, offer::HOST), Some(STOWED));
        assert_eq!(tell(offer::REFUSED, offer::why::NEEDS_PERSON, offer::HOST), Some(FAILED));
        assert_eq!(tell(offer::CANCELLED, 0, 0), Some(CANCELLED));
        assert_eq!(tell(offer::REFUSED, 1, 0), Some(FAILED));
        assert_eq!(tell(offer::GONE, 0, 0), Some(FAILED));
        for w in 1..=offer::why::NOT_ADMITTED {
            assert_ne!(offer::words(w), "something went wrong", "reason {w}");
            assert!(!offer::words(w).contains('\u{2014}'));
        }
    }

    /// A key made in memory, never a file: the tests' computer.
    fn test_key(byte: u8) -> Key {
        Key::of([byte; 32])
    }

    /// The admit this tool signs is one the device's check takes (ferros_kist::host::admit_check, the kernel's own), and it reads back this computer's key and name.
    #[test]
    fn the_admit_this_tool_signs_is_taken() {
        let key = test_key(3);
        let doc = admit_document(&key, "the bench").unwrap();
        assert!(doc.len() <= ferros_kist::host::DOC_MAX);
        assert_eq!(ferros_kist::host::admit_check(&doc), Ok((key.public, "the bench".to_string())));
        // A name the device would refuse is refused here before anything is signed.
        assert!(admit_document(&key, "two\nlines").is_err());
        assert!(admit_document(&key, "").is_err());
    }

    /// The offer this tool signs is one the device's check takes, once, for an admitted key over the device's own challenge; by another key, or over another capsule, it is refused.
    #[test]
    fn the_offer_this_tool_signs_is_taken_once() {
        use ferros_kist::host::{offer_check, Challenge, Host, Refused};
        let key = test_key(5);
        let admitted = [Host { key: key.public, name: "the bench".to_string(), admitted: 1 }];
        let (capsule, len) = ([9u8; 32], 1u64 << 20);
        let mut challenge = Challenge::new();
        let c = [7u8; 32];
        challenge.issue(c);
        let doc = offer_document(&key, &capsule, len, &c).unwrap();
        assert!(doc.len() <= ferros_kist::host::DOC_MAX);
        assert_eq!(offer_check(&doc, &admitted, &mut challenge, &capsule, len), Ok(0));
        // The same document again: its challenge is spent.
        assert_eq!(offer_check(&doc, &admitted, &mut challenge, &capsule, len), Err(Refused::NoChallenge));
        // A key the device never admitted.
        challenge.issue(c);
        let other = offer_document(&test_key(6), &capsule, len, &c).unwrap();
        assert_eq!(offer_check(&other, &admitted, &mut challenge, &capsule, len), Err(Refused::UnknownKey));
        // Another capsule than the one carried.
        challenge.issue(c);
        let doc = offer_document(&key, &capsule, len, &c).unwrap();
        assert_eq!(offer_check(&doc, &admitted, &mut challenge, &[8u8; 32], len), Err(Refused::Capsule));
    }

    /// The number this tool prints is the one the device shows for the same key (ahau_core::approve::host_words of the key's first seven bytes).
    #[test]
    fn the_number_is_the_devices() {
        let key = test_key(3);
        let n = key.number();
        assert!(n.starts_with("G#"));
        let digits: String = n[2..].chars().filter(|c| *c != ' ').collect();
        let first: String = key.public[..7].iter().map(|b| format!("{b:02X}")).collect();
        assert_eq!(digits, first);
    }

    /// A key is written once, its owner's alone, in the form ferros-bridge reads, and read back as the same key; a second make never writes over it, and a file under another label is refused.
    #[test]
    fn a_key_is_made_once_and_read_back() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ferros-send-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("bridge").join("device.key.vsf");
        let path = path.to_str().unwrap();
        assert!(key_read(path).unwrap().is_none());
        let made = key_make(path).unwrap();
        assert_eq!(std::fs::metadata(path).unwrap().permissions().mode() & ((1 << 9) - 1), 6 << 6);
        let read = key_read(path).unwrap().unwrap();
        assert_eq!(read.public, made.public);
        assert_eq!(read.seed, made.seed);
        let (label, seed) = ferros_kist::secret::read(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!((label.as_str(), seed), (KEY_LABEL, made.seed));
        assert!(key_make(path).is_err());
        assert_eq!(key_read(path).unwrap().unwrap().public, made.public);
        let other = dir.join("other.key.vsf");
        std::fs::write(&other, ferros_kist::secret::document("ANOTHER_KEY", &[1; 32], 0).unwrap()).unwrap();
        assert!(key_read(other.to_str().unwrap()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
