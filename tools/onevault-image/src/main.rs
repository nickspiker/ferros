//! ferros-onevault-image: the first one-vault contents of a device's `ferros` partition as a sparse image, and the read back that says what the seed would start from it.
//!
//! The commands, in order: `fastboot getvar partition-size:ferros`, then `make`, then `fastboot flash ferros <image>`, then `check` (docs/SEED.md has them spelled out, and running this with no argument prints every flag).
//!
//! A development bring-up tool for the seed's proof (docs/SEED.md "The first vault for the seed to read"), not the installer's genesis.

use ferros_onevault_image::{board, build, overlaps, seed_boots, Built, Device, Flashed, Kernel, Run, Spec, MAX_DOWNLOAD, OLD_LAYOUT, RESIDENCY, SEED_ROOM, SPINE_LOG2};
use ferros_seedcore::{half_blocks, half_first, Event, Geometry, Half, Trust};
use std::sync::Arc;
use manifestus::BLOCK;
use std::process::exit;

fn usage() -> ! {
    eprintln!("ferros-onevault-image: the first one-vault contents of a ferros partition, for the seed's proof on a development device");
    eprintln!();
    eprintln!("  make --blocks <N> (--signed <kernel.signed> | --kernel <flat> --sig <64 bytes>) -o <image>");
    eprintln!("       [--proven]                         mark the kernel proven");
    eprintln!("       [--before-signed <kernel.signed> | --before <flat> --before-sig <64 bytes>]");
    eprintln!("                                          a second kernel, stored and proven first: the one before");
    eprintln!("       [--pubkey <ferros.pub>]            the 32 bytes the seed pins: signatures are checked with it");
    eprintln!("       [--erase-log2 <e> --ring-log2 <b>] the root ring: 2^b erase blocks of 2^e pages (default: the seed's board value)");
    eprintln!("       [--spine-log2 <r>]                 the spine ring's exponent (default A#{SPINE_LOG2})");
    eprintln!("       [--residency <R>]                  rotations a residence serves (default A#{RESIDENCY})");
    eprintln!("       [--max-download <bytes>]           the bootloader's max-download-size (default A#{MAX_DOWNLOAD})");
    eprintln!("       [--time <Eagle oscillations>]      the commits' time (default: now)");
    eprintln!("       [--force]                          write even inside a region the older layout's kernel still writes");
    eprintln!("  check <image>... --blocks <N> [--pubkey <ferros.pub>] [--erase-log2 <e> --ring-log2 <b>]");
    eprintln!("                                          read images back as the device will and say what the seed would start");
    eprintln!();
    eprintln!("  N is the partition's length in 4 KiB blocks: `fastboot getvar partition-size:ferros` gives it in bytes.");
    eprintln!("  A number is decimal, or hex after G# (or 0x, as fastboot prints it).");
    exit(2)
}

fn fail(why: &str) -> ! {
    eprintln!("ferros-onevault-image: {why}");
    exit(1)
}

/// The value after `name`, if the flag is there.
fn value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let at = args.iter().position(|a| a == name)?;
    match args.get(at + 1) {
        Some(v) => Some(v),
        None => fail(&format!("{name} needs a value")),
    }
}

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

/// A number the person typed: decimal, or hex after `G#` or after fastboot's `0x`.
fn number(text: &str, what: &str) -> u64 {
    let parsed = match text.strip_prefix("G#").or_else(|| text.strip_prefix("0x")) {
        Some(hex) => u64::from_str_radix(&hex.replace('_', ""), 16),
        None => text.strip_prefix("A#").unwrap_or(text).replace('_', "").parse(),
    };
    parsed.unwrap_or_else(|_| fail(&format!("{what}: {text} is not a number")))
}

fn read(path: &str) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| fail(&format!("{path}: {e}")))
}

