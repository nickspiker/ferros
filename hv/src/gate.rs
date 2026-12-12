//! The boot gate in the hv (BOOT.md "Dual Boot"): ABL has prepared Android completely (kernel, ramdisks, bootconfig, DTB, and the secure world's boot state, which only the bootloader can set), and before Linux runs the hv asks.
//!
//! Who starts Android (owner, 2026-11-21): only ferros, by a reboot it triggers once the attested identity chose Android, that once ("start Android now" on the settings' Android page, or `diag android`; the standing "Start into" setting went on 2026-12-12, owner: "ferros should always be default"). The hv goes on into Linux only on ferros's one-shot word (ANDROID_ONCE, or RECOVERY_ONCE for a recovery boot), in a page Android cannot write (main.rs `stage2_protect`); every other boot is ferros, or fastboot when no ferros is packed (`ask`).
//! Screen (FERROS_GATE_CHOOSER=1 development builds only, since 2026-12-03; no build shows it otherwise): ABL's splash surface, saved first, then black with a green triangle at the power key and a Google-coloured chevron at volume down (the same picture as ferros's own gate, ready.rs). No words: nothing here can know the person's language (owner, 2026-10-27: "wordless").
//! Keys (development builds): power = ferros; volume down = Android, by way of ferros (it leaves ANDROID_ONCE and resets); volume up = hold (cancels the one-second auto-choice); both volume keys = the kill chord.
//! Android: the screen is left as ABL left it (the word is answered with nothing shown), and the hv carries on to Linux as before. ferros: the cold ferros image packed at the end of the boot blob is copied to its link address and entered at EL2 with ABL's DTB, the way ABL would; a marker in the hv's report page tells it the gate has been answered so it doesn't ask again.

use core::arch::asm;
use core::ptr::{read_volatile, write_volatile};


#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Android,
    Ferros,
}

fn rd(a: usize) -> u32 {
    unsafe { read_volatile(a as *const u32) }
}
fn wr(a: usize, v: u32) {
    unsafe { write_volatile(a as *mut u32, v) }
}
fn now() -> u64 {
    let t: u64;
    unsafe { asm!("mrs {t}, cntpct_el0", t = out(reg) t) };
    t
}
fn freq() -> u64 {
    let f: u64;
    unsafe { asm!("mrs {f}, cntfrq_el0", f = out(reg) f) };
    f
}

/// The packed ferros image: at Linux's entry + its image_size rounded up to 2 MiB (tools/husky-hv.sh), a 4 KiB header {"FERROSGT", u64 length} and the flat image after it.
const LINUX_ENTRY: usize = 0x8020_0000;
const FERROS_LINK: usize = 0x8008_0000;
const FERROS_MAGIC: &[u8; 8] = b"FERROSGT";
/// In the hv's report page: "gate answered, ferros" for ferros's ready.rs; ferros clears it.
pub const GATE_MARK_ADDR: usize = crate::HV_BASE as usize + 0x3FF_FF10;
pub const GATE_MARK: u64 = 0x4741_5445_464F_5252; // "GATEFORR"
/// In the ramoops result block, the end of its first page (the hv report page at G#A_FFFF_0000 does not survive a PSCI reset; this block does, measured 2026-10-21): ferros leaves this word before resetting when the attested identity chose Android (kernel service.rs `ANDROID_REQ`: "start Android now", `diag android` with a person present; or a development gate's volume down), so the next gate answers "Android" by itself, once, with the screen untouched. It is the only way into Android (`ask`).
pub const ANDROID_ONCE_ADDR: usize = 0xFD60_0FF8;
pub const ANDROID_ONCE: u64 = 0x414E_4452_4F49_4431; // "ANDROID1"
/// The word before it: ferros asked for a recovery boot (`diag recovery`; later its attest-gated setting). Without it a recovery boot (Android's sideload and rescue, the way round the reflash lock) goes to ferros instead (owner, 2026-11-01: no reflash without the handle). Taken once, as ANDROID_ONCE is.
pub const RECOVERY_ONCE_ADDR: usize = 0xFD60_0FF0;
pub const RECOVERY_ONCE: u64 = 0x5245_434F_5645_5231; // "RECOVER1"
/// The word before that: the hv core's power + volume up chord under Android (FERROS_HV_CORE) left it before resetting. The gate goes straight to ferros without asking (the keys may still be held), taken once (telemetry how = 5).
pub const FERROS_ONCE_ADDR: usize = 0xFD60_0FE8;
pub const FERROS_ONCE: u64 = 0x4645_5252_4F53_5F31; // "FERROS_1"
/// Where ABL's splash pixels wait while the gate is on screen: inside the hv's own reservation, above its code and stacks.
const SPLASH_SAVE: usize = crate::HV_BASE as usize + 0x100_0000;
const SPLASH_SAVE_MAX: usize = 0x200_0000;

