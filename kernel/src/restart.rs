//! ferros's own restart (owner, 2026-11-10: power + volume up inside ferros, "same as Android. Kill everything and reboot but jump style so we don't get the stupid nag and uncontrollable Google boot chain"; 2026-12-10, of a boot with no hv: "ideally does the hotload path so it does a full reboot without the google chain, as low as we can. Same with the 'reboot' option").
//! The kill: the store locked so no write is mid-flight, every worker off, the heaps, pools and framebuffers zeroed (`platform::before_reset`, as a reset does), this core's key registers cleared, and every bus master behind the always-on S2MPUs cut off from memory (hsi1: the modem's PCIe; hsi2: UFS and the WiFi chip; misc: its DMA engines), as the hv cuts them at the jump.
//! The start: a kept image copied to the link base by RELOAD's stub and entered with the kept device tree, so the boot takes the jump's path for hardware (`platform::jumped`: drivers that cannot yet bring their block up from a running state stand down, the display runs its whole modeset) and the reload's for the cores (it boots on the X3 that ran ferros; the firmware TRNG is its own). No bootloader runs, so no warning screen and nothing of Google's boot chain.
//! Two keepers. The hv, when it started this boot (ferros_hv hvcore `keep`, on the gate's ferros path and on Android's): its image, its device tree, and the gate's mark answering 7.
//! The kernel itself on a boot with no hv, which is what ships (`keep`, keep.rs; docs/BOOT.md "The kernel's own kept copy"): the image as the bootloader loaded it, rebuilt from the running text and read-only data and the data's first values (`_entry` copies them aside before the first write), the bootloader's device tree and its bootconfig, at the start of the heap's second region, sealed read-only in the kernel's map until the hand-over.
//! The kernel's copy is taken only for a restart of the same release with nothing waiting on the bootloader (`refusal`); everything else resets thru the bootloader as before, and so does any boot that kept nothing.
//! Where the image the hv keeps is the seed (2026-12-11; docs/ONE-VAULT.md decision 9: "a restart is a jump to the seed"), a restart enters the seed, which reads the kernel out of the vault and checks it as on every boot: the same kill, the same stub, the flash's rail left on for the seed to cut (seed/src/cold.rs `bring_up`), and the watchdogs given one long count for the seed's run (`platform::handover_stamp_seed`).
//! The cable's reboot and a fleet session's restart take that way first (`asked`, `seed_refusal`). Built, not run on a device.

use crate::keep;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};

/// Where ferros is linked: the copy stub lands the image there.
const LINK_BASE: usize = 0x8008_0000;
/// The always-on S2MPUs the hv denies at the jump (ferros_hv DENY_AT_JUMP): hsi1, hsi2, misc.
const DENY: [usize; 3] = [0x1209_0000, 0x131F_0000, 0x101F_0000];
/// The gate's mark (ready.rs HV_GATE_MARK, "GATEFORR") and this answer: a restart from ferros.
const GATE_MARK: u64 = 0x4741_5445_464F_5252;
pub const ANSWER_RESTART: u64 = 7;
/// The bootconfig's room in the hv's reservation (ferros_hv JUMP_BOOTCONFIG_MAX).
const BOOTCONFIG_MAX: usize = 0x1_0000;

/// The hv's record of what it kept: the image's and the bootconfig's lengths, when the record is whole.
fn kept_hv() -> Option<(usize, usize)> {
    let r = crate::board::hv_kept_record();
    let (magic, len, bc) = unsafe { (read_volatile(r as *const u64), read_volatile((r + 8) as *const u64) as usize, read_volatile((r + 16) as *const u64) as usize) };
    // WHY: words another program left in DRAM size a copy over this kernel; a record from an older hv, or torn, must never do that.
    // PROOF: an image past the hv's room would be read past its end into the device tree it kept; a bootconfig past its room, the same into the record.
    if magic != crate::board::HV_KEPT_MAGIC || len == 0 || len > crate::board::HV_KEPT_IMAGE_MAX || bc > BOOTCONFIG_MAX {
        return None;
    }
    Some((len, bc))
}