/// A kernel from a signed package, or from a flat image and a signature file.
fn kernel(args: &[String], signed: &str, flat: &str, sig: &str) -> Option<Kernel> {
    match (value(args, signed), value(args, flat), value(args, sig)) {
        (Some(package), None, None) => Some(Kernel::from_signed_package(&read(package)).unwrap_or_else(|e| fail(&format!("{package}: {e}")))),
        (None, Some(image), Some(signature)) => {
            let bytes = read(signature);
            let signature: [u8; 64] = bytes.as_slice().try_into().unwrap_or_else(|_| fail(&format!("{signature}: a signature is 64 bytes, this is A#{}", bytes.len())));
            Some(Kernel { image: read(image), signature })
        }
        (None, None, None) => None,
        _ => fail(&format!("give {signed}, or {flat} with {sig}")),
    }
}

fn geometry(args: &[String]) -> Geometry {
    match (value(args, "--erase-log2"), value(args, "--ring-log2")) {
        (None, None) => board::ROOT_GEOMETRY,
        (Some(e), Some(b)) => {
            let (e, b) = (number(e, "--erase-log2"), number(b, "--ring-log2"));
            // The exponents are the person's: `Geometry::new` holds them to what the engine takes, and a number past a byte is refused here before it is narrowed.
            u8::try_from(e).ok().zip(u8::try_from(b).ok()).and_then(|(e, b)| Geometry::new(e, b)).unwrap_or_else(|| fail("the root ring's geometry: at least two erase blocks, at most 2^32 pages"))
        }
        _ => fail("give --erase-log2 and --ring-log2 together"),
    }
}