/// The packed ferros image, if this boot image carries one: (address, length).
pub fn ferros_image() -> Option<(usize, usize)> {
    let image_size = unsafe { read_volatile((LINUX_ENTRY + 16) as *const u64) } as usize;
    if image_size == 0 || image_size > 0x400_0000 {
        return None;
    }
    let chunk = LINUX_ENTRY + ((image_size + 0x1F_FFFF) & !0x1F_FFFF);
    let magic = unsafe { read_volatile(chunk as *const [u8; 8]) };
    let len = unsafe { read_volatile((chunk + 8) as *const u64) } as usize;
    if &magic != FERROS_MAGIC || len == 0 || len > 0x100_0000 {
        return None;
    }
    Some((chunk + 0x1000, len))
}

// ---- the panel (the subset of kernel/src/display.rs a cold, untranslated DPU needs) ----
const DECON0: usize = 0x1947_0000;
const DECON_WINCON: usize = 0x194A_0000;
const DECON_WIN: usize = 0x1948_0000;
const FRAME_COUNT: usize = 0x0004;
const TRIG_CON: usize = 0x0030;
const HW_TRIG_EN: u32 = 1 << 0;
const HW_TRIG_MASK_DECON: u32 = 1 << 4;
const SHD_REG_UP_REQ: usize = 0x0050;
const SHD_REG_UP_REQ_GLOBAL: u32 = 1 << 31;
const SHD_REG_UP_REQ_CMP: u32 = 1 << 20;
const RDMA_IN_CTRL_0: usize = 0x0008;
const IDMA_IMG_FORMAT_MASK: u32 = 0x3F << 8;
const IDMA_IMG_FORMAT_BGRX8888: u32 = 4 << 8;
const IDMA_ROT_MASK: u32 = 0x7 << 4;
const IDMA_COMP_MASK: u32 = 0xF;
const RDMA_SRC_WIDTH: usize = 0x0010;
const RDMA_SRC_OFFSET: usize = 0x0018;
const RDMA_IMG_SIZE: usize = 0x001C;
const RDMA_BASEADDR_P0: usize = 0x0040;
const DECON_V7_6: u32 = 0x0706_0000;

fn dpp(ch: u32) -> Option<(usize, usize)> {
    match ch {
        0..=6 => Some((0x1990_0000 + ch as usize * 0x1000, 0x1984_0000)),
        8..=14 => Some((0x19D0_0000 + (ch as usize - 8) * 0x1000, 0x19C4_0000)),
        _ => None,
    }
}

fn priv_read(addr: u64) -> u64 {
    let r: u64;
    unsafe {
        asm!("smc #0", inout("x0") 0x8200_0504u64 => r, inout("x1") addr => _, inout("x2") 0u64 => _, inout("x3") 0u64 => _,
            out("x4") _, out("x5") _, out("x6") _, out("x7") _, out("x8") _, out("x9") _, out("x10") _, out("x11") _, out("x12") _, out("x13") _, out("x14") _, out("x15") _, out("x16") _, out("x17") _);
    }
    r
}

/// What the gate changed, to put back for Android.
struct Panel {
    fb: usize,
    width: usize,
    height: usize,
    stride: usize,
    dpp: usize,
    in_ctrl: u32,
    off_mask: u32,
    up: u32,
    trig: u32,
    saved: bool,
}

/// Take ABL's base layer as ferros's display.adopt does on a cold boot (DPU powered, DECON v7.6, a full-screen unscaled window, translation off), save its pixels, switch it to BGRX8888 with every other window off. None = leave the screen alone (the gate still works by keys).
fn adopt() -> Option<Panel> {
    if [0x1546_1D00u64, 0x1546_1D80, 0x1546_1E00].iter().any(|&a| priv_read(a) != 1) {
        return None;
    }
    if rd(DECON0) != DECON_V7_6 {
        return None;
    }
    let (mut enabled, mut screen_end) = (0u32, 0u32);
    for w in 0..8 {
        if rd(DECON_WINCON + w * 0x1000) & 1 == 1 {
            enabled |= 1 << w;
            let end = rd(DECON_WIN + w * 0x1000 + 0x10);
            if (end & 0x3FFF) >= (screen_end & 0x3FFF) && (end >> 16) >= (screen_end >> 16) {
                screen_end = end;
            }
        }
    }
    let mut base = None;
    for w in 0..8 {
        if enabled & (1 << w) == 0 {
            continue;
        }
        let ch = (rd(DECON_WINCON + w * 0x1000) >> 4) & 0xF;
        let (start, end) = (rd(DECON_WIN + w * 0x1000 + 0xC), rd(DECON_WIN + w * 0x1000 + 0x10));
        if let Some((b, mmu)) = dpp(ch) {
            let img = rd(b + RDMA_IMG_SIZE);
            let unscaled = (img & 0xFFFF) == (end & 0x3FFF) + 1 && (img >> 16) == ((end >> 16) & 0x3FFF) + 1;
            if start == 0 && end == screen_end && unscaled && rd(mmu + 0x8000) & 1 == 0 {
                base = Some((w, b));
                break;
            }
        }
    }
    let (win, dpp_base) = base?;
    let img = rd(dpp_base + RDMA_IMG_SIZE);
    let (width, height) = ((img & 0xFFFF) as usize, (img >> 16) as usize);
    let stride = rd(dpp_base + RDMA_SRC_WIDTH) as usize;
    let src_off = rd(dpp_base + RDMA_SRC_OFFSET);
    if stride < width || width == 0 || height == 0 {
        return None;
    }
    let first_px = ((src_off >> 16) as usize) * stride + (src_off & 0xFFFF) as usize;
    let fb = rd(dpp_base + RDMA_BASEADDR_P0) as usize + first_px * 4;
    let bytes = stride * height * 4;
    let saved = bytes <= SPLASH_SAVE_MAX;
    if saved {
        copy(fb, SPLASH_SAVE, bytes);
    }
    let in_ctrl = rd(dpp_base + RDMA_IN_CTRL_0);
    let off_mask = enabled & !(1 << win);
    let mut p = Panel { fb, width, height, stride, dpp: dpp_base, in_ctrl, off_mask, up: SHD_REG_UP_REQ_GLOBAL | SHD_REG_UP_REQ_CMP | (1 << win) | off_mask, trig: rd(DECON0 + TRIG_CON), saved };
    for i in 0..stride * height {
        wr(fb + i * 4, 0);
    }
    wr(dpp_base + RDMA_IN_CTRL_0, (in_ctrl & !(IDMA_IMG_FORMAT_MASK | IDMA_ROT_MASK | IDMA_COMP_MASK)) | IDMA_IMG_FORMAT_BGRX8888);
    for w in 0..8 {
        if off_mask & (1 << w) != 0 {
            let a = DECON_WINCON + w * 0x1000;
            wr(a, rd(a) & !1);
        }
    }
    Some(p)
}

