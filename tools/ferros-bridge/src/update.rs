//! `update`: the A/B updater thru the install door (the kernel's update.rs, docs/FLASHER.md "Updating while locked" (a)), answered by a production build too and on an installed device: a signed release and its boot image handed over, the device's check, its person's approve on the attest screen, then a restart. The installer's library has the same station (tools/flash update.rs) for its window.
//! - `update <release.vsf> <boot.img> <programs>`: checked here as the kernel checks it (ferros_kist::update: the ferros key, this board's boot image, its AVB footer, the board's programs), offered (Write [8]); the programs the device asks for (Read [15]: the ones it does not hold by the same BLAKE3) found in the directory `<programs>` by their BLAKE3 (any file names: tools/production-capsules.sh's target/production/capsules, a staged release's directory) and sent a MiB a piece (Write [16]); then the image (Write [9]; the last piece answered after the device's own check), then the approve asked (Exec [10]). The person types their handle on the device's attest screen; the device keeps the programs, writes the other slot, reads it back, binds the programs to it and switches. Then `update status`, and `reboot` once it says written (docs/FLASHER.md "The programs ride with the kernel").
//!   A kernel from before the programs (2026-12-07) takes the image alone; its device then runs the new kernel on its old programs, and the same command again brings them.
//! - `update status`: the update's state (Read [11]) and its programs (Read [15]).
//! - `update drop`: the stage dropped (Exec [12]).

use crate::usb::UsbLink;
use ferros_link::door::{self, phase, UpdateState};

fn usage() -> ! {
    eprintln!("Usage: ferros-bridge update <release.vsf> <boot.img> <programs-dir> | status | drop");
    eprintln!("  <release.vsf> <boot.img> <programs-dir>  the release (signed by the ferros key), this board's whole boot partition image and a directory holding its programs (found by BLAKE3), checked here, the programs the device lacks and the image sent, checked by the device, its approve asked on the device's attest screen");
    eprintln!("  status                    the device's update: its phase, the release's and the running commit, the device's words");
    eprintln!("  drop                      the staged update dropped (not while it is being checked or written)");
    std::process::exit(1);
}

fn commit(c: &[u8; 20]) -> String {
    if c == &[0; 20] { "not named".into() } else { format!("G#{:02X}{:02X}{:02X}{:02X}", c[0], c[1], c[2], c[3]) }
}

fn show(s: &UpdateState) {
    println!("update: {} (phase A#{})", s.phase_words(), s.phase);
    println!("  the release {}, the device runs {} from slot {}", commit(&s.release), commit(&s.running), match s.booted {
        0 => "a",
        1 => "b",
        _ => "not known",
    });
    if s.size != 0 {
        println!("  the image: A#{} of A#{} bytes taken, BLAKE3 G#{:02X}{:02X}{:02X}{:02X}", s.got, s.size, s.image[0], s.image[1], s.image[2], s.image[3]);
    }
    if !s.words.is_empty() {
        println!("  the device says: {}", s.words);
    }
}

fn show_programs(p: &door::Programs) {
    let set = |s: &[u8; 32]| if s == &[0; 32] { "none".to_string() } else { format!("G#{:02X}{:02X}{:02X}{:02X}", s[0], s[1], s[2], s[3]) };
    println!("  {}; A#{} to send; the device runs set {}, the release's is {}", ferros_kist::system::programs_words(p.here as u64, p.all as u64), p.wanted.len(), if p.running == [0; 32] { "none (its plain names)".to_string() } else { set(&p.running) }, set(&p.release));
}

pub async fn cmd(args: &[String]) {
    let link = match UsbLink::open().await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let r = match args {
        [s] if s == "status" => match door::update_state(&link).await {
            Ok(st) => {
                show(&st);
                match door::update_programs(&link).await {
                    Ok(p) => show_programs(&p),
                    Err(e) => println!("  programs: {e}"),
                }
                Ok(())
            }
            Err(e) => Err(e.to_string()),
        },
        [s] if s == "drop" => door::update_drop(&link).await.map(|_| println!("update: dropped")).map_err(|e| e.to_string()),
        [release, image, programs] => send(&link, release, image, programs).await,
        _ => usage(),
    };
    if let Err(e) = r {
        eprintln!("update: {e}");
        std::process::exit(1);
    }
}

/// Every file in `dir` by its BLAKE3: the programs the device asks for are found by the hash the release gives them, whatever their file names.
fn by_blake3(dir: &str) -> Result<Vec<([u8; 32], std::path::PathBuf)>, String> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| format!("{dir}: {e}"))? {
        let p = e.map_err(|e| format!("{dir}: {e}"))?.path();
        if p.is_file() {
            let b = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            out.push((*blake3::hash(&b).as_bytes(), p));
        }
    }
    Ok(out)
}