fn public_key(args: &[String]) -> Option<[u8; 32]> {
    value(args, "--pubkey").map(|path| {
        let bytes = read(path);
        bytes.as_slice().try_into().unwrap_or_else(|_| fail(&format!("{path}: a public key is 32 bytes, this is A#{}", bytes.len())))
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// The written runs of each half, as blocks and as bytes of the partition.
fn say_runs(partition_blocks: u64, runs: &[Run]) {
    let second = half_first(partition_blocks, Half::One);
    for (half, name) in [(Half::Zero, "half 0"), (Half::One, "half 1")] {
        let from = half_first(partition_blocks, half);
        let to = from + half_blocks(partition_blocks);
        println!("  {name}: blocks G#{from:X} to G#{to:X} of the partition (bytes G#{:X} to G#{:X})", from * BLOCK as u64, to * BLOCK as u64);
        for (first, bytes) in runs.iter().filter(|r| (r.0 >= second) == (half == Half::One)) {
            let blocks = (bytes.len() / BLOCK) as u64;
            println!("    writes bytes G#{:X} to G#{:X}: A#{blocks} blocks from block G#{first:X} (block G#{:X} of the half)", first * BLOCK as u64, (first + blocks) * BLOCK as u64, first - from);
        }
    }
    let written: u64 = runs.iter().map(|r| r.1.len() as u64).sum();
    println!("  A#{written} bytes written in all; every other byte of the partition is left as it is");
}

/// The older layout's regions the runs write into. Returns whether any is one today's development kernel still writes.
fn say_overlaps(runs: &[Run]) -> bool {
    let found = overlaps(runs);
    println!("The older layout (docs/ONE-VAULT.md section 0), in bytes of the partition:");
    for region in OLD_LAYOUT {
        println!("  G#{:X} to G#{:X}: {}{}", region.first * BLOCK as u64, (region.first + region.blocks) * BLOCK as u64, region.name, if region.written_today { "" } else { " (no longer written)" });
    }
    if found.is_empty() {
        println!("  the image writes inside none of them");
    }
    for o in &found {
        println!(
            "  {}: the image writes bytes G#{:X} to G#{:X} (A#{} blocks) inside {} ({})",
            if o.region.written_today { "OVERLAP" } else { "note" },
            o.first * BLOCK as u64,
            (o.first + o.blocks) * BLOCK as u64,
            o.blocks,
            o.region.name,
            o.region.source
        );
    }
    found.iter().any(|o| o.region.written_today)
}

/// What the seed would start from the flashed partition at its first boot and, over what that boot wrote (the try-once mark), at the boot after. Returns whether both started a kernel.
fn say_seed(flashed: &Arc<Flashed>, geometry: Geometry, public: Option<&[u8; 32]>) -> bool {
    let trust = match public {
        Some(key) => Trust::Pinned(key),
        None => Trust::Unsigned,
    };
    match public {
        Some(key) => println!("The seed's reader over the image, the rest of the partition random bytes, signatures checked under G#{}:", hex(key)),
        None => println!("The seed's reader over the image, the rest of the partition random bytes, NO SIGNATURE CHECKED (no --pubkey: as a seed built with no key reads it):"),
    }
    let mut device = Device::of(flashed);
    let mut good = true;
    for name in ["the first boot                    ", "the boot after, if it comes back  "] {
        let before = device.written().len();
        let read = seed_boots(&mut device, geometry, trust, SEED_ROOM);
        match read.result {
            Ok(start) => {
                println!("  {name}: starts {:?}, hash G#{}, A#{} bytes, root generation A#{}, spine generation A#{}", start.which, hex(&start.hash), start.size, start.root_generation, start.spine_generation);
                // The reader checked the hash as it read; said again here over the bytes it left, so the line above is about those bytes.
                if blake3::hash(&read.kernel).as_bytes() != &start.hash {
                    fail("the bytes the seed's reader loaded do not hash to the kernel it named");
                }
            }
            Err(halt) => {
                good = false;
                println!("  {name}: NOTHING STARTS: {halt:?}");
            }
        }
        for event in read.events {
            match event {
                Event::SecondHalfServed(block) => println!("    block G#{block:X}: half 0's copy bad, served by half 1"),
                Event::BothHalvesFailed(block) => println!("    block G#{block:X}: bad on both halves"),
                Event::Failed(which, why) => println!("    {which:?} could not be started: {why:?}"),
                Event::Marked(generation) => println!("    the kernel is unproven and untried: the seed writes the try-once mark first, root entry A#{generation}"),
                Event::MarkOnOneHalf => println!("    the mark is on half 0 alone"),
                Event::MarkUnrecorded => println!("    THE MARK COULD NOT BE WRITTEN"),
                _ => {}
            }
        }
        let written = device.written();
        if written.len() != before {
            println!("    blocks of the partition the seed wrote: {}", written.keys().map(|b| format!("G#{b:X}")).collect::<Vec<_>>().join(", "));
        }
    }
    good
}

fn make(args: &[String]) {
    let partition_blocks = number(value(args, "--blocks").unwrap_or_else(|| usage()), "--blocks");
    let out = value(args, "-o").unwrap_or_else(|| usage());
    let active = kernel(args, "--signed", "--kernel", "--sig").unwrap_or_else(|| usage());
    let before = kernel(args, "--before-signed", "--before", "--before-sig");
    let public = public_key(args);
    let geometry = geometry(args);
    let max = value(args, "--max-download").map_or(MAX_DOWNLOAD, |v| number(v, "--max-download") as usize);
    let spine = value(args, "--spine-log2").map_or(SPINE_LOG2 as u64, |v| number(v, "--spine-log2"));
    // The exponent is the person's: one past a byte is refused before it is narrowed (2^8 + 8 is not 8), and the engine holds the rest of its range.
    let ring_log2 = u8::try_from(spine).unwrap_or_else(|_| fail("--spine-log2: the spine ring's exponent is 1 to 32"));
    let residency = value(args, "--residency").map_or(RESIDENCY, |v| number(v, "--residency"));
    let now = value(args, "--time").map_or_else(vsf::eagle_time_oscillations, |v| number(v, "--time") as i64);

    if let Some(key) = &public {
        for (kernel, name) in [(Some(&active), "the kernel"), (before.as_ref(), "the kernel before")] {
            if kernel.is_some_and(|k| !k.signed_by(key)) {
                fail(&format!("{name}'s signature does not verify under the public key given: the seed would refuse it"));
            }
        }
    }
    for (kernel, name) in [(Some(&active), "the kernel"), (before.as_ref(), "the kernel before")] {
        if kernel.is_some_and(|k| k.image.len() > SEED_ROOM) {
            fail(&format!("{name} is longer than the seed's room for one (A#{SEED_ROOM} bytes below its own link address)"));
        }
    }

    let spec = Spec { partition_blocks, geometry, ring_log2, residency, active, proven: flag(args, "--proven"), before, now };
    let built: Built = build(&spec).unwrap_or_else(|e| fail(&e));
    println!("A ferros partition of A#{partition_blocks} blocks (A#{} bytes), each half A#{} blocks{}", partition_blocks * BLOCK as u64, half_blocks(partition_blocks), if partition_blocks & 1 == 1 { ", the last block in neither half" } else { "" });
    println!("The root ring: A#{} blocks at the start of each half; the spine: 2^A#{} entries, its residence at block G#{:X} of each half, the next reserved at {}; residency A#{residency}", geometry.pages(), built.ring_log2, built.residence, built.next_residence.map_or("none".into(), |n| format!("G#{n:X}")));
    println!("The kernel: G#{}, A#{} bytes, {}", hex(&built.active), spec.active.image.len(), if built.proven { "proven" } else { "not proven" });
    if let (Some(hash), Some(kernel)) = (&built.before, &spec.before) {
        println!("The kernel before: G#{}, A#{} bytes, proven", hex(hash), kernel.image.len());
    }
    println!("Root generation A#{}, spine generation A#{}", built.root_generation, built.spine_generation);

    let runs = built.runs();
    println!("What the image writes:");
    say_runs(partition_blocks, &runs);
    let refused = say_overlaps(&runs);
    if refused && !flag(args, "--force") {
        fail("the image writes inside a region today's development kernel still writes (OVERLAP above): booting that kernel afterwards may write over this vault, and this vault is written over that region's data. Nothing was written. --force makes the image all the same.");
    }

    let images = built.images(max).unwrap_or_else(|e| fail(&e));
    // The read back is of the images' own bytes, the ones about to be written to the files.
    let views: Vec<&[u8]> = images.iter().map(|i| i.as_slice()).collect();
    let flashed = Arc::new(Flashed::of(partition_blocks, &views, *blake3::hash(b"ferros-onevault-image stale background").as_bytes()).unwrap_or_else(|e| fail(&e)));
    if flashed.runs() != runs {
        fail("the images read back do not write the blocks the engine wrote");
    }
    if !say_seed(&flashed, geometry, public.as_ref()) {
        fail("the seed's reader starts nothing from this image. Nothing was written.");
    }

    let names: Vec<String> = if images.len() == 1 { vec![out.to_string()] } else { (0..images.len()).map(|i| format!("{out}.{i:X}")).collect() };
    for (name, image) in names.iter().zip(&images) {
        std::fs::write(name, image).unwrap_or_else(|e| fail(&format!("{name}: {e}")));
        println!("Wrote {name} (A#{} bytes)", image.len());
    }
    println!("To write it, on an unlocked development device in fastboot:");
    for name in &names {
        println!("  fastboot flash ferros {name}");
    }
}

fn check(args: &[String]) {
    let partition_blocks = number(value(args, "--blocks").unwrap_or_else(|| usage()), "--blocks");
    let geometry = geometry(args);
    let public = public_key(args);
    // The images: every argument that is not a flag or a flag's value.
    let valued = ["--blocks", "--pubkey", "--erase-log2", "--ring-log2"];
    let mut paths = Vec::new();
    let mut at = 0;
    while at < args.len() {
        if valued.contains(&args[at].as_str()) {
            at += 2;
        } else {
            paths.push(args[at].as_str());
            at += 1;
        }
    }
    if paths.is_empty() {
        usage();
    }
    let files: Vec<Vec<u8>> = paths.iter().map(|p| read(p)).collect();
    let views: Vec<&[u8]> = files.iter().map(|f| f.as_slice()).collect();
    let flashed = Arc::new(Flashed::of(partition_blocks, &views, *blake3::hash(b"ferros-onevault-image stale background").as_bytes()).unwrap_or_else(|e| fail(&e)));
    println!("A ferros partition of A#{partition_blocks} blocks, each half A#{} blocks", half_blocks(partition_blocks));
    println!("What the image writes:");
    let runs = flashed.runs();
    say_runs(partition_blocks, &runs);
    say_overlaps(&runs);
    if !say_seed(&flashed, geometry, public.as_ref()) {
        exit(1);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("make") => make(&args[1..]),
        Some("check") => check(&args[1..]),
        _ => usage(),
    }
}
