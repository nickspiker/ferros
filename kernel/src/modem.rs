//! The cellular modem's one kernel duty: the handover block, assembled at a real boot while ABL's device tree is still there. Everything else — the cold bring-up over PCIe ch0, the boot-channel download, the online service, the data call and its packets on `rmnet` — is the modem driver process (payloads/modem, since 2026-10-29: the owner's drivers-to-userspace plan), which reaches the CP through hardware, DMA and partition grants. docs/oracle/MODEM-BOOT-RECON.md has the protocol.

use alloc::vec::Vec;

/// The IPC region the CP and its driver share (zuma-rmem.dtsi), EL0-accessible for the driver (cachemap.rs `MODEM_WINDOWS`).
pub const IPC: usize = 0xEA40_0000;

fn rd(a: usize) -> u32 {
    unsafe { core::ptr::read_volatile(a as *const u32) }
}
fn wr8(a: usize, v: u8) {
    unsafe { core::ptr::write_volatile(a as *mut u8, v) }
}
fn rd8(a: usize) -> u8 {
    unsafe { core::ptr::read_volatile(a as *const u8) }
}

fn line(rep: &mut Vec<u8>, s: alloc::string::String) {
    rep.extend_from_slice(s.as_bytes());
}

// ---------------------------------------------------------------------------
// komodo's modem lines (zumapro-board-cp-s5400-sit.dtsi; bank places from pinctrl-gs.c `zumapro_pin_peric0`, `zumapro_pin_peric1`, `zumapro_pin_far`).
// On husky every line of the CP sits in two blocks the driver holds whole (gpio-hsi1, gpio-alive). On komodo eleven of them sit in three blocks shared with other parts (PERIC0: the touch controller's reset, the buses; PERIC1; the far alive bank), so the driver is not given those blocks: it reaches these pins and no others thru SYS_LINES.
// A bank is three words here: CON at +0 (4 bits a pin), DAT at +4 (1 bit a pin), PUD at +8 (4 bits a pin).

const GPP8: usize = 0x1084_0100;
const GPP12: usize = 0x1084_0180;
const GPP16: usize = 0x1084_0220;
const GPP21: usize = 0x10C4_0040;
const GPA5: usize = 0x154E_0000;

/// Each line: its bank, its pin, and whether the AP drives it (the CP's own lines are read only: their DAT bit is never written).
const KOMODO_LINES: [(usize, u32, bool); 11] = [
    // AP2CP_WAKEUP, DUMP_NOTI, AP_ACTIVE (the tree's pda_active), CP_WRST_N.
    (GPP16, 0, true),
    (GPP16, 1, true),
    (GPP16, 2, true),
    (GPP16, 3, true),
    // CP_PWR, NRESET.
    (GPP12, 2, true),
    (GPP12, 3, true),
    // PM_WRST_N.
    (GPP8, 3, true),
    // PARTIAL_RST_N.
    (GPP21, 6, true),
    // PS_HOLD, CP2AP_WAKEUP, PHONE_ACTIVE.
    (GPA5, 0, false),
    (GPA5, 1, false),
    (GPA5, 2, false),
];

/// One word of a modem line's bank on komodo (SYS_LINES): read whole, or written in the modem's own pins' bits alone, the rest of the word kept.
/// None for an address that is no CON, DAT or PUD word of a listed bank nor one of the wakeup line's three interrupt words, and on any other board.
/// Called under the kernel lock: the read and the write back are one step against the kernel's own writers of these banks.
pub fn line_word(addr: usize, write: Option<u32>) -> Option<u32> {
    if !crate::board::komodo() {
        return None;
    }
    // CP2AP_WAKEUP's external-interrupt words (gpa5-1; pinctrl-gs.c zumapro's far alive bank: gpa5 at EINT offset 0, the wakeup block's ECON G#700, EMASK G#900, EPEND G#A00): the pin's own bits alone. EPEND clears on a written 1, so only the pin's bit is ever written there, never the word read back.
    if let Some(k) = [GPA5 + 0x700, GPA5 + 0x900, GPA5 + 0xA00].iter().position(|&a| a == addr) {
        let mask: u32 = if k == 0 { 0xF << 4 } else { 1 << 1 };
        let old = rd(addr);
        if let Some(v) = write {
            let keep = if k == 2 { 0 } else { old & !mask };
            unsafe { core::ptr::write_volatile(addr as *mut u32, keep | v & mask) };
        }
        return Some(old);
    }
    let (bank, word) = (addr & !0x1F, addr & 0x1F);
    let mut mask = 0u32;
    let mut listed = false;
    for &(b, pin, driven) in KOMODO_LINES.iter() {
        if b != bank {
            continue;
        }
        listed = true;
        mask |= match word {
            0 | 8 => 0xF << (pin * 4),
            4 if driven => 1 << pin,
            _ => 0,
        };
    }
    if !listed || !matches!(word, 0 | 4 | 8) {
        return None;
    }
    let old = rd(addr);
    if let Some(v) = write {
        unsafe { core::ptr::write_volatile(addr as *mut u32, old & !mask | v & mask) };
    }
    Some(old)
}

