//! The install door (docs/FLASHER.md "The installer", station 3; the kernel's install.rs): what an installer asks of a device running ferros that is not yet installed (no `ferros` partition, or a vault with no `init`), answered by a production build too and refused once the device is installed.
//! The wire is the kernel's capability `ferros.install.door` (ferros_pt caps::DOOR), every answer [status][...]: 0 done, 1 the door is shut, 2 refused (words), 3 a request not as the kernel takes it, 4 the flash refused. While the door is open the store capability's put, get and remove are answered too. One function an operation.

use crate::pt;
use crate::usb::UsbLink;
use ferros_pt::command::caps;
use ferros_pt::Op;

/// The door's capability name (its hash is the command's capability: ferros_pt `dev_cap`).
pub const DOOR: &[u8] = b"ferros.install.door";
/// A UFS logical block (husky and akita: 4 KiB).
pub const BLOCK: usize = 1 << 12;
/// Blocks a partition read takes a command: the kernel's most (install.rs `READ_MOST`).
pub const PER_READ: u64 = 1 << 8;

/// What the door answered, by its status byte.
fn answer(r: &[u8]) -> Result<Vec<u8>, String> {
    match r.first() {
        Some(0) => Ok(r[1..].to_vec()),
        Some(1) => Err(format!("the install door is shut: this device is installed ({})", String::from_utf8_lossy(&r[1..]))),
        Some(2) => Err(format!("refused: {}", String::from_utf8_lossy(&r[1..]))),
        Some(3) => Err("the device does not take the request as sent (an older or newer door)".into()),
        Some(4) => Err(format!("the flash refused: {}", String::from_utf8_lossy(&r[1..]))),
        Some(s) => Err(format!("status A#{s}: {}", String::from_utf8_lossy(&r[1..]))),
        None => Err("an empty answer".into()),
    }
}

async fn call(link: &UsbLink, op: Op, params: &[u8]) -> Result<Vec<u8>, String> {
    answer(&pt::call_held(link, &pt::command(DOOR, op, params)).await?)
}

/// The door's state: whether it is open, and why (the device's own words).
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub open: bool,
    pub ferros_partition: bool,
    pub vault: bool,
    pub init: bool,
    /// A development build's override (the door open on an installed device).
    pub development: bool,
    pub words: String,
}

pub fn parse_state(r: &[u8]) -> Result<State, String> {
    if r.len() < 2 {
        return Err(format!("an answer of A#{} bytes: a kernel without the install door", r.len()));
    }
    let b = r[1];
    Ok(State { open: r[0] == 0, ferros_partition: b & 1 != 0, vault: b & 2 != 0, init: b & 4 != 0, development: b & 8 != 0, words: String::from_utf8_lossy(&r[2..]).into_owned() })
}

/// Read [0]: answered whatever the door's state.
pub async fn state(link: &UsbLink) -> Result<State, String> {
    parse_state(&pt::call_held(link, &pt::command(DOOR, Op::Read, &[0])).await?)
}

/// Read [1][name]: a partition by its GPT name, on any LU: (LU, first LBA, last LBA).
pub async fn find(link: &UsbLink, name: &str) -> Result<(u8, u64, u64), String> {
    let mut p = vec![1u8];
    p.extend_from_slice(name.as_bytes());
    let r = call(link, Op::Read, &p).await.map_err(|e| format!("{name}: {e}"))?;
    if r.len() != 17 {
        return Err(format!("{name}: an answer of A#{} bytes", r.len()));
    }
    Ok((r[0], u64::from_le_bytes(r[1..9].try_into().unwrap()), u64::from_le_bytes(r[9..17].try_into().unwrap())))
}