/// 16-byte copy (the hv's MMU is off: Device accesses, so pairs).
fn copy(src: usize, dst: usize, bytes: usize) {
    let mut o = 0;
    while o + 16 <= bytes {
        unsafe {
            asm!("ldp {a}, {b}, [{s}]", "stp {a}, {b}, [{d}]", s = in(reg) src + o, d = in(reg) dst + o, a = out(reg) _, b = out(reg) _);
        }
        o += 16;
    }
    unsafe { asm!("dsb sy") };
}

/// One frame: shadow update, unmask the hardware trigger, wait for FRAME_COUNT to move (at most 1/4 s), mask it again (display.rs `present`).
fn present(p: &Panel) {
    let f0 = rd(DECON0 + FRAME_COUNT);
    wr(DECON0 + SHD_REG_UP_REQ, rd(DECON0 + SHD_REG_UP_REQ) | p.up);
    let t = rd(DECON0 + TRIG_CON);
    wr(DECON0 + TRIG_CON, (t & !HW_TRIG_MASK_DECON) | HW_TRIG_EN);
    let t0 = now();
    while rd(DECON0 + FRAME_COUNT) == f0 && now() - t0 < freq() / 4 {}
    // akita's panel (AK3B, as ABL leaves it) does not hold one frame: the gate showed for about 18 of its 60 (ferros ready.rs, 2026-11-06). There the trigger stays on, a frame every TE, until `restore` puts ABL's back for Android or ferros adopts the pipe.
    if !cfg!(hv_akita) {
        let t = rd(DECON0 + TRIG_CON);
        wr(DECON0 + TRIG_CON, (t & !HW_TRIG_EN) | HW_TRIG_MASK_DECON);
    }
}

fn px(p: &Panel, x: usize, y: usize, c: u32) {
    if x < p.width && y < p.height {
        wr(p.fb + (y * p.stride + x) * 4, c);
    }
}

/// The side keys in panel rows, top and bottom inclusive, measured by the owner with the kernel's `display ruler` (2026-11-06; ferros_kernel board::keys holds the same, docs/BOARDS.md "Side keys"): husky's, or akita's on its build.
const POWER_KEY: (usize, usize) = if cfg!(hv_akita) { (629, 797) } else { (933, 1124) };
const ROCKER: (usize, usize) = if cfg!(hv_akita) { (932, 1271) } else { (1279, 1660) };

/// The marks as ferros's ready.rs `marks` makes them: (centre row, half height, length) of the power triangle, centred on the power key and as tall as it, and of the volume-down chevron, its tip on the rocker's bottom edge and a quarter of the rocker tall.
fn marks() -> ((usize, usize, usize), (usize, usize, usize)) {
    let ph = (POWER_KEY.1 - POWER_KEY.0) / 2;
    let vh = (ROCKER.1 - ROCKER.0) / 8;
    (((POWER_KEY.0 + POWER_KEY.1) / 2, ph, ph * 14 / 9), (ROCKER.1, vh, vh * 5 / 3))
}