// ---------------------------------------------------------------------------
// The handover block: `struct t_handover_block_info` (modem_prj.h 179-196), G#A1 bytes at ap2cp_handover_block_info (IPC+G#82C), which cbd fills before the boot (`update_handover_block_info`, decoded from cbd's own symbols 2026-10-29; both captures show its memcpy first of all). It tells the CP which board it is in, so it can pick its RF configuration. Layout and sources, for a normal boot of a user build:
//   G#00 version 1 · G#04 project_id = cdt[0] (platform) · G#08 revision = `hwinfo` from hardware_config.json · G#0C major_id = cdt[3] · G#10 minor_id = cdt[4] · G#14 modem_sku = cdt[6] · G#18 modem_hw = cdt[7] · G#1C cpinfo0 = 0 (set only for factory boot modes) · G#20 cpinfo1 = 0 (set only after an EFS clear) · G#24 cpinfo2 = /chosen/config/modem_flag · G#28 rf_sub = cdt[8] · G#2C rf_config = `rfid` from hardware_config.json, else /chosen/plat/rfid · G#30, G#34, G#38 reserved = cdt[1], cdt[2], cdt[5] · G#3C reserved = 0 (user build) · G#40, G#50 cpid = /chosen/config/imei1, imei2 (16 bytes each) · G#60 cpsig = /mnt/vendor/persist/modem/cpsha (64 bytes), then a NUL.
// cdt[] is the bootconfig's `androidboot.cdt_hwid`, read by cbd as "0x%04x%02x%02x%04x%02x%02x%02x%02x%04x%08x". husky's radio build carries no hardware_config.json (its /images/default holds modem.bin, uecap, pw_token_db and confpack), so cbd's lookup finds nothing: revision stays 0 and rf_config comes from the device tree, as here.
// The block is assembled in place at a real boot (`read_board`), while ABL's tree is still there: a RELOAD has no tree, and the IPC page keeps the block across reloads. cpsig is added by the driver's ROM stage, which reads persist. The two IMEIs are this phone's identity: they go from ABL's device tree to the CP's own memory and are never printed, logged or stored.

const HANDOVER: usize = IPC + 0x82C;
const HANDOVER_LEN: usize = 0xA1;

/// The bootconfig ABL appends to the initrd (slot.rs: the text, then its size and checksum, then "#BOOTCONFIG\n", ending at /chosen/linux,initrd-end).
fn bootconfig(dtb: &ferros_hal::dtb::Dtb) -> Option<&'static [u8]> {
    let prop = dtb.find_node_prop(b"chosen", b"linux,initrd-end")?;
    let end = if prop.data.len() >= 8 { prop.as_u64() } else { prop.as_u32().map(|v| v as u64) }? as usize;
    if end < 20 {
        return None;
    }
    let tail = unsafe { core::slice::from_raw_parts((end - 20) as *const u8, 20) };
    if &tail[8..] != b"#BOOTCONFIG\n" {
        return None;
    }
    let size = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]) as usize;
    // External data (ABL's): a size past the initrd's own end would read below it.
    if size == 0 || size > 64 * 1024 || size > end - 20 {
        return None;
    }
    Some(unsafe { core::slice::from_raw_parts((end - 20 - size) as *const u8, size) })
}

/// The last `key = value` in the bootconfig (`:=` overrides, last wins), quotes and spaces dropped.
pub(crate) fn bootconfig_value(text: &[u8], key: &[u8]) -> Option<Vec<u8>> {
    let at = text.windows(key.len()).rposition(|w| w == key)?;
    let line = &text[at + key.len()..];
    let line = &line[..line.iter().position(|&c| c == b'\n').unwrap_or(line.len())];
    let eq = line.iter().position(|&c| c == b'=')?;
    Some(line[eq + 1..].iter().filter(|&&c| c != b' ' && c != b'"').copied().collect())
}

fn hex_digit(c: u8) -> Option<u32> {
    (c as char).to_digit(16)
}