/// The kernel's own kept copy (keep.rs has the layout): its whole length at the start of the heap's second region (0: none kept), the image's length, and where its device tree lies in it.
static KEPT: AtomicUsize = AtomicUsize::new(0);
static KEPT_IMAGE: AtomicUsize = AtomicUsize::new(0);
static KEPT_TREE: AtomicUsize = AtomicUsize::new(0);
/// Where the kept device tree and bootconfig end in the copy, and their BLAKE3 as `adopt` found them (`whole` takes it again before a restart).
static KEPT_END: AtomicUsize = AtomicUsize::new(0);
static KEPT_HASH: [AtomicU64; 4] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
/// The restarts this power-on has taken from the kept copy when this boot is one of them, else `u64::MAX`.
static WARM: AtomicU64 = AtomicU64::new(u64::MAX);
/// Why nothing is kept, for the boot's line in the log (`said`).
static NOT_KEPT: AtomicU8 = AtomicU8::new(0);
/// Whether this boot found its slot marked good, or marked it (main.rs, from `slot::mark_booted_slot`).
static SLOT_GOOD: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    static _start: u8;
    static __data_start: u8;
    static __data_end: u8;
    static __data_snap: u8;
}

/// The kept copy's length (cachemap `heap2`, `seal`): 0 until `keep` has it.
pub fn kept() -> usize {
    KEPT.load(Ordering::Acquire)
}
/// The restarts taken from the kept copy this power-on, when this boot is one.
pub fn warm() -> Option<u64> {
    match WARM.load(Ordering::Acquire) {
        u64::MAX => None,
        g => Some(g),
    }
}
/// This boot's slot is marked good (main.rs).
pub fn slot_good() {
    SLOT_GOOD.store(true, Ordering::Release);
}
/// Where the copy stub runs (main.rs gives the service the same address as `Boot::stub`): 64 KiB below the staging slot, 32 MiB above the image's base, clear of the image, the stack and the kept copy.
pub fn stub() -> usize {
    (&raw const _start as usize) + (32 << 20) - 0x1_0000
}

fn base() -> usize {
    crate::cachemap::HEAP2.0
}
/// The room a kept copy may take: the heap's second region less one of the map's blocks.
/// WHY the block: the heap joins what is left as a region of its own (main.rs `heap2_join`), and it needs something there to join.
fn room() -> usize {
    crate::cachemap::HEAP2.1 - crate::cachemap::HEAP2.0 - keep::BLOCK
}
fn record() -> [u64; keep::WORDS] {
    let mut r = [0u64; keep::WORDS];
    for (k, w) in r.iter_mut().enumerate() {
        // SAFETY: the record's page is DRAM of the kernel's own window, word aligned; read with the MMU off (`early`, `restart`) or thru the map (`keep`).
        *w = unsafe { read_volatile((base() + k * 8) as *const u64) };
    }
    r
}

/// At entry, with the MMU off (platform.rs `detect_jump`): whether this boot is the kernel's own restart, by the record a restart armed and by `x0` being the kept device tree's own address (keep.rs `warm`).
/// The record is disarmed at once, so it answers one entry: a reset that follows comes back thru the bootloader, whose `x0` is its own tree's.
/// husky only: the 8a's display process does not take answer 7 as the Pro's does, and nothing of this ran there.
pub fn early(x0: u64) -> bool {
    if crate::board::akita() {
        return false;
    }
    let Some(g) = keep::warm(&record(), base(), room(), x0) else {
        return false;
    };
    // SAFETY: the same page, MMU off, so the store is in DRAM before anything else runs.
    unsafe { write_volatile((base() + keep::W_ARMED * 8) as *mut u64, 0) };
    WARM.store(g, Ordering::Release);
    true
}