async fn send(link: &UsbLink, release: &str, image: &str, programs: &str) -> Result<(), String> {
    let doc = std::fs::read(release).map_err(|e| format!("{release}: {e}"))?;
    let img = std::fs::read(image).map_err(|e| format!("{image}: {e}"))?;
    let st = door::state(link).await.map_err(|e| e.to_string())?;
    let board = st.board.ok_or("the device's door names no board (a kernel before 2026-12-04)")?.product();
    // Checked here as the kernel checks it, so a wrong file stops before it crosses the cable; the device checks it all again, and only its check counts.
    let o = ferros_kist::update::release(&doc, board, false).map_err(|e| format!("{release}: {e}"))?;
    if img.len() as u64 != o.size || blake3::hash(&img).as_bytes() != &o.blake3 {
        return Err(format!("{image} is not the release's boot image for {board} (its length or its BLAKE3)"));
    }
    let rb = ferros_kist::update::image_rollback(&img).map_err(|e| format!("{image}: {e}"))?;
    // Every program the release names for the board found here before anything is offered, so a missing file stops before the cable.
    let files = by_blake3(programs)?;
    // The release's board values with them (docs/FLASHER.md "Board values"): each a file here under any name, found by its BLAKE3 as a program is.
    for c in o.capsules.iter().chain(&o.values) {
        if !files.iter().any(|(h, _)| h == &c.blake3) {
            return Err(format!("{programs} holds no file with the BLAKE3 the release gives {} (G#{:02X}{:02X}{:02X}{:02X})", c.name, c.blake3[0], c.blake3[1], c.blake3[2], c.blake3[3]));
        }
    }
    println!("update: release {} for {board}, its kernel {}, boot image A#{} bytes, rollback index A#{} at location A#{}, A#{} programs found in {programs}; checked here", commit(&o.commit), commit(&o.built), o.size, rb.index, rb.location, o.capsules.len());
    println!("  the device: {}", door::update_offer(link, &doc).await.map_err(|e| e.to_string())?);
    match door::update_programs(link).await {
        Ok(p) => {
            show_programs(&p);
            let mut here = p.here as u64;
            for w in &p.wanted {
                let c = o.object(&w.blake3).ok_or("the device asks for a program this release does not name")?;
                let path = &files.iter().find(|(h, _)| h == &c.blake3).unwrap().1;
                let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
                if bytes.len() as u64 != c.size {
                    return Err(format!("{}: not the release's length for {}", path.display(), c.name));
                }
                // The device's word for where to go on from; past the program's length it is no word this tool takes.
                if w.got > c.size {
                    return Err(format!("the device says it holds A#{} bytes of {}, past its A#{}", w.got, c.name, c.size));
                }
                let mut at = w.got;
                for piece in bytes[at as usize..].chunks(door::UPDATE_PIECE) {
                    let held = door::update_program_piece(link, &c.blake3, at, piece).await.map_err(|e| e.to_string())?;
                    if held != at + piece.len() as u64 {
                        return Err(format!("the device holds A#{held} bytes of {} after a piece ending at A#{}", c.name, at + piece.len() as u64));
                    }
                    at = held;
                }
                here += 1;
                eprint!("\r  sent {} ({})   ", ferros_kist::system::programs_words(here, p.all as u64), c.name);
            }
            eprintln!();
        }
        Err(door::Error::Said(s)) if s == door::NO_PROGRAMS => println!("  {s}: the image goes alone; once it runs, the same command again brings the programs"),
        Err(e) => return Err(e.to_string()),
    }
    let mut at = 0u64;
    for piece in img.chunks(door::UPDATE_PIECE) {
        let held = door::update_piece(link, at, piece).await.map_err(|e| e.to_string())?;
        if held != at + piece.len() as u64 {
            return Err(format!("the device holds A#{held} bytes after a piece ending at A#{}", at + piece.len() as u64));
        }
        at = held;
        eprint!("\r  sent A#{} of A#{} MiB", at >> 20, o.size >> 20);
    }
    eprintln!();
    let s = door::update_state(link).await.map_err(|e| e.to_string())?;
    show(&s);
    if s.phase != phase::READY {
        return Err("the device did not take the image (its words above)".into());
    }
    println!("  the device: {}", door::update_ask(link).await.map_err(|e| e.to_string())?);
    println!("update: approve it on the device's attest screen (type the handle there); then `ferros-bridge update status`, and `ferros-bridge reboot` once it says written");
    Ok(())
}
