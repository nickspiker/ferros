//! `update`: the A/B updater thru the install door (the kernel's update.rs, docs/FLASHER.md "Updating while locked" (a)), answered by a production build too and on an installed device: a signed release and its boot image handed over, the device's check, its person's approve on the attest screen, then a restart. The installer's library has the same station (tools/flash update.rs) for its window.
//! - `update <release.vsf> <boot.img>`: checked here as the kernel checks it (ferros_kist::update: the ferros key, this board's boot image, its AVB footer), offered (Write [8]), sent a MiB a piece (Write [9]; the last one answered after the device's own check), then the approve asked (Exec [10]). The person types their handle on the device's attest screen; the device writes the other slot, reads it back and switches. Then `update status`, and `reboot` once it says written.
//! - `update status`: the update's state (Read [11]).
//! - `update drop`: the stage dropped (Exec [12]).

use crate::usb::UsbLink;
use ferros_link::door::{self, phase, UpdateState};

fn usage() -> ! {
    eprintln!("Usage: ferros-bridge update <release.vsf> <boot.img> | status | drop");
    eprintln!("  <release.vsf> <boot.img>  the release (signed by the ferros key) and this board's whole boot partition image, checked here, sent, checked by the device, its approve asked on the device's attest screen");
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

pub async fn cmd(args: &[String]) {
    let link = match UsbLink::open().await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let r = match args {
        [s] if s == "status" => door::update_state(&link).await.map(|s| show(&s)).map_err(|e| e.to_string()),
        [s] if s == "drop" => door::update_drop(&link).await.map(|_| println!("update: dropped")).map_err(|e| e.to_string()),
        [release, image] => send(&link, release, image).await,
        _ => usage(),
    };
    if let Err(e) = r {
        eprintln!("update: {e}");
        std::process::exit(1);
    }
}

async fn send(link: &UsbLink, release: &str, image: &str) -> Result<(), String> {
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
    println!("update: release {} for {board}, boot image A#{} bytes, rollback index A#{} at location A#{}; checked here", commit(&o.commit), o.size, rb.index, rb.location);
    println!("  the device: {}", door::update_offer(link, &doc).await.map_err(|e| e.to_string())?);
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