/// The same picture as ferros's ready.rs.
fn draw(p: &Panel) {
    let ((py, ph, pl), (vy, vh, vl)) = marks();
    let (tip, half, len) = (p.width - 28, ph, pl);
    for dx in 0..len {
        let reach = half * dx / len;
        for dy in 0..=reach {
            px(p, tip - dx, py - dy, 0x0000_FF00);
            px(p, tip - dx, py + dy, 0x0000_FF00);
        }
    }
    const GOOGLE: [u32; 4] = [0x004285F4, 0x00EA4335, 0x00FBBC05, 0x0034A853];
    let (tip, half, len) = (p.width - 28, vh, vl);
    for dx in 0..len {
        let reach = half * dx / len;
        let c = GOOGLE[(dx * 4 / len).min(3)];
        for dy in 0..=reach {
            px(p, tip - dx, vy - dy, c);
            px(p, tip - dx, vy + dy, c);
        }
    }
    unsafe { asm!("dsb sy") };
}

/// The gate's two marks off: the rectangles ferros's ready.rs `erase` clears. Holding volume up at the gate takes them off before the press (owner, 2026-11-05: a clean screen to film the whole boot).
fn erase_marks(p: &Panel) {
    let ((py, ph, pl), (vy, vh, vl)) = marks();
    let rect = |xa: usize, ya: usize, xb: usize, yb: usize| {
        for y in ya..yb {
            for x in xa..xb {
                px(p, x, y, 0);
            }
        }
    };
    let tip = p.width - 28;
    rect(tip - pl, py - ph - 1, tip + 1, py + ph + 2);
    rect(tip - vl, vy - vh - 1, tip + 1, vy + vh + 2);
    unsafe { asm!("dsb sy") };
}

/// The previous session's report block (platform.rs RAMOOPS_RESULT): its magic survives a reset and not a power-on, and its crumb word says whether it ended in a panic (G#EExx).
const REPORT: usize = 0xFD60_0000;
const REPORT_MAGIC: u64 = 0x3153_6655_6F52_6546;

/// The moment ferros is chosen: the gate's marks off and the boot ring's first frame, its centre disc (checklist.rs `ring` and `ring_start`: the attest circle's centre, radius r/2 - r/16 with r = w/3, in the reason's colour), so the press answers on the glass before ferros has started.
/// The reason as the kernel reads it for a gate answer (main.rs `set_reason`): after a panic, restart, or cold; the jump, the chord's reset and a reload never come through here.
fn answered(p: &Panel) {
    erase_marks(p);
    let (magic, crumb) = unsafe { (read_volatile(REPORT as *const u64), read_volatile((REPORT + 0x18) as *const u64)) };
    // checklist.rs REASON_RGB: cold, restart, after a panic.
    let rgb: u32 = if magic != REPORT_MAGIC { 0x003C_0200 } else if crumb >> 8 == 0xEE { 0x009C_0000 } else { 0x003C_2C00 };
    let w = p.width as i64;
    let r = w / 3;
    let (cx, cy) = (w / 2, w * 473 / 5376 + w / 64 + r);
    let disc = r / 2 - (r >> 4);
    for y in -disc..=disc {
        for x in -disc..=disc {
            if x * x + y * y <= disc * disc {
                px(p, (cx + x) as usize, (cy + y) as usize, rgb);
            }
        }
    }
    unsafe { asm!("dsb sy") };
    present(p);
}

/// Put back what `adopt` changed: the pixels, the layer format, the windows; one frame so the DPU holds ABL's state again; the trigger as ABL left it.
fn restore(p: &Panel) {
    if p.saved {
        copy(SPLASH_SAVE, p.fb, p.stride * p.height * 4);
    }
    wr(p.dpp + RDMA_IN_CTRL_0, p.in_ctrl);
    for w in 0..8 {
        if p.off_mask & (1 << w) != 0 {
            let a = DECON_WINCON + w * 0x1000;
            wr(a, rd(a) | 1);
        }
    }
    present(p);
    wr(DECON0 + TRIG_CON, p.trig);
}

// ---- keys (always-on GPIO, active low; the volume pins are already pulled-up inputs, chord::arm) ----
const ALIVE: usize = 0x154D_0000;
const GPA4_CON: usize = ALIVE + 0x80;
const GPA4_DAT: usize = ALIVE + 0x84;
const GPA6_DAT: usize = ALIVE + 0xA4;
const POWER_PIN: u32 = 0;
const VOL_DOWN_PIN: u32 = 1;
const VOL_UP_PIN: u32 = 2;
const WATCHDOGS: [usize; 2] = [0x1006_0000, 0x1007_0000];

fn power() -> bool {
    rd(GPA4_DAT) & (1 << POWER_PIN) == 0
}
fn vol_down() -> bool {
    rd(GPA4_DAT) & (1 << VOL_DOWN_PIN) == 0
}
fn vol_up() -> bool {
    rd(GPA6_DAT) & (1 << VOL_UP_PIN) == 0
}