/// The kept copy made (a bootloader's boot) or taken up again (the kernel's own restart), then sealed read-only; the device tree's address in it for the boot's readers, None when nothing is kept (`said` has why).
/// Once, from main.rs at the board's read, where the bootloader's tree was copied into cached memory before: the same one pass over it, now into the kept copy, and the image beside it (about 2 MiB of cached copy).
/// Before the heap's second region joins the heap (main.rs `heap2_join`, from the service loop), so nothing else has the memory.
/// No line of it is discarded first as the heap's part is (cachemap `heap2_prepare`): on a bootloader's boot every byte read from the copy was written thru the same map before, on the kernel's own restart the kernel before cleaned and discarded the whole window's lines at its hand-over (cachemap `off_for_handover`) so the map reads DRAM, and nothing reads it from DRAM until the next hand-over has cleaned the window again.
pub fn keep(x0: u64, cached: bool) -> Option<u64> {
    let b = base();
    if warm().is_some() {
        // The record `early` read with the MMU off, now thru the map: the same words, the same answer.
        let l = keep::read(&record(), room())?;
        adopt(&l);
        return Some((b + l.tree) as u64);
    }
    let not = |why: u8| {
        NOT_KEPT.store(why, Ordering::Release);
        None
    };
    // The cache map did not come on (the copy would be made a bus round trip a byte), or the 8a (`early`).
    if !cached || crate::board::akita() {
        return not(1);
    }
    // Started by the hv, which keeps its own (the record `kept_hv` reads): one kept copy a boot.
    if crate::ready::GATE_TELEMETRY.load(Ordering::Relaxed) != 0 {
        return not(2);
    }
    // WHY: `x0` is the bootloader's word, and the tree is read eight bytes a load from Device memory, where a load that is not aligned faults.
    if x0 == 0 || x0 % 8 != 0 {
        return not(3);
    }
    let be = |a: u64| u32::from_be(unsafe { read_volatile(a as *const u32) });
    if be(x0) != 0xD00D_FEED {
        return not(3);
    }
    let tree_len = be(x0 + 4) as usize;
    // WHY: the length is the bootloader's word and sizes the copy; held to the room the copy really has (and to a header's worth, the least a tree is) before anything is laid out by it.
    // PROOF: a length past the room would write the tree on thru the heap's part of the region and the frames above it.
    if tree_len < keep::TREE_LEAST || tree_len > room() {
        return not(3);
    }
    let (s, ds, de, snap) = (&raw const _start as usize, &raw const __data_start as usize, &raw const __data_end as usize, &raw const __data_snap as usize);
    // The bootconfig's length is not known until the tree is read, and the tree's place does not depend on it: the tree goes in first, at the place every layout with this image and this tree gives it.
    let first = keep::layout(de - s, tree_len, keep::TRAILER);
    if first.total > room() {
        return not(4);
    }
    // SAFETY: [b, b + first.total) is the start of the heap's second region, Normal memory of the kernel's window that nothing holds yet; the tree's words are read as `dtb_cached_copy` read them, up to 7 bytes past its end and inside the page the layout gives it.
    unsafe {
        for k in 0..tree_len.div_ceil(8) {
            write_volatile((b + first.tree + 8 * k) as *mut u64, read_volatile((x0 as usize + 8 * k) as *const u64));
        }
    }
    // The two words of /chosen that name the initrd, as offsets into the kept tree; the end is the one the readers follow (modem.rs `bootconfig`, slot.rs).
    let found = {
        // SAFETY: the tree just written, read-only for this block.
        let tree = unsafe { core::slice::from_raw_parts((b + first.tree) as *const u8, tree_len) };
        ferros_hal::dtb::Dtb::from_bytes(tree).and_then(|dtb| {
            let at = |name: &[u8]| dtb.find_node_prop(b"chosen", name).map(|p| (p.data.as_ptr() as usize - tree.as_ptr() as usize, p.data.len()));
            let end_at = at(b"linux,initrd-end")?;
            let end_prop = &tree[end_at.0..end_at.0 + end_at.1];
            let end = match end_prop.len() {
                4 => u32::from_be_bytes([end_prop[0], end_prop[1], end_prop[2], end_prop[3]]) as usize,
                8 => u64::from_be_bytes([end_prop[0], end_prop[1], end_prop[2], end_prop[3], end_prop[4], end_prop[5], end_prop[6], end_prop[7]]) as usize,
                _ => return None,
            };
            Some((at(b"linux,initrd-start"), end_at, end))
        })
    };
    let Some((start_at, end_at, end)) = found else {
        return not(5);
    };
    // WHY: the trailer is read from the 20 bytes below the initrd's end, the bootloader's word; an end below 20 has none there.
    if end < keep::TRAILER {
        return not(5);
    }
    let mut tail = [0u8; keep::TRAILER];
    for (k, t) in tail.iter_mut().enumerate() {
        // SAFETY: the bootloader's initrd, where every boot's readers read it; a byte a load, since it lies at any alignment in Device memory.
        *t = unsafe { read_volatile((end - keep::TRAILER + k) as *const u8) };
    }
    let Some(bootconfig_len) = keep::bootconfig_len(&tail, end) else {
        return not(5);
    };
    let l = keep::layout(de - s, tree_len, bootconfig_len);
    if l.total > room() {
        return not(4);
    }
    // SAFETY: the pieces lie inside [b, b + l.total), which the room check holds inside the region; the image's source is this kernel's own text and read-only data as they run, then its data as `_entry` kept it before the first write (main.rs, `__data_snap`).
    unsafe {
        for k in 0..bootconfig_len {
            write_volatile((b + l.bootconfig + k) as *mut u8, read_volatile((end - bootconfig_len + k) as *const u8));
        }
        core::ptr::copy_nonoverlapping(s as *const u8, (b + l.image) as *mut u8, ds - s);
        core::ptr::copy_nonoverlapping(snap as *const u8, (b + l.image + (ds - s)) as *mut u8, de - ds);
    }
    // The kept tree's initrd words re-pointed at the kept bootconfig, so the next boot's readers find it where this tree says (the hv does the same to its copy).
    // SAFETY: the kept tree again, now to write: no other reference to it is alive.
    let tree = unsafe { core::slice::from_raw_parts_mut((b + l.tree) as *mut u8, tree_len) };
    let kept_end = (b + l.bootconfig + bootconfig_len) as u64;
    if !keep::cell_put(&mut tree[end_at.0..end_at.0 + end_at.1], kept_end) {
        return not(5);
    }
    if let Some((o, n)) = start_at {
        if !keep::cell_put(&mut tree[o..o + n], (b + l.bootconfig) as u64) {
            return not(5);
        }
    }
    let rec: [u64; keep::WORDS] = [keep::MAGIC, l.image_len as u64, l.tree_len as u64, l.bootconfig_len as u64, 0, 0];
    for (k, w) in rec.iter().enumerate() {
        // SAFETY: the record's page, the copy's first.
        unsafe { write_volatile((b + k * 8) as *mut u64, *w) };
    }
    adopt(&l);
    Some((b + l.tree) as u64)
}

