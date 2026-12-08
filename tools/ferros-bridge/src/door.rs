//! `door`: the install door (ferros_kernel install.rs, docs/FLASHER.md "The install door"), the ops an installer uses on a device that is not yet installed, for trying them from the bench.
//! The installer's own client is tools/flash's; this is the same wire (ferros_cable::command::caps::DOOR), answered [status][...]: 0 done, 1 the door is shut, 2 refused, 3 malformed, 4 the flash refused.

use crate::usb::UsbLink;
use std::io::Write;

/// Blocks a partition read takes a command: the kernel's most (install.rs `READ_MOST`).
const PER_READ: u64 = 1 << 8;
const BLOCK: u64 = 1 << 12;

async fn call(link: &UsbLink, op: ferros_cable::Op, params: &[u8]) -> Result<Vec<u8>, String> {
    let cmd = crate::build_cmd(ferros_cable::command::caps::DOOR, op, params);
    let c = crate::pt_send(link, &cmd).await?;
    if !c.success {
        return Err("the device refused the command".into());
    }
    let r = crate::pt_recv(link).await?;
    match r.first() {
        Some(0) => Ok(r[1..].to_vec()),
        Some(&s) => Err(format!("status A#{s}: {}", String::from_utf8_lossy(&r[1..]))),
        None => Err("an empty answer".into()),
    }
}

fn usage() -> ! {
    eprintln!("Usage: ferros-bridge door state | find <name> | read <name> <out> | gpt <head-out> <tail-out> | carve-check <head> <tail> | carve-write <head> <tail> | uncarve-check <head> <tail> | uncarve-write <head> <tail> | seal <capsule> | procs | threads");
    eprintln!("  state        the door's state (open or shut, and why)");
    eprintln!("  find         a partition by name: LU, first and last LBA");
    eprintln!("  read         a whole partition by name into <out>, A#256 blocks a command");
    eprintln!("  gpt          LU 0's GPT ends: <head-out> LBA 0 to the first usable, <tail-out> past the last usable to the backup header");
    eprintln!("  carve-check  a carved table (the two ends, as gpt writes them) checked by the kernel, nothing written");
    eprintln!("  carve-write  the same, then written, read back, the new partition's fresh regions zeroed (a device that is not installed only)");
    eprintln!("  uncarve-check  an uncarved table (ferros gone, userdata to the end: ferros-flash uncarve) checked by the kernel, nothing written");
    eprintln!("  uncarve-write  the same, then written and read back; the ferros partition is userdata's from then on (the bootloader and Google's wipe next)");
    eprintln!("  seal         a masked capsule installed: its seal into the vault's sealed list");
    eprintln!("  procs        the processes, as the typed records an installer reads (state, kist, name)");
    eprintln!("  threads      the processes and their threads, in words");
    std::process::exit(1);
}

pub async fn cmd(args: &[String]) {
    let Some(sub) = args.first() else { usage() };
    let link = match UsbLink::open().await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let r = match (sub.as_str(), args.len()) {
        ("state", 1) => state(&link).await,
        ("find", 2) => find(&link, &args[1]).await.map(|(lu, f, l)| println!("{} LU A#{lu} LBA A#{f}..=A#{l} A#{} KiB", args[1], (l + 1 - f) * BLOCK >> 10)),
        ("read", 3) => read(&link, &args[1], &args[2]).await,
        ("gpt", 3) => gpt(&link, &args[1], &args[2]).await,
        ("carve-check", 3) => carve(&link, &args[1], &args[2], 0).await,
        ("carve-write", 3) => carve(&link, &args[1], &args[2], 1).await,
        ("uncarve-check", 3) => carve(&link, &args[1], &args[2], 2).await,
        ("uncarve-write", 3) => carve(&link, &args[1], &args[2], 3).await,
        ("seal", 2) => seal(&link, &args[1]).await,
        ("threads", 1) => call(&link, ferros_cable::Op::Read, &[7]).await.map(|t| print!("{}", String::from_utf8_lossy(&t))),
        ("procs", 1) => procs(&link).await,
        _ => usage(),
    };
    if let Err(e) = r {
        eprintln!("door {sub}: {e}");
        std::process::exit(1);
    }
}

async fn state(link: &UsbLink) -> Result<(), String> {
    let cmd = crate::build_cmd(ferros_cable::command::caps::DOOR, ferros_cable::Op::Read, &[0]);
    let c = crate::pt_send(link, &cmd).await?;
    if !c.success {
        return Err("the device refused the command".into());
    }
    let r = crate::pt_recv(link).await?;
    if r.len() < 2 {
        return Err(format!("an answer of A#{} bytes: a kernel without the door answers otherwise ({})", r.len(), String::from_utf8_lossy(&r)));
    }
    let b = r[1];
    let board = match b >> 4 & 3 {
        1 => "husky",
        2 => "akita",
        _ => "an unnamed board",
    };
    println!("{} ({}); {board}; ferros partition {}, vault {}, init {}{}", if r[0] == 0 { "open" } else { "shut" }, String::from_utf8_lossy(&r[2..]), b & 1, b >> 1 & 1, b >> 2 & 1, if b & 8 != 0 { ", the development override" } else { "" });
    Ok(())
}