/// Whether this is a production build (FERROS_PRODUCTION set at build time, as the kernel's): no gate screen, no keys asked.
const PRODUCTION: bool = option_env!("FERROS_PRODUCTION").is_some();
// A capture build (FERROS_HV_ORACLE) without a packed ferros goes to Android with no flag (`no_ferros`): a development door for the register captures, never in a production build.
const _: () = assert!(!(PRODUCTION && cfg!(hv_oracle)), "a production hv is never an oracle build");

/// The three one-shot words as this boot found them, each cleared at once: a word counts for the boot right after it was left, never later (a word left behind by a reset that did not take it must not decide a boot after that one).
fn take_once() -> (bool, bool, bool) {
    let word = |at: usize, want: u64| unsafe {
        let p = at as *mut u64;
        let yes = read_volatile(p) == want;
        write_volatile(p, 0);
        yes
    };
    let r = (word(ANDROID_ONCE_ADDR, ANDROID_ONCE), word(RECOVERY_ONCE_ADDR, RECOVERY_ONCE), word(FERROS_ONCE_ADDR, FERROS_ONCE));
    unsafe { asm!("dsb sy") };
    // Which words this boot found, and that each reads 0 once cleared (the 8a, 2026-11-21: two Android reboots in a row went on into Android with no ferros between them; this line says whether a word was there and whether the clear held).
    let after = |at: usize| unsafe { read_volatile(at as *const u64) };
    let flag = |b: bool| if b { b"1" as &[u8] } else { b"0" };
    let mut h = [0u8; 16];
    super::pstore::log(&[b"\nferros hv: gate words found: android ", flag(r.0), b" recovery ", flag(r.1), b" ferros ", flag(r.2), b"; after clearing, their OR ", super::pstore::hex(after(ANDROID_ONCE_ADDR) | after(RECOVERY_ONCE_ADDR) | after(FERROS_ONCE_ADDR), &mut h), b"\n"]);
    r
}

/// The seed's stage word in the report page (seed/src/board.rs `STAGE`, the last word of the seed's block at G#FD60_0800), which a warm reset keeps.
/// A seed that starts nothing leaves one of its halt words there and waits for the watchdog (seed/src/main.rs `halt`, and its vectors): G#5EED_00F1 SEED INTEGRITY FAILURE, G#5EED_00F2 STORAGE FAILURE, G#5EED_00F3 NO KERNEL TO START, G#5EED_00FF a panic, G#5EED_DEAD a vector taken.
const SEED_STAGE_ADDR: usize = 0xFD60_0878;
/// Set in the stage word by the gate once it has acted on a halt word: the word no longer reads as a halt, so it sends one boot to fastboot and no more, and the code below it stays for whoever reads the page next (`ferros-bridge read G#FD600800 80` from a kernel started after it).
const SEED_SEEN: u64 = 1 << 32;
/// Set in the stage word by the gate as it starts the packed image (`start_ferros`): the word is from a run before this gate's pass.
/// A seed overwrites the whole word with its first instruction, so a kernel that reads a word without this bit knows the seed ran after the gate and started it (ferros_kernel platform.rs `seed_report`); a kernel packed in the seed's place (a rescue gate) reads the bit and takes no seed's timeline for its own.
/// The stage and the halt code below stay readable, as under `SEEN`.
const SEED_BEFORE: u64 = 1 << 33;

/// The halt word the seed's last run left, if it left one this gate has not yet acted on; the word is marked seen at once (`take_once`'s rule: a word counts for the boot right after it was left, never later).
/// The seed's halt codes are G#F0 to G#FF in the word's low byte under G#5EED_00, and the crash vectors' word is G#5EED_DEAD; every stage a boot passes on its way to a kernel is below G#F0.
fn seed_halted() -> Option<u64> {
    let p = SEED_STAGE_ADDR as *mut u64;
    let word = unsafe { read_volatile(p) };
    if word != 0x5EED_DEAD && word & !0xF != 0x5EED_00F0 {
        return None;
    }
    unsafe {
        write_volatile(p, word | SEED_SEEN);
        asm!("dsb sy");
    }
    Some(word)
}

/// Before the gate starts the packed image: if the seed's last run ended in a halt, this boot goes to the bootloader's fastboot instead, where the panel says so and a host can act (owner, 2026-12-11: the boot slots hold only the image that runs the seed, so a seed that starts nothing would otherwise be started again at every reset, the panel on the bootloader's splash and nothing said).
/// Once: the word is marked seen, so the boot after fastboot starts the seed again.
fn unless_seed_halted(halted: Option<u64>) {
    if let Some(word) = halted {
        let mut h = [0u8; 16];
        super::pstore::log(&[b"\nferros hv: gate -- the seed's last run halted, stage word ", super::pstore::hex(word, &mut h), b"\n"]);
        super::chord::to_fastboot(b"ferros hv: gate -- a seed that started nothing is not started again unasked: fastboot\n");
    }
}

/// No ferros packed in this image and no word from ferros for Android: there is nothing this boot may start (owner, 2026-11-21: Android starts only when the attested identity chose it, by a reboot ferros triggers). The bootloader's fastboot instead, where the host or the person decides; a capture build (FERROS_HV_ORACLE, development only) goes to Android as before, since a capture is its whole point.
fn no_ferros() -> Choice {
    if cfg!(hv_oracle) {
        return Choice::Android;
    }
    super::chord::to_fastboot(b"\nferros hv: gate -- no ferros packed and no word from ferros for Android: fastboot\n")
}