/// The copy is the kernel's from here: its lengths kept in the image's own statics (nothing trusts the record again until the next entry), and its blocks sealed.
fn adopt(l: &keep::Layout) {
    KEPT_IMAGE.store(l.image_len, Ordering::Release);
    KEPT_TREE.store(l.tree, Ordering::Release);
    KEPT_END.store(l.bootconfig + l.bootconfig_len, Ordering::Release);
    for (k, w) in tail_hash().iter().enumerate() {
        KEPT_HASH[k].store(*w, Ordering::Release);
    }
    KEPT.store(l.total, Ordering::Release);
    crate::cachemap::seal(base(), base() + l.total, true);
}

/// BLAKE3 of the kept device tree and bootconfig, from the tree's first byte to the bootconfig's last (the page padding between them too), as four words.
/// The next boot reads its slot, its board and the modem's hand-over out of these, and nothing else the kernel holds says what they were.
fn tail_hash() -> [u64; 4] {
    let (from, to) = (base() + KEPT_TREE.load(Ordering::Acquire), base() + KEPT_END.load(Ordering::Acquire));
    // SAFETY: inside the kept copy, the kernel's own mapped memory, at the lengths `adopt` took from the layout.
    let h = blake3::hash(unsafe { core::slice::from_raw_parts(from as *const u8, to - from) });
    let b = h.as_bytes();
    core::array::from_fn(|k| u64::from_le_bytes(core::array::from_fn(|j| b[8 * k + j])))
}

