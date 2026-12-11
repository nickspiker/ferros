//! `kernel`: a kernel update as a vault write (docs/ONE-VAULT.md decision 9, "A kernel update is a vault write, as built"; development builds).
//!
//! - `kernel <kernel.elf> --key <secret .key.vsf>`: the ELF flattened as `ferros-mkimg sign-kernel` flattens it, signed here with the key at the path, sent and installed.
//! - `kernel <kernel.signed> --pub <public key>` (or `--key`): a package `ferros-mkimg sign-kernel` made, its own signature sent with the public key it is checked under.
//! - `kernel status`: the kernels the device's vault places, and where its running kernel stands. On a development build the first answer is also the proof the running kernel waits for before it is marked proven.
//!
//! The image goes by RELOAD's Write, which stages it and holds it to its hash; the Exec that follows carries [signature 64][signer 32] and jumps nowhere: the seed starts the kernel at the next start.
//! The restart thru the seed is the next step and is not here: send, store, then restart the device.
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
fn prepared(args: &[String]) -> (Vec<u8>, [u8; 64], [u8; 32]) {
    let path = &args[0];
    let file = std::fs::read(path).unwrap_or_else(|e| fail(format!("{path}: {e}")));
    let key = flag(args, "--key");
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

pub async fn run(args: &[String]) {
    if args.is_empty() {
        fail("Usage: ferros-bridge kernel <kernel.elf> --key <secret .key.vsf> | kernel <kernel.signed> --pub <public key> | kernel status".into());
    }
    if args[0] == "status" {
        let link = usb::UsbLink::open().await.unwrap_or_else(|e| fail(e));
        if let Err(e) = pt_send(&link, &build_cmd(caps::KERNEL, ferros_cable::Op::Read, &[])).await {
            fail(format!("status not sent: {e}"));
        }
        let (status, words) = answer(&link, 15).await;
        println!("{words}");
        std::process::exit(if status == 0 { 0 } else { 1 });
    }
    let (flat, signature, signer) = prepared(args);
    // The staging slot takes a kernel by its ARM64 image header, as `reload` checks before it sends.
    if flat.len() < 0x1000 || flat[..4] != [0x4D, 0x5A, 0x00, 0x91] {
        fail("the flat image does not begin with the ARM64 image header the device's staging slot asks for".into());
    }
    let link = usb::UsbLink::open().await.unwrap_or_else(|e| fail(e));

    // Send: RELOAD's Write stages the image and holds it to its hash; the answer is the bytes staged.
    let sent = std::time::Instant::now();
    match pt_send(&link, &build_cmd(caps::RELOAD, ferros_cable::Op::Write, &flat)).await {
        Ok(complete) if complete.success => {}
        Ok(_) => fail("the device refused the image".into()),
        Err(e) => fail(format!("the image was not sent: {e}")),
    }
    let staged = match tokio::time::timeout(std::time::Duration::from_secs(15), pt_recv(&link)).await {
        Ok(Ok(resp)) if resp.len() >= 4 => u32::from_le_bytes(resp[..4].try_into().unwrap()) as usize,
        Ok(Ok(_)) => fail("the device's answer to the image is not a staged size".into()),
        Ok(Err(e)) => fail(format!("no staged size: {e}")),
        Err(_) => fail("no staged size in A#15 s".into()),
    };
    if staged != flat.len() {
        fail(format!("the device staged A#{staged} of A#{} bytes (0: the image does not fit its slot, or failed its read back)", flat.len()));
    }
    eprintln!("sent and staged in A#{} ms", sent.elapsed().as_millis());

    // Store: the Exec carries the signature and the signer; the device checks, then writes its vault.
    let mut params = Vec::with_capacity(96);
    params.extend_from_slice(&signature);
    params.extend_from_slice(&signer);
    let asked = std::time::Instant::now();
    if let Err(e) = pt_send(&link, &build_cmd(caps::KERNEL, ferros_cable::Op::Exec, &params)).await {
        fail(format!("the install was not sent: {e}"));
    }
    let (status, words) = answer(&link, 30).await;
    println!("{words}");
    eprintln!("answered in A#{} ms", asked.elapsed().as_millis());
    if status != 0 {
        std::process::exit(1);
    }
    println!("Restart the device to start it: the seed starts it once, and `ferros-bridge kernel status` to the new kernel is the answer it waits for before it marks itself proven.");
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