/// Ask. The hv goes on into Android only on ferros's word: ANDROID_ONCE for a normal boot, RECOVERY_ONCE for a recovery boot (owner, 2026-11-21: Android starts only when the attested identity chose it, by a reboot ferros triggers; the words live in a page Android cannot write, main.rs `stage2_protect`). Everything else is ferros, or fastboot when no ferros is packed (`no_ferros`).
/// A recovery boot without its word goes to ferros (telemetry how = 4); the power + volume up chord's FERROS_ONCE goes to ferros without asking (how = 5).
/// Where the seed's last run ended in a halt (`seed_halted`), the boot that would start ferros goes to fastboot instead, once; a word for Android or recovery is honoured before that, as on any boot.
/// A production build shows nothing, asks nothing and honours no word for Android or recovery: ferros (how = 7), or fastboot with no ferros packed. A development build shows the gate: power = ferros, the second untouched = ferros, volume down = Android by way of ferros (how = 3: ferros reads the answer and leaves ANDROID_ONCE before the vault opens, then resets, so this hv still starts Android only on the word), volume up holds.
/// What the untouched second gives is ferros and nothing after it: the timer's answer (how = 2) says only "no one chose", and ferros stays. Until 2026-12-12 ferros followed the person's "Start into" setting after the attest of such a boot; the owner removed that setting ("ferros should always be default").
pub fn ask(dtb: usize) -> Choice {
    let packed = ferros_image().is_some();
    let (android, recovery_once, ferros_once) = take_once();
    let halted = seed_halted();
    // A production build never starts Android or its recovery, whatever word was left (owner, 2026-11-24: "Default pure ferros, we do not support Android dual boot. Period."): ferros, or fastboot when no ferros is packed.
    if PRODUCTION {
        if !packed {
            return super::chord::to_fastboot(b"\nferros hv: gate -- production, no ferros packed: fastboot\n");
        }
        unless_seed_halted(halted);
        gate_telemetry(7, 0, 0);
        return Choice::Ferros;
    }
    if recovery(dtb) {
        if recovery_once {
            return Choice::Android;
        }
        if packed {
            unless_seed_halted(halted);
        }
        gate_telemetry(4, 0, 0);
        return if packed { Choice::Ferros } else { no_ferros() };
    }
    if android {
        // FERROS_GATE_PANEL_TEST builds: the marker path also paints the gate and restores the splash, exactly as the key path once did, so the effect of the gate's screen on Linux's display handover can be tested from the host (`bridge diag android`), with no finger (2026-10-23: Android chosen by key came up with its display stuck on the logo; by marker it was fine).
        if option_env!("FERROS_GATE_PANEL_TEST").is_some() {
            let c = rd(GPA4_CON) & !(0xF << (POWER_PIN * 4));
            wr(GPA4_CON, c);
            if let Some(p) = adopt() {
                draw(&p);
                present(&p);
                let t = now();
                while now().wrapping_sub(t) < freq() {}
                restore(&p);
            }
        }
        return Choice::Android;
    }
    if !packed {
        return no_ferros();
    }
    // Every path from here starts the packed image.
    unless_seed_halted(halted);
    if ferros_once {
        gate_telemetry(5, 0, 0);
        return Choice::Ferros;
    }
    // No chooser (owner, 2026-12-03: "since we have the boot into Android working in the settings, nix the whole 1s boot chooser screen"): a development build goes straight to ferros as a production one does, Android only by the words above; its answer is the timer's (how = 2), "no one chose", and ferros stays (the "Start into" setting that answer once deferred to went on 2026-12-12). FERROS_GATE_CHOOSER=1 builds keep the screen and the keys below, for the panel hand-over tests.
    if option_env!("FERROS_GATE_CHOOSER").is_none() {
        gate_telemetry(2, 0, 0);
        return Choice::Ferros;
    }
    // The power pin as a plain input (ABL may leave it as a wakeup interrupt; Linux sets it up again).
    let c = rd(GPA4_CON) & !(0xF << (POWER_PIN * 4));
    wr(GPA4_CON, c);
    let panel = adopt();
    if let Some(p) = &panel {
        draw(p);
        present(p);
    }
    let f = freq();
    let t0 = now();
    let mut held = false;
    // Keys must be up once before a press counts (a key held from before the gate, e.g. power from switching on, is not an answer).
    let mut armed = false;
    // Telemetry for ferros's DIAG (GATE_ANSWER, GATE_MS; ready.rs reads them beside the mark): how the gate was answered (1 power, 2 the dev timer, 3 volume down) and when, in ms from the screen, plus how long the power pin read pressed before it was first seen up (the owner, 2026-10-23: a press right after Ready? seems to take three quarters of a second unless volume up is held first).
    let mut pressed_at_start_ms = 0u64;
    let mut first_up: Option<u64> = None;
    loop {
        for &w in &WATCHDOGS {
            wr(w + 0x08, 0xFFFF);
        }
        let (pw, dn, up) = (power(), vol_down(), vol_up());
        if dn && up {
            super::chord::power_off();
        }
        if !armed {
            armed = !pw && !dn;
            if armed && first_up.is_none() {
                first_up = Some(now());
                pressed_at_start_ms = now().wrapping_sub(t0) * 1000 / f;
            }
        } else if pw {
            gate_telemetry(1, now().wrapping_sub(t0) * 1000 / f, pressed_at_start_ms);
            break;
        // Volume down: Android, by way of ferros (above). Development builds only: a production build never gets here.
        } else if dn {
            gate_telemetry(3, now().wrapping_sub(t0) * 1000 / f, pressed_at_start_ms);
            break;
        }
        // Volume up holds (the dev timer cancelled) and takes the marks off, once: the screen goes black and waits for power.
        if up && !held {
            if let Some(p) = &panel {
                erase_marks(p);
                present(p);
            }
        }
        held |= up;
        if !held && now().wrapping_sub(t0) > f {
            gate_telemetry(2, now().wrapping_sub(t0) * 1000 / f, pressed_at_start_ms);
            break;
        }
        let t = now();
        while now().wrapping_sub(t) < f / 100 {}
    }
    if let Some(p) = &panel {
        answered(p);
    }
    Choice::Ferros
}