/// This boot's line for the kept log (main.rs, once the flash log is up): whether it is the kernel's own restart, and what it keeps for the next.
pub fn said() -> alloc::string::String {
    let keeps = match (kept(), NOT_KEPT.load(Ordering::Acquire)) {
        (0, 1) => alloc::string::String::from("nothing kept for a restart with no bootloader: no cache map, or this board"),
        (0, 2) => alloc::string::String::from("the hv keeps the copy for a restart with no bootloader"),
        (0, 3) => alloc::string::String::from("nothing kept for a restart with no bootloader: no device tree at entry"),
        (0, 4) => alloc::string::String::from("nothing kept for a restart with no bootloader: no room for the copy"),
        (0, _) => alloc::string::String::from("nothing kept for a restart with no bootloader: no bootconfig the device tree leads to"),
        (n, _) => alloc::format!("the kernel keeps A#{n} bytes at G#{:X} for a restart with no bootloader (image A#{}, sealed read-only)", base(), KEPT_IMAGE.load(Ordering::Acquire)),
    };
    let seed = match no_kept_seed() {
        None => alloc::string::String::from("the hv keeps the seed, and a restart is a jump to it"),
        Some(why) => alloc::format!("no kept seed for a restart to jump to: {why}"),
    };
    match (warm(), crate::platform::HANDOVER_KIND.load(Ordering::Relaxed)) {
        (Some(g), _) => alloc::format!("restart: this boot is ferros's own restart from the kernel's kept copy, no bootloader: restart A#{g} of this power-on, A#{} us from the kernel before's last watchdog pet to this one's first; {keeps}; {seed}", crate::platform::HANDOVER_GAP_US.load(Ordering::Relaxed)),
        (None, k) if k == b'S' as u64 => alloc::format!("restart: this boot is a restart thru the seed: A#{} us from the kernel before's last watchdog pet to this one's first, the seed's whole run inside it, against a count of A#{} ticks of 1333 us; {keeps}; {seed}", crate::platform::HANDOVER_GAP_US.load(Ordering::Relaxed), crate::platform::SEED_WDT_COUNT),
        (None, _) => alloc::format!("restart: {keeps}; {seed}"),
    }
}

/// Whether the kept copy still is what the kernel runs: its text and read-only data byte for byte the running ones, its data the values `_entry` kept, and its record the lengths adopted.
/// The image by a plain compare, about 2 MiB of cached reads; the device tree and bootconfig, which have no second copy to compare with, by their BLAKE3 against the one `adopt` took.
fn whole() -> bool {
    let (s, ds, de, snap) = (&raw const _start as usize, &raw const __data_start as usize, &raw const __data_end as usize, &raw const __data_snap as usize);
    let image = base() + keep::PAGE;
    let rec = record();
    // SAFETY: both sides of each compare are the kernel's own mapped memory at the lengths the linker gives.
    let same = |a: usize, b: usize, n: usize| unsafe { core::slice::from_raw_parts(a as *const u8, n) == core::slice::from_raw_parts(b as *const u8, n) };
    rec[keep::W_MAGIC] == keep::MAGIC && rec[keep::W_IMAGE] as usize == KEPT_IMAGE.load(Ordering::Acquire) && KEPT_IMAGE.load(Ordering::Acquire) == de - s && rec[keep::W_ARMED] == 0 && same(s, image, ds - s) && same(snap, image + (ds - s), de - ds) && tail_hash().iter().zip(&KEPT_HASH).all(|(now, then)| *now == then.load(Ordering::Acquire))
}

/// Why a restart may not start from the kernel's own kept copy and goes thru the bootloader instead; None when it may.
/// A restart from the copy runs this same kernel again and shows the bootloader nothing, so it is taken only when that is what a reset would have led to anyway: this slot marked good, no update on its way, nobody waiting for the bootloader.
/// Off the kernel lock (it takes it for the update's stage).
pub fn refusal() -> Option<&'static str> {
    if kept() == 0 {
        return Some("nothing kept");
    }
    if !SLOT_GOOD.load(Ordering::Acquire) {
        return Some("this boot did not find its slot marked good");
    }
    if crate::proving::proving() {
        return Some("this slot is still proving itself");
    }
    // A boot that has not shown what a new slot must show (the GPU ran a job, a frame reached the panel, the attest screen's process is up) may be one nobody can use; a restart from the copy would lead to the same boot again, where the bootloader's is a full power-on of every block.
    if crate::proving::proofs() & ferros_kist::proving::ALL != ferros_kist::proving::ALL {
        return Some("this boot has not yet run a GPU job, put a frame on the panel and started the attest screen");
    }
    if crate::slot::SWITCHED.load(Ordering::Acquire) || crate::update::in_the_slot() {
        return Some("an update or a slot switch was written this session");
    }
    if crate::service::RECOVERY_ASK.load(Ordering::Acquire) != 0 {
        return Some("a recovery request waits");
    }
    if !whole() {
        return Some("the kept copy no longer matches the running kernel");
    }
    None
}

/// Why there is no kept seed to jump to; None when the hv's record is whole and a seed started this kernel. What a boot can say of itself from its first lines on (`said`): two reads, no lock.
fn no_kept_seed() -> Option<&'static str> {
    if kept_hv().is_none() {
        return Some("the hv kept no image this boot (no hv, an hv built before 2026-12-11, or an image it could not keep)");
    }
    if !crate::platform::seed_started() {
        return Some("no seed started this kernel, so the image the hv keeps is a kernel or is not known to be the seed");
    }
    None
}