/// Read [2][first u64][blocks u32][name], `PER_READ` blocks a command: a partition whole; `progress(done, total)` in blocks.
pub async fn read_part(link: &UsbLink, name: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, String> {
    let (_, first, last) = find(link, name).await?;
    let total = last + 1 - first;
    let mut out = Vec::with_capacity(total as usize * BLOCK);
    let mut at = 0u64;
    while at < total {
        let n = PER_READ.min(total - at);
        let mut p = vec![2u8];
        p.extend_from_slice(&at.to_le_bytes());
        p.extend_from_slice(&(n as u32).to_le_bytes());
        p.extend_from_slice(name.as_bytes());
        let b = call(link, Op::Read, &p).await.map_err(|e| format!("{name} block A#{at}: {e}"))?;
        if b.len() != n as usize * BLOCK {
            return Err(format!("{name} block A#{at}: A#{} bytes for A#{n} blocks", b.len()));
        }
        out.extend_from_slice(&b);
        at += n;
        progress(at, total);
    }
    Ok(out)
}

/// Read [3]'s answer: LU 0's GPT as (head from LBA 0 to the first usable, tail past the last usable to the backup header, the tail's first LBA).
pub fn parse_gpt(r: &[u8]) -> Result<(Vec<u8>, Vec<u8>, u64), String> {
    if r.len() < 12 {
        return Err("a short GPT answer".into());
    }
    let hn = u32::from_le_bytes(r[0..4].try_into().unwrap()) as usize * BLOCK;
    let tail_lba = u64::from_le_bytes(r[4..12].try_into().unwrap());
    let body = &r[12..];
    if body.len() < hn || (body.len() - hn) % BLOCK != 0 {
        return Err("the GPT answer is cut short".into());
    }
    Ok((body[..hn].to_vec(), body[hn..].to_vec(), tail_lba))
}

pub async fn read_gpt(link: &UsbLink) -> Result<(Vec<u8>, Vec<u8>, u64), String> {
    parse_gpt(&call(link, Op::Read, &[3]).await?)
}

/// Write [4][mode][head blocks u32][head][tail]: the carved LU 0 table (the same two ends Read [3] gives) checked by the kernel against the flash's, and with `write` written, read back and the new partition's fresh regions zeroed. The device's words on success.
pub async fn carve(link: &UsbLink, head: &[u8], tail: &[u8], write: bool) -> Result<String, String> {
    let mut p = vec![4u8, write as u8];
    p.extend_from_slice(&((head.len() / BLOCK) as u32).to_le_bytes());
    p.extend_from_slice(head);
    p.extend_from_slice(tail);
    call(link, Op::Write, &p).await.map(|w| String::from_utf8_lossy(&w).into_owned())
}

/// Exec [5][capsule]: a masked capsule installed (the gate and the sandbox checker once, its seal into the vault's `sealed` list); its seal.
pub async fn seal(link: &UsbLink, capsule: &[u8]) -> Result<[u8; 32], String> {
    let mut p = vec![5u8];
    p.extend_from_slice(capsule);
    let r = call(link, Op::Exec, &p).await?;
    r.as_slice().try_into().map_err(|_| format!("a seal of A#{} bytes", r.len()))
}

/// Read [6]: the processes and their threads, in the device's words.
pub async fn threads(link: &UsbLink) -> Result<String, String> {
    call(link, Op::Read, &[6]).await.map(|w| String::from_utf8_lossy(&w).into_owned())
}

/// The store's answer: 0 done, 1 not found, else the vault's refusal.
fn store_status(r: &[u8]) -> Result<bool, String> {
    match r.first().copied() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        Some(s) => {
            let what = match s {
                2 => "vault error",
                3 => "bad request",
                4 => "no vault open on the device",
                5 => "refused: over 3 MiB",
                _ => "unknown status",
            };
            Err(if r.len() > 1 { format!("{what}: {}", String::from_utf8_lossy(&r[1..])) } else { what.to_string() })
        }
        None => Err("an empty answer".into()),
    }
}

/// A vault value by its key (a capsule is stored as one, under its process's name).
pub async fn put(link: &UsbLink, key: &str, value: &[u8]) -> Result<(), String> {
    let k = key.as_bytes();
    let mut p = Vec::with_capacity(2 + k.len() + value.len());
    p.extend_from_slice(&(k.len() as u16).to_be_bytes());
    p.extend_from_slice(k);
    p.extend_from_slice(value);
    let r = pt::call_held(link, &pt::command(caps::STORE, Op::Write, &p)).await?;
    match store_status(&r) {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!("{key}: not found")),
        Err(e) => Err(format!("{key}: {e}")),
    }
}

/// A vault value by its key; None when there is none.
pub async fn get(link: &UsbLink, key: &str) -> Result<Option<Vec<u8>>, String> {
    let r = pt::call_held(link, &pt::command(caps::STORE, Op::Read, key.as_bytes())).await?;
    match store_status(&r).map_err(|e| format!("{key}: {e}"))? {
        true => Ok(Some(r[1..].to_vec())),
        false => Ok(None),
    }
}

/// A vault value removed; false when there was none.
pub async fn remove(link: &UsbLink, key: &str) -> Result<bool, String> {
    let r = pt::call_held(link, &pt::command(caps::STORE, Op::Exec, key.as_bytes())).await?;
    store_status(&r).map_err(|e| format!("{key}: {e}"))
}

/// A plain restart (mode 0), open in production. The device drops off the bus as it goes, so a pipe that breaks after the request is the request taken.
pub async fn reboot(link: &UsbLink) -> Result<(), String> {
    reboot_mode(link, 0).await
}

/// A restart into the bootloader (mode 1), for the lock request.
pub async fn reboot_bootloader(link: &UsbLink) -> Result<(), String> {
    reboot_mode(link, 1).await
}

async fn reboot_mode(link: &UsbLink, mode: u8) -> Result<(), String> {
    match pt::send(link, &pt::command(caps::REBOOT, Op::Exec, &[mode])).await {
        Ok(_) => Ok(()),
        Err(e) if e.contains("recv") || e.contains("transfer") || e.contains("Timeout") => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        assert_eq!(answer(&[0, 7]), Ok(vec![7]));
        assert!(answer(&[1]).unwrap_err().contains("shut"));
        assert!(answer(&[2, b'n', b'o']).unwrap_err().contains("refused: no"));
        assert!(answer(&[]).is_err());
        assert_eq!(store_status(&[0]), Ok(true));
        assert_eq!(store_status(&[1]), Ok(false));
        assert!(store_status(&[2, b'x']).unwrap_err().contains("vault error: x"));
    }

    #[test]
    fn state_and_gpt() {
        let s = parse_state(&[0, 0b0110, b'o', b'k']).unwrap();
        assert_eq!((s.open, s.ferros_partition, s.vault, s.init, s.development, s.words.as_str()), (true, false, true, true, false, "ok"));
        assert!(parse_state(&[0]).is_err());
        let mut r = 2u32.to_le_bytes().to_vec();
        r.extend_from_slice(&1000u64.to_le_bytes());
        r.extend_from_slice(&vec![1u8; 2 * BLOCK]);
        r.extend_from_slice(&vec![2u8; BLOCK]);
        let (h, t, lba) = parse_gpt(&r).unwrap();
        assert_eq!((h.len(), t.len(), lba), (2 * BLOCK, BLOCK, 1000));
        assert!(parse_gpt(&r[..r.len() - 1]).is_err());
    }
}