/// ABL's bootconfig in the initrd it loaded: (its text's address, its length, its checksum's address), found through the DTB's /chosen linux,initrd-start and -end and the trailer bootconfig ends with (size, checksum, `#BOOTCONFIG\n`). None when there is none or it does not add up.
fn bootconfig(dtb: usize) -> Option<(usize, usize, usize)> {
    let be32 = |a: usize| u32::from_be_bytes(unsafe { read_volatile(a as *const [u8; 4]) });
    if be32(dtb) != 0xD00D_FEED {
        return None;
    }
    let (off_struct, off_strings, size_struct) = (be32(dtb + 8) as usize, be32(dtb + 12) as usize, be32(dtb + 36) as usize);
    let strings = dtb + off_strings;
    let (mut p, end) = (dtb + off_struct, dtb + off_struct + size_struct);
    let (mut depth, mut in_chosen) = (0usize, false);
    let (mut start, mut stop) = (0u64, 0u64);
    let name_is = |a: usize, want: &[u8]| -> bool {
        for (i, &c) in want.iter().enumerate() {
            if unsafe { read_volatile((a + i) as *const u8) } != c {
                return false;
            }
        }
        let last = unsafe { read_volatile((a + want.len()) as *const u8) };
        last == 0
    };
    while p + 4 <= end {
        let tok = be32(p);
        p += 4;
        match tok {
            1 => {
                depth += 1;
                in_chosen = depth == 2 && name_is(p, b"chosen");
                let mut n = 0;
                while unsafe { read_volatile((p + n) as *const u8) } != 0 {
                    n += 1;
                }
                p += (n + 1 + 3) & !3;
            }
            2 => {
                if in_chosen {
                    break;
                }
                depth -= 1;
            }
            3 => {
                let (len, nameoff) = (be32(p) as usize, be32(p + 4) as usize);
                let data = p + 8;
                if in_chosen {
                    let val = match len {
                        4 => be32(data) as u64,
                        8 => (be32(data) as u64) << 32 | be32(data + 4) as u64,
                        _ => 0,
                    };
                    if name_is(strings + nameoff, b"linux,initrd-start") {
                        start = val;
                    } else if name_is(strings + nameoff, b"linux,initrd-end") {
                        stop = val;
                    }
                }
                p = data + ((len + 3) & !3);
            }
            4 => {}
            _ => break,
        }
    }
    if start == 0 || stop <= start + 20 {
        return None;
    }
    let foot = stop as usize - 12;
    if !name_is_n(foot, b"#BOOTCONFIG\n") {
        return None;
    }
    let le32 = |a: usize| u32::from_le_bytes(unsafe { read_volatile(a as *const [u8; 4]) });
    let size = le32(foot - 8) as usize;
    let csum_at = foot - 4;
    if size == 0 || size > stop as usize - start as usize {
        return None;
    }
    let data = foot - 8 - size;
    Some((data, size, csum_at))
}

/// A recovery boot (measured on husky 2026-11-01: a normal boot's bootconfig carries `androidboot.force_normal_boot=1`; `fastboot reboot recovery` drops it and adds `androidboot.mode=recovery`). Without a bootconfig to read, or with either sign of recovery, it counts as one: the gate's answer is then ferros, unless ferros asked for recovery (`RECOVERY_ONCE`).
fn recovery(dtb: usize) -> bool {
    let Some((data, size, _)) = bootconfig(dtb) else { return true };
    let has = |key: &[u8]| (data..data + size).any(|at| at + key.len() <= data + size && name_is_n(at, key));
    !has(b"androidboot.force_normal_boot") || has(b"androidboot.mode:=recovery") || has(b"androidboot.mode=recovery") || has(b"androidboot.mode = \"recovery\"")
}