/// Why a restart asked for may not jump to the hv's kept seed and goes another way; None when it may.
/// These are about the seed and the bootloader, not about the kernel's own kept copy, whose conditions are `refusal`'s and stay with that copy: a jump to the seed starts whatever kernel the vault places, checked, so nothing here asks which kernel runs or what it has proven.
/// Off the kernel lock (it takes it for the update's stage).
pub fn seed_refusal() -> Option<&'static str> {
    if let Some(why) = no_kept_seed() {
        return Some(why);
    }
    // The kept seed is the one this boot's slot held when the gate ran: a slot written since holds another, and only the bootloader starts that one.
    if crate::slot::SWITCHED.load(Ordering::Acquire) || crate::update::in_the_slot() {
        return Some("a boot slot was written or switched this session: the bootloader starts what the slot holds now");
    }
    // The gate's words for recovery and Android are read by the gate, which a jump to the seed does not pass.
    if crate::service::RECOVERY_ASK.load(Ordering::Acquire) != 0 {
        return Some("a recovery request waits");
    }
    None
}

/// Whether a cold restart, a reset thru the bootloader, starts the seed onto this device's vault where no seed is kept to jump to: a seed started this session (its stage word is whole) with no hv under it, so the boot slot holds the seed itself, and nothing has changed what the bootloader starts since (`seed_refusal`'s other reasons).
/// komodo's case (2027-01-01): the seed alone in its slot, so a plain restart there is the kernel's own kept copy and starts no newly stored kernel.
pub fn cold_is_thru_seed() -> bool {
    kept_hv().is_none() && crate::platform::seed_started() && !(crate::slot::SWITCHED.load(Ordering::Acquire) || crate::update::in_the_slot()) && crate::service::RECOVERY_ASK.load(Ordering::Acquire) == 0
}

/// A restart asked by a verified fleet session or over the cable (session.rs, service.rs): a jump to the hv's kept seed when `seed_refusal` has nothing against it; else from the kernel's own kept copy when `refusal` has nothing against that; else the reset thru the bootloader it always was.
pub fn asked(who: &str) -> ! {
    let no_seed = match seed_refusal() {
        None => restart_from(who, hv().expect("the hv's record was whole a moment ago, and nothing writes it"), stub()),
        Some(why) => why,
    };
    if let Some(why) = refusal() {
        crate::flashlog::line(&alloc::format!("restart: {who}: thru the bootloader (no jump to the seed: {no_seed}; the kernel's own kept copy: {why})"));
        crate::platform::reboot();
    }
    restart_from(who, own(), stub())
}

/// The kernel's own kept copy as the hand-over takes it.
fn own() -> From {
    From { image: base() + keep::PAGE, len: KEPT_IMAGE.load(Ordering::Acquire), tree: base() + KEPT_TREE.load(Ordering::Acquire), hv_bootconfig: None, seed: false }
}

/// The hv's kept image as the hand-over takes it, when its record is whole: a seed where a seed started this kernel (`platform::seed_started`), else a kernel.
fn hv() -> Option<From> {
    let (len, bc) = kept_hv()?;
    Some(From { image: crate::board::hv_kept_image(), len: (len + 7) & !7, tree: crate::board::hv_kept_dtb(), hv_bootconfig: Some(bc), seed: crate::platform::seed_started() })
}

/// What a restart starts from: the image and its length (a whole number of words), the device tree handed to it, for the hv's copy the bootconfig's length (it is put where the hv's tree points, and the gate's mark answers 7), and whether the image is the seed.
struct From {
    image: usize,
    len: usize,
    tree: usize,
    hv_bootconfig: Option<usize>,
    seed: bool,
}

/// Power + volume up: kill everything and start ferros again from a kept image, the hv's when it kept one, else the kernel's own when `refusal` has nothing against it; with neither, a reset thru the bootloader. `stub`: where the copy stub runs (the running `Boot`'s, clear of any image).
pub fn restart(stub: usize) -> ! {
    let from = match hv() {
        Some(from) => from,
        None => match refusal() {
            None => own(),
            Some(why) => {
                crate::platform::pstore(b"ferros: power + volume up: no kept image to start from; rebooting thru the bootloader\n");
                crate::flashlog::line(&alloc::format!("restart: power + volume up: thru the bootloader ({why})"));
                crate::platform::reboot();
            }
        },
    };
    restart_from("power + volume up", from, stub)
}

