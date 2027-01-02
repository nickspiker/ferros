//! `kernel`: a kernel update as a vault write (docs/ONE-VAULT.md decision 9, "A kernel update is a vault write, as built"; development builds).
//!
//! - `kernel <kernel.elf> --key <secret .key.vsf>`: the ELF flattened as `ferros-mkimg sign-kernel` flattens it, signed here with the key at the path, sent and installed.
//! - `kernel <kernel.signed> --pub <public key>` (or `--key`): a package `ferros-mkimg sign-kernel` made, its own signature sent with the public key it is checked under.
//! - `kernel status`: the kernels the device's vault places, and where its running kernel stands. On a development build the first answer is also the proof the running kernel waits for before it is marked proven.
//!
//! - `reload <kernel.elf | kernel.signed> [--key <secret .key.vsf>] [--pub <public key>]`: the three above and the restart between them, in one (docs/ONE-VAULT.md "A restart is a jump to the seed, as built"): ask the device whether a restart is a jump to the seed onto its one vault, send, store, restart, wait for the device, ask which kernel runs, `kernel status`; each step's time said.
//!
//! The image goes by RELOAD's Write, which stages it and holds it to its hash; the Exec that follows carries [signature 64][signer 32] and jumps nowhere: the seed starts the kernel at the next start.
//! The key is read at the path given, by ferros_kist::secret (the one reader), used for the one signature and wiped; it is never printed and never copied.

use crate::{build_cmd, pt_recv, pt_send, usb};
use ferros_cable::command::caps;
use ferros_seedcore::{message, signed, KERNEL_LABEL};

fn fail(words: String) -> ! {
    eprintln!("{words}");
    std::process::exit(1);
}

/// The trailer of `ferros-mkimg sign-kernel`'s package after the flat image: its length (four bytes, low byte first), its BLAKE3, the signature and the eight letters FERROSIG.
const TRAILER: usize = 4 + 32 + 64 + 8;

/// A `sign-kernel` package's flat image and signature; None where the file is not one (an ELF, then).
fn package(file: &[u8]) -> Option<Result<(&[u8], [u8; 64]), String>> {
    // WHY: the file is whatever the caller named. PROOF: one no longer than the trailer has no image before it, and the subtraction below would wrap.
    if file.len() <= TRAILER || &file[file.len() - 8..] != b"FERROSIG" {
        return None;
    }
    let (image, trailer) = file.split_at(file.len() - TRAILER);
    let length = u32::from_le_bytes(trailer[..4].try_into().unwrap()) as usize;
    if length != image.len() || blake3::hash(image).as_bytes() != &trailer[4..36] {
        return Some(Err("the package's length or hash is not its image's: not what ferros-mkimg sign-kernel wrote".into()));
    }
    Some(Ok((image, trailer[36..100].try_into().unwrap())))
}