/// Android from whichever slot this gate is on. Only slot a holds an Android (slot b's own system partitions are stock or empty), and ABL names the booted slot to the kernel in bootconfig, `androidboot.slot_suffix = "_b"`, the blob at the end of the initrd (data, LE u32 size, LE u32 byte-sum checksum, "#BOOTCONFIG\n"). Rewrite the suffix to `_a` there and lower the checksum by one, so Android mounts slot a's partitions and the choice is a jump, not a slot switch and a reboot (owner, 2026-10-23: identical slots, no flags). The initrd bounds come from the DTB's /chosen. Returns whether a suffix was rewritten (already `_a`, or nothing found: untouched).
pub fn android_from_slot_a(dtb: usize) -> bool {
    // akita: Android lives on slot a since 2026-11-18 (BOARDS.md), with companions of its own build that slot b does not carry; ferros makes slot a active before it leaves the word (kernel main.rs, service.rs), so this gate starts Android from slot a, whose bootconfig already says _a. Nothing to rewrite.
    if cfg!(hv_akita) {
        return false;
    }
    let Some((data, size, csum_at)) = bootconfig(dtb) else { return false };
    let le32 = |a: usize| u32::from_le_bytes(unsafe { read_volatile(a as *const [u8; 4]) });
    // Every assignment of slot b, in each form bootconfig allows. ABL writes the override form, `androidboot.slot_suffix:=_b`, after an `_a` from vendor_boot's own bootconfig, and the last assignment wins (read from RAM after an Android boot, 2026-10-28: the gate had matched only `= "_b"`, so Android launched from slot b ran on slot b's partitions). The `_b` is the key's last byte but one or its last byte.
    let keys: [(&[u8], usize); 3] = [(b"androidboot.slot_suffix = \"_b\"", 2), (b"androidboot.slot_suffix:=_b", 1), (b"androidboot.slot_suffix=_b", 1)];
    let mut rewritten = 0u32;
    let mut at = data;
    while at < data + size {
        for (key, back) in keys {
            if at + key.len() <= data + size && name_is_n(at, key) {
                let b_at = at + key.len() - back;
                unsafe {
                    write_volatile(b_at as *mut u8, b'a');
                    asm!("dc civac, {a}", "dsb sy", a = in(reg) b_at as u64);
                }
                rewritten += 1;
            }
        }
        at += 1;
    }
    if rewritten == 0 {
        return false;
    }
    // The checksum is a byte sum: each 'b' to 'a' lowers it by one. Written byte by byte: it sits at the initrd's end less 12 less 4, which is any alignment (G#8905_66E5 on 2026-10-28), and with the MMU off an unaligned word store faults. The word store here hung every Android boot from slot b once the rewrite above first matched.
    let sum = le32(csum_at).wrapping_sub(rewritten).to_le_bytes();
    unsafe {
        for (k, b) in sum.iter().enumerate() {
            write_volatile((csum_at + k) as *mut u8, *b);
        }
        asm!("dc civac, {c}", "dc civac, {d}", "dsb sy", c = in(reg) csum_at as u64, d = in(reg) (csum_at + 3) as u64);
    }
    true
}

fn name_is_n(a: usize, want: &[u8]) -> bool {
    for (i, &c) in want.iter().enumerate() {
        if unsafe { read_volatile((a + i) as *const u8) } != c {
            return false;
        }
    }
    true
}

/// The gate's answer for ferros's DIAG, beside the mark: how (1 power, 2 the dev timer, 3 volume down: Android by way of ferros, 4 a recovery boot without its word, 5 the chord's FERROS_ONCE, 7 a production build, which asks nothing), when (ms from the screen), and how long the power pin read pressed from the start (ms; 0 = it was up at once).
fn gate_telemetry(how: u64, ms: u64, pressed_ms: u64) {
    unsafe {
        write_volatile((GATE_MARK_ADDR + 8) as *mut u64, how | ms << 8 | pressed_ms << 32);
        asm!("dsb sy");
    }
}

/// Enter ferros: copy the packed image to its link address, mark the gate answered, clean the instruction side, jump at EL2 with ABL's DTB in x0 as ABL would have. Never returns.
pub fn start_ferros(dtb: u64) -> ! {
    let (src, len) = ferros_image().expect("packed ferros image");
    copy(src, FERROS_LINK, (len + 15) & !15);
    unsafe {
        let p = SEED_STAGE_ADDR as *mut u64;
        write_volatile(p, read_volatile(p) | SEED_BEFORE);
        write_volatile(GATE_MARK_ADDR as *mut u64, GATE_MARK);
        asm!("dsb sy", "ic iallu", "dsb sy", "isb");
        asm!("br {e}", e = in(reg) FERROS_LINK, in("x0") dtb, options(noreturn));
    }
}