fn restart_from(who: &str, from: From, stub: usize) -> ! {
    // The kept log's word for which way this restart goes, before the kill: nothing may allocate or write the flash after it.
    crate::flashlog::line(&match (from.seed, from.hv_bootconfig.is_some()) {
        (true, _) => alloc::format!("restart: {who}: ferros's own restart, no bootloader, by a jump to the hv's kept seed, which reads the kernel from the vault and checks it; the watchdogs given A#{} ticks for it", crate::platform::SEED_WDT_COUNT),
        (false, true) => alloc::format!("restart: {who}: ferros's own restart, no bootloader, from the hv's kept image, a kernel"),
        (false, false) => alloc::format!("restart: {who}: ferros's own restart, no bootloader, from the kernel's kept copy"),
    });
    crate::platform::pstore(if from.seed { b"ferros: restarting thru the seed, no bootloader\n" as &[u8] } else { b"ferros: restarting, no bootloader\n" });
    crate::platform::crumb(0xE7);
    // The store locked and memory zeroed; the workers go off inside the scrub (and here when the scrub had nothing to do).
    crate::platform::before_reset();
    crate::smp::stop_all();
    crate::keys::wipe_for_restart();
    unsafe {
        // The copy overwrites the vector table: no interrupt may land mid-copy. The new image re-arms the killswitch first thing.
        core::arch::asm!("msr daifset, #2");
    }
    for &s in &DENY {
        crate::s2mpu::deny_all(s);
    }
    // The hv's mailbox emptied: the new kernel finds no core parked there and starts each worker by PSCI CPU_ON (platform::start_core), as the stop above left them.
    for c in 0..9usize {
        for w in 0..4 {
            unsafe { write_volatile((crate::board::hv_mailbox() + c * 32 + w * 8) as *mut u64, 0) };
        }
    }
    unsafe {
        // The stub copied while the caches are on, as RELOAD copies it; the hand-over below writes every dirty line back.
        let s = &raw const crate::service::ferros_reload_stub as usize;
        let s_len = &raw const crate::service::ferros_reload_stub_end as usize - s;
        core::ptr::copy_nonoverlapping(s as *const u8, stub as *mut u8, s_len);
    }
    // The last pet before the copy stub, stamped for the next kernel's arm_safety: the copy and its boot run unpetted.
    // Before a seed, the long count: the seed's whole run lies between this pet and the next kernel's first (`platform::SEED_WDT_COUNT` has the arithmetic).
    if from.seed {
        crate::platform::handover_stamp_seed();
    } else {
        crate::platform::handover_stamp(b'X');
    }
    crate::cachemap::off_for_handover();
    unsafe {
        // With the MMU off these stores go straight to DRAM.
        match from.hv_bootconfig {
            // The hv's copy: the bootconfig where the kept device tree's initrd range points (as the jump puts it), then the gate's mark.
            Some(bc) => {
                for k in 0..bc {
                    write_volatile((crate::board::LOW_BOOTCONFIG + k) as *mut u8, read_volatile((crate::board::hv_kept_bootconfig() + k) as *const u8));
                }
                let g = crate::board::hv_gate_mark();
                write_volatile(g as *mut u64, GATE_MARK);
                write_volatile((g + 8) as *mut u64, ANSWER_RESTART);
            }
            // The kernel's own: its record counts this restart and is armed for the one entry that follows (`early`). No gate mark: nothing would take a stale one away on a boot with no hv.
            None => {
                let r = base();
                write_volatile((r + keep::W_GENERATION * 8) as *mut u64, read_volatile((r + keep::W_GENERATION * 8) as *const u64) + 1);
                write_volatile((r + keep::W_ARMED * 8) as *mut u64, 1);
            }
        }
        core::arch::asm!(
            "dsb sy",
            "ic iallu",
            "dsb sy",
            "isb",
            "br {stub}",
            stub = in(reg) stub,
            in("x0") from.image,
            in("x1") LINK_BASE,
            in("x2") from.len,
            in("x3") from.tree,
            options(noreturn)
        );
    }
}