/// An ELF's flat image, as tools/mkimg `elf_to_flat` makes it (the image `sign-kernel` hashes and the seed loads): the loaded segments at their addresses from the first one's start to the last one's end in memory, zeros wherever the file has no byte.
/// The same bytes as mkimg's for the same ELF; `the_flat_image_is_mkimgs` (run with the two paths) holds a built kernel to it.
fn flat_of_elf(elf: &[u8]) -> Result<Vec<u8>, String> {
    // WHY, for every length check here: the file is whatever the caller named. PROOF: a header or a segment said to lie past the file's end would be indexed past it.
    if elf.len() < 64 || elf[..4] != [0x7F, b'E', b'L', b'F'] || elf[4] != 2 || elf[5] != 1 {
        return Err("neither a sign-kernel package nor a 64-bit little-endian ELF".into());
    }
    let word = |at: usize| u64::from_le_bytes(elf[at..at + 8].try_into().unwrap());
    let (table, each, count) = (word(32) as usize, u16::from_le_bytes([elf[54], elf[55]]) as usize, u16::from_le_bytes([elf[56], elf[57]]) as usize);
    if each < 56 || table.checked_add(each * count).is_none_or(|end| end > elf.len()) {
        return Err("the ELF's program headers lie past its end".into());
    }
    // Each loaded segment: its address, its offset in the file, its bytes in the file, its bytes in memory.
    let mut segments: Vec<(u64, u64, u64, u64)> = (0..count).map(|i| table + i * each).filter(|&at| u32::from_le_bytes(elf[at..at + 4].try_into().unwrap()) == 1).map(|at| (word(at + 16), word(at + 8), word(at + 32), word(at + 40))).collect();
    segments.sort_by_key(|s| s.0);
    let (Some(first), Some(last)) = (segments.first(), segments.last()) else { return Err("the ELF loads nothing".into()) };
    let base = first.0;
    let mut flat = vec![0u8; (last.0 - base + last.3) as usize];
    for &(address, offset, in_file, _) in &segments {
        let (to, from) = ((address - base) as usize, offset as usize);
        if from.checked_add(in_file as usize).is_none_or(|end| end > elf.len()) || to.checked_add(in_file as usize).is_none_or(|end| end > flat.len()) {
            return Err("an ELF segment's bytes lie past the file's end or the image's".into());
        }
        flat[to..to + in_file as usize].copy_from_slice(&elf[from..from + in_file as usize]);
    }
    Ok(flat)
}

/// The signature and the public key for `hash` under the secret key at `path`: Ed25519 over the labelled message (`ferros_seedcore::message`, the kernel's label), exactly the bytes `ferros-mkimg sign-kernel` signs and the seed checks.
fn sign(path: &str, hash: &[u8; 32]) -> ([u8; 64], [u8; 32]) {
    let mut doc = std::fs::read(path).unwrap_or_else(|e| fail(format!("no key at {path}: {e}")));
    let made = sign_with(&doc, hash);
    doc.fill(0);
    made.unwrap_or_else(|e| fail(format!("the key at {path}: {e}")))
}