/// Assemble the handover block at IPC+G#82C from ABL's device tree and bootconfig (a real boot only). Every field cbd leaves at 0 on a normal boot is 0; cpsig is zero until the ROM stage fills it.
pub fn read_board(dtb_addr: u64) {
    let Some(dtb) = (unsafe { ferros_hal::dtb::Dtb::from_ptr(dtb_addr as *const u8) }) else {
        return;
    };
    let mut b = [0u8; HANDOVER_LEN];
    let mut put = |off: usize, v: u32| b[off..off + 4].copy_from_slice(&v.to_le_bytes());
    put(0x00, 1);
    if let Some(v) = bootconfig(&dtb).and_then(|t| bootconfig_value(t, b"androidboot.cdt_hwid")) {
        // "0x" then the ten fields at their fixed widths (cbd's sscanf format): 4 2 2 4 2 2 2 2 4 8 hex digits.
        let digits = v.strip_prefix(b"0x").unwrap_or(&v);
        let widths = [4usize, 2, 2, 4, 2, 2, 2, 2, 4, 8];
        if digits.len() == widths.iter().sum::<usize>() && digits.iter().all(|&c| hex_digit(c).is_some()) {
            let mut cdt = [0u32; 10];
            let mut at = 0;
            for (k, w) in widths.iter().enumerate() {
                cdt[k] = digits[at..at + w].iter().fold(0u32, |a, &c| a << 4 | hex_digit(c).unwrap());
                at += w;
            }
            for (off, k) in [(0x04, 0), (0x0C, 3), (0x10, 4), (0x14, 6), (0x18, 7), (0x28, 8), (0x30, 1), (0x34, 2), (0x38, 5)] {
                put(off, cdt[k]);
            }
        }
    }
    if let Some(v) = dtb.find_node_prop(b"plat", b"rfid").and_then(|p| p.as_u32()) {
        put(0x2C, v);
    }
    if let Some(p) = dtb.find_node_prop(b"config", b"modem_flag") {
        // fscanf "%x": optional spaces, an optional 0x, then hex digits up to the first other byte.
        let s = p.data.iter().skip_while(|&&c| c == b' ').copied().collect::<Vec<u8>>();
        let s = s.strip_prefix(b"0x").unwrap_or(&s);
        let n = s.iter().take_while(|&&c| hex_digit(c).is_some()).count();
        put(0x24, s[..n].iter().fold(0u32, |a, &c| a << 4 | hex_digit(c).unwrap()));
    }
    for (off, name) in [(0x40, b"imei1"), (0x50, b"imei2")] {
        if let Some(p) = dtb.find_node_prop(b"config", name) {
            // The property's length is ABL's; the block field is 16 bytes and cbd reads exactly 16, so a longer property is cut there and a shorter one zero-filled.
            let n = p.data.len().min(16);
            b[off..off + n].copy_from_slice(&p.data[..n]);
        }
    }
    for (i, &x) in b.iter().enumerate() {
        wr8(HANDOVER + i, x);
    }
    unsafe { core::arch::asm!("dsb sy") };
}

/// `diag modem hwcfg`: the handover block as it stands at IPC+G#82C — its board words in full, the IMEI and cpsig fields only as set or zero.
pub fn hwcfg(rep: &mut Vec<u8>) {
    let names = ["version", "project_id", "revision", "major_id", "minor_id", "modem_sku", "modem_hw", "cpinfo0", "cpinfo1", "cpinfo2", "rf_sub", "rf_config", "reserved0", "reserved1", "reserved2", "reserved3"];
    for (k, n) in names.iter().enumerate() {
        line(rep, alloc::format!("{n}: G#{:X}\n", rd(HANDOVER + 4 * k)));
    }
    let set = |off: usize, len: usize| (0..len).any(|i| rd8(HANDOVER + off + i) != 0);
    line(rep, alloc::format!("cpid 0, cpid 1, cpsig: {}, {}, {} (not shown)\n", ["zero", "set"][set(0x40, 16) as usize], ["zero", "set"][set(0x50, 16) as usize], ["zero", "set"][set(0x60, 64) as usize]));
}

/// ABL's bootconfig as it was at this boot (`keep_bootconfig`), for `diag bootconfig`: what the gate will key on to tell a recovery boot from a normal one (2026-11-01: AOSP passes androidboot.force_normal_boot=1 on a normal boot and leaves it out for recovery; checked on husky before the gate relies on it).
pub static mut BOOTCONFIG: Option<Vec<u8>> = None;

/// What ABL handed this boot about pKVM: each word of /chosen/bootargs and each bootconfig line that names kvm, " | " between them (empty when none). For the flash log at every boot (main.rs) and `diag bootconfig`, so a boot after a wipe can be set beside one before it (the owner's question, 2026-11-22: does Android's recovery wipe put pKVM back on, as `fastboot -w` does? docs/BOOT.md "Recovery requests from Android").
pub static mut KVM_SIGNS: Vec<u8> = Vec::new();

/// Keep a copy of ABL's bootconfig (a real boot only, while ABL's initrd is still in place), and the pKVM signs (`KVM_SIGNS`).
pub fn keep_bootconfig(dtb_addr: u64) {
    let Some(dtb) = (unsafe { ferros_hal::dtb::Dtb::from_ptr(dtb_addr as *const u8) }) else {
        return;
    };
    let t = bootconfig(&dtb);
    let mut signs = Vec::new();
    let args = dtb.find_node_prop(b"chosen", b"bootargs").map(|p| p.data);
    let words = args.into_iter().flat_map(|a| a.split(|&c| c == b' ' || c == 0));
    let lines = t.into_iter().flat_map(|t| t.split(|&c| c == b'\n'));
    for w in words.chain(lines).filter(|w| w.windows(3).any(|k| k.eq_ignore_ascii_case(b"kvm"))) {
        if !signs.is_empty() {
            signs.extend_from_slice(b" | ");
        }
        signs.extend_from_slice(w);
    }
    unsafe { KVM_SIGNS = signs };
    if let Some(t) = t {
        crate::bootlock::read(t);
        unsafe { BOOTCONFIG = Some(Vec::from(t)) };
    }
}