async fn find(link: &UsbLink, name: &str) -> Result<(u8, u64, u64), String> {
    let mut p = vec![1u8];
    p.extend_from_slice(name.as_bytes());
    let r = call(link, ferros_cable::Op::Read, &p).await?;
    if r.len() != 17 {
        return Err(format!("an answer of A#{} bytes", r.len()));
    }
    Ok((r[0], u64::from_le_bytes(r[1..9].try_into().unwrap()), u64::from_le_bytes(r[9..17].try_into().unwrap())))
}

async fn read(link: &UsbLink, name: &str, out: &str) -> Result<(), String> {
    let (lu, first, last) = find(link, name).await?;
    let total = last + 1 - first;
    let mut f = std::io::BufWriter::new(std::fs::File::create(out).map_err(|e| format!("{out}: {e}"))?);
    let t0 = std::time::Instant::now();
    let mut at = 0u64;
    while at < total {
        let n = PER_READ.min(total - at);
        let mut p = vec![2u8];
        p.extend_from_slice(&at.to_le_bytes());
        p.extend_from_slice(&(n as u32).to_le_bytes());
        p.extend_from_slice(name.as_bytes());
        let b = call(link, ferros_cable::Op::Read, &p).await?;
        if b.len() as u64 != n * BLOCK {
            return Err(format!("A#{} bytes for A#{n} blocks", b.len()));
        }
        f.write_all(&b).map_err(|e| format!("{out}: {e}"))?;
        at += n;
        eprint!("\r  A#{at} of A#{total} blocks, A#{} s ", t0.elapsed().as_secs());
    }
    eprintln!();
    f.flush().map_err(|e| format!("{out}: {e}"))?;
    let bytes = std::fs::read(out).map_err(|e| format!("{out}: {e}"))?;
    println!("{name} LU A#{lu} LBA A#{first}..=A#{last} A#{} bytes in A#{} ms, blake3 {}", bytes.len(), t0.elapsed().as_millis(), blake3::hash(&bytes).to_hex());
    Ok(())
}

async fn gpt(link: &UsbLink, head_out: &str, tail_out: &str) -> Result<(), String> {
    let r = call(link, ferros_cable::Op::Read, &[3]).await?;
    if r.len() < 12 {
        return Err("a short answer".into());
    }
    let hn = u32::from_le_bytes(r[0..4].try_into().unwrap()) as usize * BLOCK as usize;
    let tail_lba = u64::from_le_bytes(r[4..12].try_into().unwrap());
    let body = &r[12..];
    if body.len() < hn {
        return Err("the head is cut short".into());
    }
    std::fs::write(head_out, &body[..hn]).map_err(|e| format!("{head_out}: {e}"))?;
    std::fs::write(tail_out, &body[hn..]).map_err(|e| format!("{tail_out}: {e}"))?;
    println!("LU 0 GPT: head LBA A#0..=A#{} (A#{hn} bytes, blake3 {}), tail LBA A#{tail_lba}.. (A#{} bytes, blake3 {})", hn as u64 / BLOCK - 1, blake3::hash(&body[..hn]).to_hex(), body.len() - hn, blake3::hash(&body[hn..]).to_hex());
    Ok(())
}

/// Write [4][mode][head blocks u32][head][tail]: mode 0 a carve checked, 1 written; 2 an uncarve checked, 3 written (the kernel's install.rs).
async fn carve(link: &UsbLink, head: &str, tail: &str, mode: u8) -> Result<(), String> {
    let h = std::fs::read(head).map_err(|e| format!("{head}: {e}"))?;
    let t = std::fs::read(tail).map_err(|e| format!("{tail}: {e}"))?;
    let mut p = vec![4u8, mode];
    p.extend_from_slice(&((h.len() as u64 / BLOCK) as u32).to_le_bytes());
    p.extend_from_slice(&h);
    p.extend_from_slice(&t);
    let r = call(link, ferros_cable::Op::Write, &p).await?;
    println!("{}", String::from_utf8_lossy(&r));
    Ok(())
}

async fn procs(link: &UsbLink) -> Result<(), String> {
    let r = call(link, ferros_cable::Op::Read, &[6]).await?;
    let mut at = 0usize;
    while at < r.len() {
        // WHY each check: the device's answer (external input).
        if at + 3 > r.len() || at + 3 + r[at + 2] as usize > r.len() {
            return Err("a record cut short".into());
        }
        let (state, flags, n) = (r[at], r[at + 1], r[at + 2] as usize);
        let state = ["alive", "running", "ending", "held"].get(state as usize).copied().unwrap_or("?");
        println!("{:<12} {state}{}", String::from_utf8_lossy(&r[at + 3..at + 3 + n]), if flags & 1 != 0 { " (a kist)" } else { "" });
        at += 3 + n;
    }
    Ok(())
}

async fn seal(link: &UsbLink, path: &str) -> Result<(), String> {
    let c = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let mut p = vec![5u8];
    p.extend_from_slice(&c);
    let r = call(link, ferros_cable::Op::Exec, &p).await?;
    println!("sealed: {}", r.iter().map(|b| format!("{b:02x}")).collect::<String>());
    Ok(())
}