/// `sign` with the key document's bytes in hand.
fn sign_with(doc: &[u8], hash: &[u8; 32]) -> Result<([u8; 64], [u8; 32]), String> {
    use ed25519_dalek::Signer;
    let (_, mut seed) = ferros_kist::secret::read(doc).map_err(|e| e.to_string())?;
    let key = ed25519_dalek::SigningKey::from_bytes(&seed);
    seed.fill(0);
    Ok((key.sign(message(KERNEL_LABEL, hash).as_bytes()).to_bytes(), key.verifying_key().to_bytes()))
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

/// What is sent: the flat image, its signature, and the public key the device checks it under.
/// `key`: the secret key's path, where one was given.
fn prepared(args: &[String], key: Option<&str>) -> (Vec<u8>, [u8; 64], [u8; 32]) {
    let path = &args[0];
    let file = std::fs::read(path).unwrap_or_else(|e| fail(format!("{path}: {e}")));
    let (flat, carried) = match package(&file) {
        Some(p) => {
            let (image, signature) = p.unwrap_or_else(|e| fail(format!("{path}: {e}")));
            (image.to_vec(), Some(signature))
        }
        None => (flat_of_elf(&file).unwrap_or_else(|e| fail(format!("{path}: {e}"))), None),
    };
    let hash = *blake3::hash(&flat).as_bytes();
    let (signature, signer) = match (key, carried, flag(args, "--pub")) {
        (Some(key), carried, _) => {
            let (signature, signer) = sign(key, &hash);
            // A package's own signature is the one sent where it is this key's: Ed25519 gives one signature for one key and message, so another is another key's or another label's.
            if carried.is_some_and(|c| c != signature) {
                fail(format!("{path}: the package's signature is not this key's over the kernel's labelled message (signed with another key, or unsigned)"));
            }
            (signature, signer)
        }
        (None, Some(signature), Some(public)) => {
            let bytes = std::fs::read(public).unwrap_or_else(|e| fail(format!("{public}: {e}")));
            let signer: [u8; 32] = bytes.as_slice().try_into().unwrap_or_else(|_| fail(format!("{public}: a public key is 32 bytes, as ferros-mkimg keygen writes ferros.pub")));
            (signature, signer)
        }
        (None, Some(_), None) => fail("a package carries no public key: give --pub <public key, 32 bytes> or --key <secret .key.vsf>".into()),
        (None, None, _) => fail("an ELF is signed here: give --key <secret .key.vsf>".into()),
    };
    // The seed's own check, before a byte is sent: what the device refuses is refused here first.
    if !signed(KERNEL_LABEL, &signer, &hash, &signature) {
        fail(format!("{path}: the signature does not verify under the public key over the kernel's labelled message"));
    }
    eprintln!("kernel {} of A#{} bytes, signed by {}", hex(&hash[..8]), flat.len(), hex(&signer[..8]));
    (flat, signature, signer)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// The device's answer to a KERNEL command: [status][words].
async fn answer(link: &usb::UsbLink, seconds: u64) -> (u8, String) {
    match tokio::time::timeout(std::time::Duration::from_secs(seconds), pt_recv(link)).await {
        Ok(Ok(resp)) if !resp.is_empty() => (resp[0], String::from_utf8_lossy(&resp[1..]).into_owned()),
        Ok(Ok(_)) => fail("the device answered nothing: a kernel without the `kernel` command (built before it), or a production build".into()),
        Ok(Err(e)) => fail(format!("no answer: {e}")),
        Err(_) => fail(format!("no answer in A#{seconds} s")),
    }
}

/// `kernel status`: the kernels the device's vault places and where its running kernel stands; whether it answered done.
async fn status(link: &usb::UsbLink) -> bool {
    if let Err(e) = pt_send(link, &build_cmd(caps::KERNEL, ferros_cable::Op::Read, &[])).await {
        fail(format!("status not sent: {e}"));
    }
    let (status, words) = answer(link, 15).await;
    println!("{words}");
    status == 0
}

/// Whether a restart asked of the device now is a jump to the seed onto its one vault (`KERNEL Read [1]`, ferros_kernel onevault.rs `restart_words`), and the device's words.
/// Some(true) yes, Some(false) no; None where the answer is neither: a kernel from before the question (it answers any Read with the kernels), or a production build (`closed`).
/// The device changes nothing for it, and it is no proof.
pub async fn thru_seed(link: &usb::UsbLink, seconds: u64) -> Result<(Option<Way>, String), String> {
    pt_send(link, &build_cmd(caps::KERNEL, ferros_cable::Op::Read, &[1])).await.map_err(|e| format!("the question was not sent: {e}"))?;
    match tokio::time::timeout(std::time::Duration::from_secs(seconds), pt_recv(link)).await {
        Ok(Ok(resp)) if !resp.is_empty() => Ok((thru_seed_of(resp[0]), String::from_utf8_lossy(&resp[1..]).into_owned())),
        Ok(Ok(_)) => Err("the device answered nothing".into()),
        Ok(Err(e)) => Err(format!("no answer: {e}")),
        Err(_) => Err(format!("no answer in A#{seconds} s")),
    }
}

/// Which restart goes thru the seed onto the device's vault, as it answers `KERNEL Read [1]`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    /// A plain restart: a jump to the hv's kept seed.
    Jump,
    /// A cold restart alone (REBOOT [2]): the bootloader starts the seed the slot holds (kernels since 2027-01-01, a device with no hv).
    Cold,
    /// Neither.
    No,
}

/// The status byte of `KERNEL Read [1]`: 1 a plain restart, 3 a cold one alone, 2 neither, anything else not an answer to the question.
fn thru_seed_of(status: u8) -> Option<Way> {
    match status {
        1 => Some(Way::Jump),
        3 => Some(Way::Cold),
        2 => Some(Way::No),
        _ => None,
    }
}

/// What `KERNEL Read [2]` says ([0][the running kernel's image hash 32][standing 1], or [2][words]) against the kernel that was sent: Ok where the seed started it.
fn verdict(sent: &[u8; 32], resp: &[u8]) -> Result<&'static str, String> {
    // WHY: the answer is the device's. PROOF: one of another length indexed as below would panic or be read as a hash it is not.
    if resp.len() != 34 || resp[0] != 0 {
        // WHY: an empty answer has no status byte to skip.
        let words = if resp.is_empty() { String::new() } else { String::from_utf8_lossy(&resp[1..]).into_owned() };
        return Err(format!("the device did not say which kernel runs: {words}"));
    }
    let (runs, standing) = (&resp[1..33], resp[33]);
    match (runs == sent, standing) {
        (true, 0) => Ok("the seed started the kernel just sent, and it is marked proven"),
        (true, 1) => Ok("the seed started the kernel just sent; it is unproven until its boot's own proofs are in, and `kernel status` says when"),
        (true, _) => Err("the kernel just sent runs, and the vault does not place it as its active kernel: something other than the seed started it, or the vault changed under it".into()),
        (false, 2) => Err(format!("the device runs the kernel before ({}): the seed passed the kernel just sent over (it had been tried once already, or it failed the seed's check); `diag boot` and the flash log have the seed's line", hex(&runs[..8]))),
        (false, _) => Err(format!("the device runs another kernel ({}), not one the seed started from this vault's active entry: the restart did not go thru the seed", hex(&runs[..8]))),
    }
}

/// The device after its restart: the link, once the host has seen it attach again.
/// `watch` was begun before the restart was asked, so the attach is not missed; it is the host's own event, nothing is asked of the bus in a loop.
async fn returned(mut watch: nusb::hotplug::HotplugWatch, seconds: u64) -> Result<usb::UsbLink, String> {
    use futures_core::Stream;
    let attached = async {
        loop {
            let event = std::future::poll_fn(|cx| std::pin::Pin::new(&mut watch).poll_next(cx)).await;
            let Some(nusb::hotplug::HotplugEvent::Connected(device)) = event else { continue };
            if (device.vendor_id(), device.product_id()) != (0x1209, 0x4665) {
                continue;
            }
            // WHY more than one try: the host's event comes before udev has set the node's owner, and an open in between is refused. A real deadline: 2^5 tries 2^6 ms apart, 2 s, then the next attach is waited for.
            for _ in 0..1 << 5 {
                if let Ok(link) = usb::UsbLink::open().await {
                    return link;
                }
                tokio::time::sleep(std::time::Duration::from_millis(1 << 6)).await;
            }
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(seconds), attached).await.map_err(|_| format!("the device did not attach again in A#{seconds} s"))
}

/// The device after its restart, over a fleet session (FERROS_AT): a new session to where it was, once it answers there with its person attested again.
/// Each try waits on Photon Transport's own deadlines for an answer from that address; tries are made until `seconds` have gone.
async fn returned_carried(seconds: u64) -> Result<usb::UsbLink, String> {
    let began = std::time::Instant::now();
    loop {
        let tried = std::time::Instant::now();
        let why = match usb::UsbLink::open().await {
            Ok(link) => return Ok(link),
            Err(e) => e,
        };
        if began.elapsed().as_secs() >= seconds {
            return Err(format!("the device did not answer a session again in A#{seconds} s ({why})"));
        }
        // WHY a wait: a try that fails at once (no route yet, Photon not answering) would be made again in a loop with no pause. A real deadline: 2^9 ms, then the next try, inside the `seconds` above.
        if tried.elapsed().as_millis() < 1 << 9 {
            tokio::time::sleep(std::time::Duration::from_millis(1 << 9)).await;
        }
    }
}

/// The image sent and staged (RELOAD's Write), then stored (KERNEL's Exec): the device's words, and whether it answered done.
async fn send_and_store(link: &usb::UsbLink, flat: &[u8], signature: &[u8; 64], signer: &[u8; 32]) -> bool {
    // The staging slot takes a kernel by its ARM64 image header, as `ram-reload` checks before it sends.
    if flat.len() < 0x1000 || flat[..4] != [0x4D, 0x5A, 0x00, 0x91] {
        fail("the flat image does not begin with the ARM64 image header the device's staging slot asks for".into());
    }
    // Send: RELOAD's Write stages the image and holds it to its hash; the answer is the bytes staged.
    let sent = std::time::Instant::now();
    // The image goes without the zeros it ends in (the bss), which the device writes again from the length the Exec carries: the whole image is more than one command carries.
    let body = &flat[..flat.len() - flat.iter().rev().take_while(|&&b| b == 0).count()];
    match pt_send(link, &build_cmd(caps::RELOAD, ferros_cable::Op::Write, body)).await {
        Ok(complete) if complete.success => {}
        Ok(_) => fail("the device refused the image".into()),
        Err(e) => fail(format!("the image was not sent: {e}")),
    }
    let staged = match tokio::time::timeout(std::time::Duration::from_secs(15), pt_recv(link)).await {
        Ok(Ok(resp)) if resp.len() >= 4 => u32::from_le_bytes(resp[..4].try_into().unwrap()) as usize,
        Ok(Ok(_)) => fail("the device's answer to the image is not a staged size".into()),
        Ok(Err(e)) => fail(format!("no staged size: {e}")),
        Err(_) => fail("no staged size in A#15 s".into()),
    };
    if staged != body.len() {
        fail(format!("the device staged A#{staged} of A#{} bytes (0: the image does not fit its slot, or failed its read back)", body.len()));
    }
    eprintln!("sent and staged A#{} of the image's A#{} bytes (the rest zeros) in A#{} ms", body.len(), flat.len(), sent.elapsed().as_millis());

    // Store: the Exec carries the signature and the signer; the device checks, then writes its vault.
    let mut params = Vec::with_capacity(104);
    params.extend_from_slice(signature);
    params.extend_from_slice(signer);
    params.extend_from_slice(&(flat.len() as u64).to_le_bytes());
    let asked = std::time::Instant::now();
    if let Err(e) = pt_send(link, &build_cmd(caps::KERNEL, ferros_cable::Op::Exec, &params)).await {
        fail(format!("the install was not sent: {e}"));
    }
    let (status, words) = answer(link, 30).await;
    println!("{words}");
    eprintln!("stored: answered in A#{} ms", asked.elapsed().as_millis());
    status == 0
}

pub async fn run(args: &[String]) {
    if args.is_empty() {
        fail("Usage: ferros-bridge kernel <kernel.elf> --key <secret .key.vsf> | kernel <kernel.signed> --pub <public key> | kernel status".into());
    }
    if args[0] == "status" {
        let link = usb::UsbLink::open().await.unwrap_or_else(|e| fail(e));
        std::process::exit(if status(&link).await { 0 } else { 1 });
    }
    let (flat, signature, signer) = prepared(args, flag(args, "--key"));
    let link = usb::UsbLink::open().await.unwrap_or_else(|e| fail(e));
    if !send_and_store(&link, &flat, &signature, &signer).await {
        std::process::exit(1);
    }
    println!("Restart the device to start it (`ferros-bridge reboot`; `ferros-bridge reload` does all of this in one): the seed starts it once, and `ferros-bridge kernel status` to the new kernel is the answer it waits for before it marks itself proven.");
}

/// How long `reload` waits for the device to attach again after the restart: 2^6 s.
/// The restart thru the seed is about 1.3 s to the kernel's first watchdog feed and some seconds more to its USB; a watchdog reset and a cold boot thru the bootloader, where the jump failed, is inside it too.
const RETURN_SECONDS: u64 = 1 << 6;

/// `reload <kernel.elf | kernel.signed> [--key <secret .key.vsf>] [--pub <public key>]`: send the kernel, store it in the device's vault, restart thru the seed, and hear the new kernel answer (owner, 2026-12-11).
/// The key is `--key`'s path, else the path in FERROS_SEED_KEY (the key tools/husky-hv.sh signs the seed with, which is the key whose kernels that seed starts).
/// Nothing is sent before the device has said a restart is a jump to the seed onto its one vault: a device that says no is left as it was.
pub async fn reload(args: &[String]) {
    if args.is_empty() {
        fail("Usage: ferros-bridge reload <kernel.elf | kernel.signed> [--key <secret .key.vsf>] [--pub <public key>]  (no --key: the path in FERROS_SEED_KEY)".into());
    }
    let from_env = std::env::var("FERROS_SEED_KEY").ok();
    // A package with its public key given needs no secret key, so the environment's is not read for one.
    let key = flag(args, "--key").or(if flag(args, "--pub").is_some() { None } else { from_env.as_deref() });
    let (flat, signature, signer) = prepared(args, key);
    let hash = *blake3::hash(&flat).as_bytes();
    let started = std::time::Instant::now();
    let link = usb::UsbLink::open().await.unwrap_or_else(|e| fail(e));

    // 0: the question. Nothing has been sent or written before it.
    let step = std::time::Instant::now();
    let older = "Nothing was sent and nothing on the device was changed. The older commands: `ferros-bridge ram-reload <kernel>` starts a kernel straight from RAM, verified by nothing and stored nowhere (development); `ferros-bridge kernel <kernel> --key <key>` stores it in the vault for the next start, where the device has a one vault.";
    let cold = match thru_seed(&link, 15).await.unwrap_or_else(|e| fail(format!("reload: {e}\n{older}"))) {
        (Some(way @ (Way::Jump | Way::Cold)), words) => {
            eprintln!("0 asked in A#{} ms: {words}", step.elapsed().as_millis());
            way == Way::Cold
        }
        (Some(Way::No), words) => fail(format!("reload refused: {words}\n{older}")),
        (None, words) => fail(format!("reload refused: this kernel does not answer whether a restart goes thru the seed (a kernel from before 2026-12-11, or a production build). It said: {words}\n{older}")),
    };

    // 1 and 2: send and store.
    let step = std::time::Instant::now();
    if !send_and_store(&link, &flat, &signature, &signer).await {
        fail("reload: the kernel was not stored; the device was not restarted and runs the kernel it ran".into());
    }
    eprintln!("1, 2 sent and stored in A#{} ms", step.elapsed().as_millis());

    // 3: the restart. The watch is begun first, so the attach that follows is not missed.
    // Over a fleet session (FERROS_AT) there is no attach to watch: the device is asked again where it was, once it has restarted.
    let watch = if link.is_carried() { None } else { Some(nusb::watch_devices().unwrap_or_else(|e| fail(format!("reload: the kernel is stored and the device not restarted: the host gives no attach events ({e}); `ferros-bridge reboot`, then `ferros-bridge kernel status`")))) };
    let step = std::time::Instant::now();
    // The device restarts as it takes the command, so the transfer's own end is often never heard.
    let _ = pt_send(&link, &build_cmd(caps::REBOOT, ferros_cable::Op::Exec, &[if cold { 2 } else { 0 }])).await;
    drop(link);
    eprintln!("3 restart asked");

    // 4: the device again.
    let link = match watch {
        // A cold restart passes the watchdogs' reset and the bootloader first: twice the wait.
        Some(watch) => returned(watch, RETURN_SECONDS << cold as u32).await,
        None => returned_carried(RETURN_SECONDS << cold as u32).await,
    }
    .unwrap_or_else(|e| fail(format!("reload: the kernel is stored and the restart was asked, and {e}. A panel in fastboot means the seed halted and the hv's gate sent that boot there (docs/SEED.md, the halt words): the vault still holds the kernel before, and the next kernel's `diag boot` has the seed's stage word.")));
    eprintln!("4 the device answered again A#{} ms after the restart was asked", step.elapsed().as_millis());

    // 5: which kernel runs, typed, then the status, which is also the host's proof the new kernel waits for.
    let step = std::time::Instant::now();
    if let Err(e) = pt_send(&link, &build_cmd(caps::KERNEL, ferros_cable::Op::Read, &[2])).await {
        fail(format!("reload: the question was not sent: {e}"));
    }
    let runs = match tokio::time::timeout(std::time::Duration::from_secs(15), pt_recv(&link)).await {
        Ok(Ok(resp)) => verdict(&hash, &resp),
        Ok(Err(e)) => Err(format!("no answer to which kernel runs: {e}")),
        Err(_) => Err("no answer to which kernel runs in A#15 s".into()),
    };
    let answered = status(&link).await;
    eprintln!("5 asked in A#{} ms; the whole reload A#{} ms", step.elapsed().as_millis(), started.elapsed().as_millis());
    match runs {
        Ok(words) if answered => println!("reload: {words}"),
        Ok(words) => fail(format!("reload: {words}; and `kernel status` was refused (above)")),
        Err(e) => fail(format!("reload: NOT the kernel just sent: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 64-bit ELF of two loaded segments and one that is not loaded: the flat image runs from the lower address to the higher one's end in memory, the file's bytes at their places and zeros between and after.
    #[test]
    fn an_elf_is_flattened_from_its_first_segment_to_its_lasts_end() {
        let mut elf = vec![0u8; 64 + 3 * 56];
        elf[..6].copy_from_slice(&[0x7F, b'E', b'L', b'F', 2, 1]);
        elf[32..40].copy_from_slice(&64u64.to_le_bytes());
        elf[54..56].copy_from_slice(&56u16.to_le_bytes());
        elf[56..58].copy_from_slice(&3u16.to_le_bytes());
        // (type, offset in the file, address, bytes in the file, bytes in memory); the higher segment first in the table.
        let body = elf.len() as u64;
        for (i, (kind, offset, address, in_file, in_memory)) in [(1u32, body + 5, 0x8009_0000u64, 3u64, 0x40u64), (6, 0, 0, 0, 0), (1, body, 0x8008_0000, 5, 5)].into_iter().enumerate() {
            let at = 64 + i * 56;
            elf[at..at + 4].copy_from_slice(&kind.to_le_bytes());
            elf[at + 8..at + 16].copy_from_slice(&offset.to_le_bytes());
            elf[at + 16..at + 24].copy_from_slice(&address.to_le_bytes());
            elf[at + 32..at + 40].copy_from_slice(&in_file.to_le_bytes());
            elf[at + 40..at + 48].copy_from_slice(&in_memory.to_le_bytes());
        }
        elf.extend_from_slice(b"firstsec");
        let flat = flat_of_elf(&elf).unwrap();
        assert_eq!(flat.len(), 0x1_0000 + 0x40);
        assert_eq!(&flat[..5], b"first");
        assert_eq!(&flat[0x1_0000..0x1_0003], b"sec");
        assert!(flat[5..0x1_0000].iter().all(|&b| b == 0) && flat[0x1_0003..].iter().all(|&b| b == 0));
        // A segment said to lie past the file's end is refused, not read.
        elf.truncate(elf.len() - 2);
        assert!(flat_of_elf(&elf).is_err());
        assert!(flat_of_elf(b"not an ELF").is_err());
    }

    /// A package as `ferros-mkimg sign-kernel` writes one is read back; a trailer that is not its image's is refused; an ELF is no package.
    #[test]
    fn a_sign_kernel_package_is_read_and_held_to_its_trailer() {
        let image = vec![7u8; 5000];
        let mut file = image.clone();
        file.extend_from_slice(&(image.len() as u32).to_le_bytes());
        file.extend_from_slice(blake3::hash(&image).as_bytes());
        file.extend_from_slice(&[9u8; 64]);
        file.extend_from_slice(b"FERROSIG");
        assert_eq!(package(&file).unwrap().unwrap(), (&image[..], [9u8; 64]));
        file[10] ^= 1;
        assert!(package(&file).unwrap().is_err());
        assert!(package(&image).is_none());
        assert!(package(b"FERROSIG").is_none());
    }

    /// The signature made here from a key document is the one the seed's check takes under the kernel's label, and no signature over the bare hash.
    #[test]
    fn the_signature_is_the_one_the_seed_checks() {
        let seed = [0x42u8; 32];
        let doc = ferros_kist::secret::document("A THROWAWAY TEST KEY", &seed, 0).unwrap();
        let hash = *blake3::hash(b"a kernel").as_bytes();
        let (signature, signer) = sign_with(&doc, &hash).unwrap();
        assert!(signed(KERNEL_LABEL, &signer, &hash, &signature));
        assert!(!signed(ferros_seedcore::SEED_LABEL, &signer, &hash, &signature));
        use ed25519_dalek::Verifier;
        assert!(ed25519_dalek::VerifyingKey::from_bytes(&signer).unwrap().verify(&hash, &ed25519_dalek::Signature::from_bytes(&signature)).is_err());
    }

    /// `reload`'s last step: only the sent kernel as the vault's active one is a yes, and each other answer says what runs.
    #[test]
    fn the_running_kernel_is_held_to_the_one_sent() {
        let sent = [0x11u8; 32];
        let answer = |hash: [u8; 32], standing: u8| [&[0u8][..], &hash, &[standing]].concat();
        assert!(verdict(&sent, &answer(sent, 0)).unwrap().contains("proven"));
        assert!(verdict(&sent, &answer(sent, 1)).unwrap().contains("unproven"));
        assert!(verdict(&sent, &answer(sent, 3)).is_err());
        let before = verdict(&sent, &answer([0x22; 32], 2)).unwrap_err();
        assert!(before.contains("2222222222222222") && before.contains("passed"));
        assert!(verdict(&sent, &answer([0x22; 32], 0)).unwrap_err().contains("did not go thru the seed"));
        // A refusal in words, an answer of another length and no answer at all are none of them a yes.
        assert!(verdict(&sent, b"\x02kernel: no hash").unwrap_err().contains("kernel: no hash"));
        assert!(verdict(&sent, &answer(sent, 0)[..33]).is_err());
        assert!(verdict(&sent, &[]).is_err());
    }

    /// The restart question's status: 1 yes, 2 no; a kernel from before it (0 with the kernels) and a production build's `closed` are neither.
    #[test]
    fn the_restart_question_has_its_own_yes() {
        assert_eq!(thru_seed_of(1), Some(Way::Jump));
        assert_eq!(thru_seed_of(2), Some(Way::No));
        assert_eq!(thru_seed_of(3), Some(Way::Cold));
        assert_eq!(thru_seed_of(0), None);
        assert_eq!(thru_seed_of(b'c'), None);
    }

    /// A built kernel's flat image here is the one `ferros-mkimg flat` writes for the same ELF.
    /// Run with both paths: FERROS_KERNEL_ELF=<kernel ELF> FERROS_KERNEL_FLAT=<mkimg's flat> cargo test -p ferros-bridge the_flat_image_is_mkimgs -- --ignored
    #[test]
    #[ignore = "needs a built kernel ELF and ferros-mkimg's flat image of it"]
    fn the_flat_image_is_mkimgs() {
        let elf = std::fs::read(std::env::var("FERROS_KERNEL_ELF").unwrap()).unwrap();
        let theirs = std::fs::read(std::env::var("FERROS_KERNEL_FLAT").unwrap()).unwrap();
        let ours = flat_of_elf(&elf).unwrap();
        assert_eq!(ours.len(), theirs.len());
        assert!(ours == theirs, "the flat images differ");
        println!("A#{} bytes, BLAKE3 {}", ours.len(), hex(&blake3::hash(&ours).as_bytes()[..8]));
    }
}
