//! The stower (docs/KISTS.md "The stower"; owner 2026-11-10: "complete the on device compile and seal", "ship the first kist proper"): it stows, updates and unstows the person's kists, and brings back the capsules a restored list names. Never the map (KISTS.md: the map holds none of a kist's rights): the map's Kists page asks it, on the `kists` endpoint.
//!
//! A stow is SANDBOX.md's lifecycle with nothing skipped, each stage told to the page:
//! 0. **fetching**: the capsule over plain HTTP (net.rs), straight into the vault in pieces of one transfer (`capsules.<blake3>`, the device's), hashed as it passes (ferros_kist::fetch::Intake), never held whole; the last piece is held back, so nothing is kept before its signature is checked;
//! 1. **checking its signature**: its blake3 and size the directory's, its developer and option the entry's, and every egg (Ed25519, Falcon-512, SPHINCS+) against the developer bundle the capsule carries (`kb`), its Ed25519 key the kist's developer (fgtw::pq; owner 2026-11-10: "no single eggs"); that bundle's commitment the one the person's list pins for that developer, or none pinned yet (trust on first stow: ferros_kist `capsule::admit`); then the last piece commits it;
//! 2. **checking its code**: the kernel reads it back from the vault, gates it where it lies and runs the sandbox checker over its masked code, once (`ferros_sys::stow_kist`); native code is a development build and is refused ("this kist is a development build and can't be stowed from the network");
//! 3. **sealing it to this device**: the kernel's keyed seal, kept in the vault's `sealed` list, the only thing a launch checks;
//! 4. **storing**: the kist in the person's list (`kists.list`), with where it came from (`source`) and when (the stored field `installed`), the answers it had (or kept from an unstow) standing, and its developer's bundle pinned there at their first kist (`Kists::trust`; an unstow keeps the pin);
//! 5. **done**, or the failure and why (the capsule's bytes dropped from the vault on any failure).
//!
//! **Stowing** a kist offered over USB (docs/KISTS.md "Stowing"; owner, 2026-11-11: "Just seems to me that we should just make a proper checked path and start using it", "the proper term for installing a kist is stow"): the host (tools/ferros-send) carries the capsule into `capsules.` thru the kernel (PT `ferros.kist.offer`) and offers it; the offers' watcher takes it (SYS_OFFER) as a job, which runs stages 1 to 3 exactly as above (the capsule read back from the vault and hashed as it passes, in place of the fetch; native code taken unchecked on a development build only, `ferros_sys::stow_check`), then waits at `STAGE_ASKING` for the person: the map shows the offer (op 6) with Stow and Cancel (op 5). Stow is stage 4; Cancel drops its bytes. Each state goes to the kernel, which answers the host's held read. Nothing is in the person's list before Stow.
//!
//! An unstow takes the kist out of the person's list, its answers kept (ferros_kist `Kists::remove`: asked once, ever), and drops its capsule; the identity service carries the removal to the person's other devices. A restore (the person's list came back from their fleet after a reset, payloads/fgtw space.rs) fetches each capsule the list names that this device lacks, from the fleet's own devices first (the owner's order; `fleet_get`, fgtw op 38), then its recorded source, then the directory, through the same stages. The stower answers the fleet's asks of this device too (`fleet_answer`, fgtw ops 39 and 40).
//!
//! Nothing here asks on a timer (owner, 2026-11-10: "No polling!"): the page holds a doorbell (op 0) answered when anything it shows changes; the worker sleeps on a word until a job comes; a restore follows the identity service's own doorbell (fgtw op 21); the kernel tells each stage of its check on a word (`wait_world`). The one timer is net.rs's: ip has no held receive yet.
//!
//! Started by the kernel once a person has attested, with its own grants (service.rs `kists_grants`; init's page is full): 0 console, 1 use udp, 2 the vault scope `capsules.`, 3 the vault scope `kists.`, 4 serve `kists`, 5 use fgtw, 6 the Stow right (also SYS_OFFER's: the offers over USB), 7 use icons (the icon decoder, std/icondec).
//!
//! `kists` ops (the map's, first byte):
//! - 0 [count u32 LE]: the doorbell. Answered at once with the status when its count is not the caller's, else held until it changes: [count u32 LE][directory: 0 not read, 1 fetching, 2 read, 3 not reachable][1 the directory's signature checked, 0 not (the project key not pinned yet)][jobs n][per job: kind (0 stow, 1 unstow, 2 restore, 3 an offer to stow, 4 clearing what a kist kept), stage (`STAGE_*`; 8 an offer waiting on the person), why (`WHY_*`), the capsule 32, bytes so far u64 LE, bytes in all u64 LE, name length, name], then per job again: [who length, who] (the developer whose other kists a refused key differs from, `WHY_OTHER_KEY`; empty for any other job), then the directory's generation u32 LE (moved each time a directory is read: the page reads the rows again).
//! - 1: fetch the directory again and look for missing capsules again (the page opened) → [0].
//! - 2 [from]: the directory's entries from `from` → [entries in all][n][per entry: capsule 32, developer 32, option 32, size u64 LE, the version's part count u8 then each part u64 LE (as its capsule's signed declaration writes it, leading zeros and all; at most 255 parts), name length, name, about length, about], as many as fit one reply (4000 bytes: an entry is at most A#2275, so one always fits), then per entry again its channel (`ferros_kist::channel`: 0 release, 1 development; a reader from before 2026-11-28 reads its n entries and leaves these, and a reply without them is all releases). The directory lists a kist's release and its development build each as an entry of its own; which one the person is offered is the map's (ferros_kist `update_of`). Until 2026-11-10 the version was three u16 (major, minor, patch).
//! - 3 [capsule 32]: stow (or update to) the directory's entry with that capsule → [0 queued, 1 not in the directory, 2 already under way, 3 too many under way].
//! - 4 [developer 32][option 32][flags, optional]: unstow that kist, with its sheet's choices (`UNSTOW_*`: bit 0 clear what it kept for itself, bit 1 forget its answers, bit 2 this device only; none sent is none of them) → [0 queued, 1 not stowed, 2 already under way, 3 too many under way].
//! - 11 [developer 32][option 32]: clear what that kist or puck kept for itself and leave it stowed (its own vault domain dropped whole; its place in the list, its answers and its capsule stay; the map stops it first and nothing starts it again) → [0 queued, 1 not stowed, 2 already under way, 3 too many under way]. A job of kind 4, straight to the storing stage, then done or failed.
//! - 7 [developer 32][option 32]: what that kist kept for itself, its own vault domain (`ferros_sys::kist_domain_size`) → [0][bytes u64 LE][values u64 LE], or [1] refused (nobody present, no vault process).
//! - 5 [capsule 32][1 Stow, 0 Cancel]: the person's answer to the offer on the glass → [0 taken, 1 no such offer waiting on them].
//! - 6 [capsule 32]: the offer as the page shows it (`offer_reply`) → [0][length u64 LE][flags, bit 0 native][developer 32][version parts u8, each u64 LE][name length, name][developer's name length, name][wants n][per want: right, reason length, reason], or [1] when that capsule is no offer waiting on the person.
//! - 10 [from u32 LE]: the capsules the person's list names that this device lacks (`State::missing`), from the `from`-th → [how many in all u32 LE][n u8][n capsules, 32 bytes each], as many as fit one reply (124). The map shows each one's circle in the not-loaded look until a job brings it (docs/KISTS.md "The loading pie and the not-loaded look"); read again whenever the status's last word (the deck's generation) moves.
//! - 9: fetch the system update (docs/FLASHER.md "Updating while locked" (a), "The programs ride with the kernel"): the release from get.ferros.org, then each of ferros's programs the kernel asks for and this board's boot image, each by its BLAKE3, handed to the kernel as they come (`fetch_update`), which checks them all; the page reads the kernel's state (ferros_sys::update::state) → [0 queued, 1 refused: only the system's settings ask]. The doorbell rings as they come and when the kernel's check ends.
//! - 8 [1 on, 0 off]: developer mode as the map has it (its Developer page there: always on a development build, after the twelve taps on a release build) → a VSF document in the reply form (ferros_kist::offer::developer: `error`, `why`, `on` as the stower has it now). Only a caller holding the Settings capability and not a kist is taken (SYS_CALLER); anyone else is answered `error` true and changes nothing.
//!
//! **Auto-stow** (docs/KISTS.md "Stowing"; owner, 2026-11-17: "Should be a way to auto-stow in developer mode, just sayin'"): in developer mode (`developer_mode`: a development build, or the map said so), an offer over USB that passes every check is stowed without the person's tap, on the tap's own path (`answer`), its end told to the kernel as STOWED with `offer::AUTO`, and a console and flash-log line naming the kist and its version. A refusal is a refusal as before. The decision is the stower's: no host asks for it.
//!
//! **A signed offer** (docs/KISTS.md "A signed offer"; owner, 2026-12-09: "get that tap to stow thing gone so you can do it without me"; ferros_kist::host): an offer the kernel verified as signed by a computer the person admitted (`ferros_sys::offer::signer`, asked of the kernel's live list at each point it is acted on) passes every check an offer passes, then two more (`ferros_kist::host::rule_for`): it must be an update of a kist the person's list already holds under the same developer key and option, and its version must not be older than the one stowed. It is then stowed on the tap's own path with no tap; anything else refuses it with its reason. It is never put to the person. Its end is said in the flash log with the computer's name, the kist, its version and its capsule's first bytes; the kernel posts the Deck's note.

#![no_std]
#![no_main]

extern crate alloc;

mod net;

use alloc::string::String;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use ferros_kist::directory::{Directory, Entry};
use ferros_kist::fetch::{Body, Intake, Taken};
use ferros_sys::{cap, console, freq, now, sleep_until, ERR, NOTHING};

const S_UDP: u64 = 1;
const S_CAPSULES: u64 = 2;
const S_KISTS: u64 = 3;
const S_SERVE: u64 = 4;
const S_FGTW: u64 = 5;
const S_STOW: u64 = 6;
/// The icon decoder (std/icondec): a kist's icon decoded once at stow (2026-11-20).
const S_ICONS: u64 = 7;

/// The heap: the directory, the person's list, a capsule's first bytes (64 KiB), the eggs' checks.
/// The heap's ceiling in the image header: what the device holds (ferros_sys::HEAP_DEVICE, docs/NO-CEILINGS.md step 3; the kernel takes the least of it and its pool), refused only when the device is out. Addresses only: the kernel maps the start at spawn and the rest as the heap grows (SYS_ARC, ferros_heap::ArcHeap). Until docs/NO-CEILINGS.md step 1 the heap was a static array of 4 MiB, held whole from spawn to end.
const HEAP_CEILING: usize = ferros_sys::HEAP_DEVICE;
/// The worker's stack: SPHINCS+ and Falcon verification, the list parsed through vsf.
const WORK_STACK: usize = 1 << 19;
/// The space watcher's stack: two small calls.
const WATCH_STACK: usize = 1 << 14;
/// One vault transfer (ferros_sys::STORE_MAX): a capsule goes in pieces of this.
const PIECE: usize = ferros_sys::STORE_MAX;

#[repr(C, align(64))]
struct Region<const N: usize>(UnsafeCell<[u8; N]>);
unsafe impl<const N: usize> Sync for Region<N> {}
static WORKER_STACK: Region<WORK_STACK> = Region(UnsafeCell::new([0; WORK_STACK]));
static WATCHER_STACK: Region<WATCH_STACK> = Region(UnsafeCell::new([0; WATCH_STACK]));
/// The offers' watcher's stack: two small calls and a job pushed.
static OFFER_STACK: Region<WATCH_STACK> = Region(UnsafeCell::new([0; WATCH_STACK]));
/// The fleet answerer's stack (`fleet_answer`): its buffer is on the heap.
static ANSWER_STACK: Region<WATCH_STACK> = Region(UnsafeCell::new([0; WATCH_STACK]));
/// The fleet probe's stack (`fleet_probe`): its piece is on the heap.
static PROBE_STACK: Region<WATCH_STACK> = Region(UnsafeCell::new([0; WATCH_STACK]));
/// The link watcher's stack (`link_watch`): one held call and a line.
static LINK_STACK: Region<WATCH_STACK> = Region(UnsafeCell::new([0; WATCH_STACK]));
/// A capsule's piece over the fleet (fgtw ops 38 and 40, payloads/fgtw `CAPSULE_PIECE`, the same): one `capsule_piece` frame over Photon Transport, which carries it in its own BLAKE3-checked pieces.
const FLEET_PIECE: usize = 1 << 16;
/// The piece being filled: in the arc (.bss), where a syscall's bytes land (never the heap's start, a DMA region in some processes; here the heap is in the arc too).
static PIECE_BUF: Region<PIECE> = Region(UnsafeCell::new([0; PIECE]));

unsafe extern "C" {
    /// The end of .bss (payload.ld): the heap starts there, in the zeroed tail the kernel maps after it.
    static __bss_end: u8;
}

#[global_allocator]
static ALLOC: ferros_heap::ArcHeap<ferros_heap::Kernel> = ferros_heap::ArcHeap::new(ferros_heap::Kernel);

/// The ferros project key's public bundle (`KeyBundle::to_bytes`), every scheme, that signs the directory (ferros_kist::directory::verify_directory). Not pinned yet (owner, 2026-11-10: "the project public bundle ... isn't pinned yet"): until it is, the directory is read unchecked and the page says so. A directory vouches for nothing either way: every capsule's own eggs are checked against the developer bundle it carries and the person's pin for that developer (below), so an unchecked directory can list nothing that stows unchecked. tools/kistcat publishes it UNSIGNED (`build --unsigned`) until the project key is chosen.
const PROJECT_BUNDLE: &[u8] = &[];
// No list of developers is built into the OS (owner, 2026-11-10: trust on first stow): a kist carries its developer's whole public bundle (`kb`), its eggs are checked against that, and the person's list pins the bundle's commitment for that developer at their first kist (ferros_kist `capsule::admit`, `Kists::trust`). Photon's release key stays trusted as fgtw pins it.

/// The kinds of job.
const KIND_STOW: u8 = 0;
const KIND_UNSTOW: u8 = 1;
const KIND_RESTORE: u8 = 2;
/// A kist offered over USB to stow (docs/KISTS.md "Stowing"): checked as one from the directory is, then held at `STAGE_ASKING` until the person says Stow or Cancel on the glass (op 5).
const KIND_OFFER: u8 = 3;
/// What a stowed kist or puck kept for itself cleared, the kist left stowed (op 11; owner, 2026-12-30: "prolly be a good idea to have a clear data without unstow option too").
const KIND_CLEAR: u8 = 4;

/// A job's stages, as the page shows them.
const STAGE_QUEUED: u8 = 0;
const STAGE_FETCHING: u8 = 1;
const STAGE_SIGNATURE: u8 = 2;
const STAGE_CODE: u8 = 3;
const STAGE_SEALING: u8 = 4;
const STAGE_STORING: u8 = 5;
const STAGE_DONE: u8 = 6;
const STAGE_FAILED: u8 = 7;
/// An offer checked and on the glass, waiting for the person's Stow or Cancel: neither under way nor finished (`finished`), so it never gives way to another job and holds no worker.
const STAGE_ASKING: u8 = 8;

/// Whether a job has ended (done or failed): it may give way to a new one, and another job for its capsule may start.
fn finished(stage: u8) -> bool {
    stage == STAGE_DONE || stage == STAGE_FAILED
}

/// Why a job failed (the page words each): ferros_kist::offer::why, shared with the map and `ferros send`.
use ferros_kist::offer::why::{BROKEN as WHY_BROKEN, CHECKER as WHY_CHECKER, EGGS as WHY_EGGS, ENTRY as WHY_ENTRY, MISSING as WHY_MISSING, NATIVE as WHY_NATIVE, NATIVE_HERE as WHY_NATIVE_HERE, NETWORK as WHY_NETWORK, NOT_CLEARED as WHY_NOT_CLEARED, NOBODY as WHY_NOBODY, NOT_ADMITTED as WHY_NOT_ADMITTED, SESSION_OVER as WHY_SESSION_OVER, NOT_ITS_KEYS as WHY_NOT_ITS_KEYS, NOT_KIST as WHY_NOT_KIST, NOT_LISTED as WHY_NOT_LISTED, NOT_NAMED as WHY_NOT_NAMED, NO_BUNDLE as WHY_NO_BUNDLE, OTHER_KEY as WHY_OTHER_KEY, ROOM as WHY_ROOM, SEAL as WHY_SEAL, SIZE as WHY_SIZE, VAULT as WHY_VAULT};

/// The most jobs the page lists (finished ones give way first): one reply holds them, and the map holds sixteen circles.
const JOBS_MAX: usize = 1 << 4;
/// The most doorbells held (fgtw's op 21 holds eight): one map, with room.
const WATCHERS_MAX: usize = 1 << 3;

#[derive(Clone)]
struct Job {
    kind: u8,
    capsule: [u8; 32],
    developer: [u8; 32],
    option: [u8; 32],
    name: String,
    stage: u8,
    why: u8,
    got: u64,
    total: u64,
    /// For `WHY_OTHER_KEY`: the developer the person trusted, as their pin names them (ferros_kist `capsule::pin_name`); empty otherwise.
    who: String,
    /// An offer's: what its checks found, kept for the page (op 6) and for the stow; and the person's answer once given (op 5), true Stow, false Cancel.
    offered: Option<Offered>,
    answer: Option<bool>,
    /// An unstow's choices from its sheet (`UNSTOW_*`; op 4's flags).
    unstow: u8,
    /// An offer's Stow said by the stower itself, the device in developer mode (`developer_mode`; docs/KISTS.md "Stowing", auto-stow), not by the person's tap.
    auto: bool,
    /// Whether it is a puck (its declaration wants the puck right): None until its declaration has been read (a stow from the directory, an offer before its check). With `developer` and `option`, the deck's (kind, thing) for its loading pie.
    puck: Option<bool>,
    /// The loading pie's three shares (the deck's; owner, 2026-11-24, memory deck_loading_pie): blue the download, green the optimisation and verification, red the final steps, each Q15 (0 not started, [`WHOLE`] done). Moved only by `stage` and `red`, as the work moves.
    pie: [u16; 3],
}

/// A share of the loading pie done whole (Q15).
const WHOLE: u16 = 1 << 15;

/// `got` of `total` as a Q15 share. A total not known yet (a restore before the host gave the length) is no share at all.
fn q15(got: u64, total: u64) -> u16 {
    // WHY the guard: division by a length not known yet (0), which says nothing of how far the work is.
    if total == 0 {
        return 0;
    }
    ((got << 15) / total) as u16
}

/// The loading pie's shares after a job moved to `st` with `got` of `total` bytes (the stage's byte count, where it has one; a stage with none is 0 until it ends, then whole).
/// - blue, the download: the fetch's bytes; whole from its end on (an offer's bytes came over USB before its job began: whole from the start).
/// - green, the optimisation and verification: a quarter for the signature (an offer's read-back hashed as it passes), half more as the kernel reads the capsule back, the last quarter when its checker has passed (the seal begins).
/// - red, the final steps (seal, store, register): a third once sealed, two thirds once the person's list is written ([`red`]), whole when done.
fn shares(kind: u8, st: u8, got: u64, total: u64, was: [u16; 3]) -> [u16; 3] {
    let quarter = WHOLE >> 2;
    let third = WHOLE / 3;
    let blue_start = if kind == KIND_OFFER { WHOLE } else { 0 };
    match st {
        STAGE_QUEUED => [blue_start, 0, 0],
        STAGE_FETCHING => [q15(got, total), 0, 0],
        STAGE_SIGNATURE if kind == KIND_OFFER => [WHOLE, q15(got, total) >> 2, 0],
        STAGE_SIGNATURE => [WHOLE, 0, 0],
        STAGE_CODE => [WHOLE, quarter + (q15(got, total) >> 1), 0],
        STAGE_SEALING => [WHOLE, WHOLE, 0],
        STAGE_STORING => [WHOLE, WHOLE, third],
        STAGE_DONE => [WHOLE; 3],
        // Failed, or an offer waiting on the person: where it stood.
        _ => was,
    }
}

/// An unstow's choices (op 4's flags byte; docs/KISTS.md "The unstow sheet"; owner, 2026-11-12: "ask if the user wants to clear data? and if so, what categories?"): what it kept for itself cleared (its own vault domain, dropped whole at once: gone means gone); the person's answers forgotten (everywhere only: they are the person's on every device); this device only (the kist left in the person's list and off this device's deck, `ferros_kist::Hidden`). No flags byte (a map from before) is none of them: today's unstow, everything kept, everywhere.
const UNSTOW_CLEAR_DATA: u8 = 1;
const UNSTOW_FORGET_ANSWERS: u8 = 1 << 1;
const UNSTOW_HERE_ONLY: u8 = 1 << 2;

/// A checked offer, as the person sees it on the glass and as it goes into their list at Stow.
#[derive(Clone)]
struct Offered {
    decl: ferros_kist::Decl,
    version: ferros_kist::Version,
    /// Its channel as its signed declaration gives it (`ferros_kist::channel_of`), kept in the person's list at Stow.
    channel: u8,
    admitted: ferros_kist::capsule::Admitted,
    /// Native, unchecked machine code, taken on a development build only (the kernel's `stow::NATIVE`).
    native: bool,
}

struct State {
    /// The status's change count: the doorbell's.
    count: u32,
    watchers: Vec<[u8; 32]>,
    /// 0 not read, 1 fetching, 2 read, 3 not reachable.
    dir_state: u8,
    dir_checked: bool,
    dir: Option<Directory>,
    /// Moved on each time a directory is read: the page reads the rows again when it moves (a read that went 2 → 1 → 2 between two of its doorbells no longer leaves it the rows it had).
    dir_gen: u32,
    dir_wanted: bool,
    /// A restore pass asked from outside (the space moved or its first pull settled, the page opened, the start): a fresh round, every capsule still missing tried again.
    restore_wanted: bool,
    /// The last pass could not queue every missing capsule (`JOBS_MAX` slots under way): another pass of the same round once the worker has nothing queued, for the capsules not yet tried (`tried`).
    restore_more: bool,
    /// The capsules a restore job was made for in this round: a pass of the same round (`restore_more`) passes them by, so one that failed is not fetched again until the next fresh round.
    tried: Vec<[u8; 32]>,
    /// The system update asked for (op 9): the worker fetches it next.
    update_wanted: bool,
    /// What the device lacks is fetched (`heal`): at this process's start, and again when a link comes up after the network failed one (`heal_owed`).
    heal_wanted: bool,
    /// A heal ended for the network and no link has come up since.
    heal_owed: bool,
    jobs: Vec<Job>,
    /// The fleet's ask for a capsule's first piece, made on its own thread while the worker asks the web (`fleet_probe`).
    probe: Probe,
    /// The fleet answered nobody in time during this restore pass: not asked again until the next pass (the space moved, the page opened), so devices only heard never hold a capsule up.
    fleet_quiet: bool,
    /// A restore ended for the network (no network, or its download broke off) and no link has come up since: the next one that does starts a fresh round (`link_watch`; ferros_kist::retry).
    owed: bool,
    /// Downloads that broke in transit, each kept to go on by range from the same URL (`bring`, `Partial`): as many as broke, each gone once its capsule is fetched again from anywhere.
    partials: Vec<Partial>,
    /// The capsules the person's list names (as this device shows it) that this device lacks, as the last restore pass found them, less each one restored since (op 10): the kists whose circles are not ready, waiting or arriving (docs/KISTS.md "The loading pie and the not-loaded look").
    missing: Vec<[u8; 32]>,
    /// Moved on each time `missing` changes or an icon is put in the icon index ahead of its capsule (`icons_ahead`): the status's last word, at which the map reads op 10 and the icon index again. Compared for change only, so it wraps.
    deck_gen: u32,
}

/// A capsule's download that broke in transit from a host that answers byte ranges: what `bring` held when it broke, so the next fetch of the same URL asks only the rest (ferros_kist::fetch `resume_from`).
/// In this process's memory only, as the vault's own writer for the capsule's pieces is in the vault process's: a restart of either starts the capsule over.
struct Partial {
    capsule: [u8; 32],
    url: String,
    /// The hashes and the first bytes as far as the download came.
    intake: Intake,
    /// The bytes the vault took, in whole pieces.
    written: usize,
    /// The bytes after them, not yet a whole piece.
    tail: Vec<u8>,
}

/// What `bring` holds of a capsule as its bytes pass: the hashes, the piece being filled and how much of it, the bytes the vault took.
struct Take {
    intake: Intake,
    fill: usize,
    written: usize,
    /// The code's kind looked at (`Intake::code_kind`).
    looked: bool,
    /// The bytes the page was last told of.
    told: u64,
}

/// The state the server, the worker and the space watcher share, behind a spin lock (held for a few copies at a time; nothing that waits is done under it).
struct Shared(UnsafeCell<Option<State>>, AtomicBool);
unsafe impl Sync for Shared {}
static STATE: Shared = Shared(UnsafeCell::new(None), AtomicBool::new(false));

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    while STATE.1.swap(true, Ordering::Acquire) {
        core::hint::spin_loop();
    }
    let r = f(unsafe { (*STATE.0.get()).as_mut().unwrap() });
    STATE.1.store(false, Ordering::Release);
    r
}

/// The worker's doorbell: moved on whenever there is something for it.
static WORK: AtomicU64 = AtomicU64::new(0);
/// The kernel's word for the stow it is checking (`ferros_sys::stow_kist`).
static KERNEL_WORD: AtomicU64 = AtomicU64::new(u64::MAX);
/// The offers' doorbell (`ferros_sys::offer::doorbell`): the kernel moves it whenever a host offers a kist over USB.
static OFFER_WORD: AtomicU64 = AtomicU64::new(0);
/// The grants page, for the threads.
static GRANTS: AtomicU64 = AtomicU64::new(0);
/// The links that came up, counted (`link_watch`): a restore job reads it at its start and at its end, so one that came up while the job ran is not missed (ferros_kist::retry `next`).
static UPS: AtomicU64 = AtomicU64::new(0);

/// A development build (`FERROS_PRODUCTION` unset at build, as the map's and the display's `DEV`): developer mode always, as the map's Developer page is always there.
const DEV: bool = option_env!("FERROS_PRODUCTION").is_none();
/// A restore takes native code unchecked, on a development build only (owner, 2026-11-24: "Native, yes."; docs/KISTS.md "Restoring native kists"): Photon, Mahere, Aemulus and Kuaha are native until std apps build masked, and without it a reset device brings none of them back from the network.
/// Only a restore, never a stow from the directory: the capsule is one the person's list already names by its blake3, and every egg checked against the bundle the person pins for its developer before the kernel sees it. A production build refuses native code whatever this says (the kernel's `native_ok` is a development build's alone), except a native kist the ferros key warranted (`warrant_by_hash`; the owner's interim choice of 2026-12-07), which either build checks and seals.
const RESTORE_NATIVE: bool = DEV;

/// Developer mode as the map last said it (op 8): on a release build, the twelve taps on About's version line made Developer a page (the map's `map.dev`, the person's, which only the map reads).
/// Held in RAM only: the map says it again whenever it reaches a stower that started (again).
static DEVELOPER: AtomicBool = AtomicBool::new(false);

/// Whether the device is in developer mode, where an offer over USB that passes every check is stowed without the person's tap (docs/KISTS.md "Stowing", auto-stow; owner, 2026-11-17: "Should be a way to auto-stow in developer mode, just sayin'").
/// The stower's own decision: nothing a host sends asks for it.
fn developer_mode() -> bool {
    DEV || DEVELOPER.load(Ordering::Acquire)
}

fn grants() -> u64 {
    GRANTS.load(Ordering::Relaxed)
}

fn say(t: &[u8]) {
    console(grants(), t);
}

/// A line to the console and the flash log too (`ferros_sys::console_flash`): the icon steps at stow, which a reset must not take with it (the Pro, 2026-11-20, b1060).
fn keep(t: &str) {
    ferros_sys::console_flash(grants(), t.as_bytes());
}

/// An `hp`'s first four bytes, to name an icon in a line.
fn hp_short(hp: &ferros_thing::Hp) -> alloc::string::String {
    alloc::format!("G#{:08X}", u32::from_be_bytes(hp.as_bytes()[..4].try_into().unwrap()))
}

fn kick() {
    WORK.fetch_add(1, Ordering::AcqRel);
    ferros_sys::wake(&WORK, 1);
}

/// The status, as op 0 answers it.
fn status(s: &State) -> Vec<u8> {
    let mut r = Vec::with_capacity(8 + s.jobs.len() * 96);
    r.extend_from_slice(&s.count.to_le_bytes());
    r.push(s.dir_state);
    r.push(s.dir_checked as u8);
    r.push(s.jobs.len() as u8);
    for j in &s.jobs {
        r.extend_from_slice(&[j.kind, j.stage, j.why]);
        r.extend_from_slice(&j.capsule);
        r.extend_from_slice(&j.got.to_le_bytes());
        r.extend_from_slice(&j.total.to_le_bytes());
        // WHY: a name is at most 32 bytes here (the page's row), a length byte.
        let n = &j.name.as_bytes()[..j.name.len().min(32)];
        r.push(n.len() as u8);
        r.extend_from_slice(n);
    }
    // After the jobs (a page from before reads to the last job and stops): per job, whose other kists a refused one's key differs from (`WHY_OTHER_KEY`), its length then its bytes, empty for any other.
    for j in &s.jobs {
        // WHY: a developer's name is at most 32 bytes here (the page's line), a length byte.
        let w = &j.who.as_bytes()[..j.who.len().min(32)];
        r.push(w.len() as u8);
        r.extend_from_slice(w);
    }
    // The directory's generation (u32 LE): the page reads the rows again whenever it moves.
    r.extend_from_slice(&s.dir_gen.to_le_bytes());
    // Then the loading pie's trailer (the deck's, agreed 2026-11-24; docs/KISTS.md), per job in job order: [kind hi 32: kinds::KIST or kinds::PUCK][thing ht 32: ferros_thing::kist(developer, option)][blue u16 LE][green u16 LE][red u16 LE], each share Q15 (1 << 15 whole). A job whose thing is not known yet (its declaration not read) sends an all-zero kind and thing.
    for j in &s.jobs {
        match j.puck {
            Some(puck) if j.developer != [0; 32] => {
                r.extend_from_slice(if puck { ferros_thing::kinds::PUCK } else { ferros_thing::kinds::KIST }.as_bytes());
                r.extend_from_slice(ferros_thing::kist(&j.developer, &j.option).as_bytes());
            }
            _ => r.extend_from_slice(&[0; 64]),
        }
        for p in j.pie {
            r.extend_from_slice(&p.to_le_bytes());
        }
    }
    // Last, the deck's generation (u32 LE; `State::deck_gen`): the map reads the missing capsules (op 10) and the icon index again whenever it moves. A map from before reads its jobs' trailer and stops.
    r.extend_from_slice(&s.deck_gen.to_le_bytes());
    r
}

fn reply(token: &[u8; 32], msg: &[u8]) {
    ferros_sys::reply(token, msg);
}

/// The status changed: its count moves and every held doorbell is answered.
fn ring() {
    let (msg, tokens) = with(|s| {
        s.count = s.count.wrapping_add(1);
        (status(s), core::mem::take(&mut s.watchers))
    });
    for t in &tokens {
        reply(t, &msg);
    }
}

/// A job's stage (and its bytes) changed.
fn stage(job: usize, st: u8, got: u64, total: u64) {
    with(|s| {
        if let Some(j) = s.jobs.get_mut(job) {
            j.stage = st;
            j.got = got;
            j.total = total;
            j.pie = shares(j.kind, st, got, total, j.pie);
        }
    });
    ring();
}

/// The final steps' share past the seal: `thirds` of red (2 once the person's list is written; whole is `stage`'s at done).
fn red(job: usize, thirds: u16) {
    with(|s| {
        if let Some(j) = s.jobs.get_mut(job) {
            j.pie[2] = (WHOLE / 3) * thirds;
        }
    });
    ring();
}

/// A job's kind on the deck, once its declaration is read: a puck or a kist.
fn set_puck(job: usize, developer: &[u8; 32], option: &[u8; 32], puck: bool) {
    with(|s| {
        if let Some(j) = s.jobs.get_mut(job) {
            j.developer = *developer;
            j.option = *option;
            j.puck = Some(puck);
        }
    });
}

fn fail(job: usize, why: u8) {
    with(|s| {
        if let Some(j) = s.jobs.get_mut(job) {
            j.stage = STAGE_FAILED;
            j.why = why;
        }
    });
    ring();
}

/// The job's `who`: the developer a refused kist's key differs from.
fn set_who(job: usize, who: String) {
    with(|s| {
        if let Some(j) = s.jobs.get_mut(job) {
            j.who = who;
        }
    });
}

/// A refusal of `ferros_kist::capsule::admit` as the page's reason (and the developer's name for a key other than the pinned one), said on the console in full.
fn refused(job: usize, r: &ferros_kist::capsule::Refused) -> u8 {
    use ferros_kist::capsule::Refused;
    let mut l = Vec::new();
    l.extend_from_slice(b"kists: refused: ");
    l.extend_from_slice(ferros_kist::capsule::refusal_words(r).as_bytes());
    l.push(b'\n');
    say(&l);
    match r {
        Refused::NoBundle => WHY_NO_BUNDLE,
        Refused::NotItsKey => WHY_NOT_ITS_KEYS,
        Refused::Eggs => WHY_EGGS,
        Refused::OtherKey(p) => {
            set_who(job, ferros_kist::capsule::pin_name(p));
            WHY_OTHER_KEY
        }
    }
}

/// An answer to the offer on the glass (`capsule`, or whichever offer is there for None): Stow or Cancel, the person's (op 5) or the stower's own in developer mode (`auto`); its job queued again for the worker, which stows or drops it (`offer_answer`). False when no such offer waits on an answer.
fn answer(s: &mut State, capsule: Option<&[u8; 32]>, stow: bool, auto: bool) -> bool {
    match s.jobs.iter_mut().find(|j| j.kind == KIND_OFFER && j.stage == STAGE_ASKING && capsule.is_none_or(|c| j.capsule == *c)) {
        Some(j) => {
            j.answer = Some(stow);
            j.auto = auto;
            j.stage = STAGE_QUEUED;
            true
        }
        None => false,
    }
}

/// Room for one more job: the oldest finished one gives way. False when every slot is under way.
fn make_room(s: &mut State) -> bool {
    if s.jobs.len() < JOBS_MAX {
        return true;
    }
    match s.jobs.iter().position(|j| finished(j.stage)) {
        Some(i) => {
            s.jobs.remove(i);
            true
        }
        None => false,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn payload_main(grants: u64, _input: u64, _input_len: u64) -> ! {
    // The tables of `&str` and the vtables are absolute words: relocated before anything reads them.
    unsafe { ferros_sys::relocate() };
    unsafe { ALLOC.init((&raw const __bss_end) as usize, _input as usize, _input_len as usize) };
    GRANTS.store(grants, Ordering::Relaxed);
    unsafe { *STATE.0.get() = Some(State { count: 0, watchers: Vec::new(), dir_state: 0, dir_checked: false, dir: None, dir_gen: 0, dir_wanted: false, restore_wanted: true, restore_more: false, tried: Vec::new(), update_wanted: false, heal_wanted: true, heal_owed: false, jobs: Vec::new(), probe: Probe::Idle, fleet_quiet: false, owed: false, partials: Vec::new(), missing: Vec::new(), deck_gen: 0 }) };
    ferros_sys::thread_spawn(worker, unsafe { &mut *WORKER_STACK.0.get() }, grants);
    ferros_sys::thread_spawn(space_watch, unsafe { &mut *WATCHER_STACK.0.get() }, grants);
    ferros_sys::thread_spawn(offer_watch, unsafe { &mut *OFFER_STACK.0.get() }, grants);
    ferros_sys::thread_spawn(fleet_answer, unsafe { &mut *ANSWER_STACK.0.get() }, grants);
    ferros_sys::thread_spawn(fleet_probe, unsafe { &mut *PROBE_STACK.0.get() }, grants);
    ferros_sys::thread_spawn(link_watch, unsafe { &mut *LINK_STACK.0.get() }, grants);
    say(b"kists: serving the stower (kists); a restore follows the identity service\n");
    serve(grants)
}

/// The `kists` endpoint: every op answered at once (the work is the worker's), the doorbell held.
fn serve(grants: u64) -> ! {
    let mut req = [0u8; 128];
    let mut tok = [0u8; 32];
    loop {
        let n = ferros_sys::recv(cap(grants, S_SERVE), &mut req, &mut tok, false);
        if n == ERR || n == NOTHING || n == 0 {
            continue;
        }
        // WHY: `n` is what the caller sent, which may be more than the buffer took.
        let got = (n as usize).min(req.len());
        let m = &req[..got];
        match m[0] {
            0 if got >= 5 => {
                let theirs = u32::from_le_bytes([m[1], m[2], m[3], m[4]]);
                let now_msg = with(|s| {
                    if theirs != s.count || s.watchers.len() >= WATCHERS_MAX {
                        Some(status(s))
                    } else {
                        s.watchers.push(tok);
                        None
                    }
                });
                if let Some(msg) = now_msg {
                    reply(&tok, &msg);
                }
            }
            // The page opened: the directory read again, and a restore that failed (no network then) tried again, on the person's own act.
            1 => {
                with(|s| {
                    s.dir_wanted = true;
                    s.restore_wanted = true;
                });
                kick();
                reply(&tok, &[0]);
            }
            2 if got >= 2 => {
                let r = with(|s| directory_reply(s, m[1]));
                reply(&tok, &r);
            }
            10 if got >= 5 => {
                let from = u32::from_le_bytes([m[1], m[2], m[3], m[4]]) as usize;
                let r = with(|s| {
                    let mut r = Vec::with_capacity(4000);
                    r.extend_from_slice(&(s.missing.len() as u32).to_le_bytes());
                    // As many as one reply holds after its five bytes: (4000 - 5) / 32 = 124, inside the count's byte.
                    let page: Vec<&[u8; 32]> = s.missing.iter().skip(from).take((4000 - 5) / 32).collect();
                    r.push(page.len() as u8);
                    for c in page {
                        r.extend_from_slice(c);
                    }
                    r
                });
                reply(&tok, &r);
            }
            3 if got >= 33 => {
                let capsule: [u8; 32] = m[1..33].try_into().unwrap();
                let r = with(|s| {
                    let Some(e) = s.dir.as_ref().and_then(|d| d.kists.iter().find(|e| e.capsule == capsule)).cloned() else { return 1 };
                    if s.jobs.iter().any(|j| j.capsule == capsule && !finished(j.stage)) {
                        return 2;
                    }
                    if !make_room(s) {
                        return 3;
                    }
                    s.jobs.push(Job { kind: KIND_STOW, capsule, developer: e.developer, option: e.option, name: e.name.clone(), stage: STAGE_QUEUED, why: 0, got: 0, total: e.size, who: String::new(), offered: None, answer: None, unstow: 0, auto: false, puck: None, pie: [0; 3] });
                    0
                });
                reply(&tok, &[r]);
                if r == 0 {
                    kick();
                    ring();
                }
            }
            4 if got >= 65 => {
                let (developer, option): ([u8; 32], [u8; 32]) = (m[1..33].try_into().unwrap(), m[33..65].try_into().unwrap());
                let flags = if got > 65 { m[65] } else { 0 };
                // The list read here, not under the lock: a vault call waits.
                let k = ferros_kist::store::read(cap(grants, S_KISTS)).and_then(|l| l.by_identity(&developer, &option).cloned());
                let r = match k {
                    None => 1,
                    Some(k) => with(|s| {
                        if s.jobs.iter().any(|j| j.capsule == k.capsule && !finished(j.stage)) {
                            return 2;
                        }
                        if !make_room(s) {
                            return 3;
                        }
                        s.jobs.push(Job { kind: KIND_UNSTOW, capsule: k.capsule, developer, option, name: k.name.clone(), stage: STAGE_QUEUED, why: 0, got: 0, total: 0, who: String::new(), offered: None, answer: None, unstow: flags, auto: false, puck: Some(k.is_puck()), pie: [0; 3] });
                        0
                    }),
                };
                reply(&tok, &[r]);
                if r == 0 {
                    kick();
                    ring();
                }
            }
            // What a stowed kist kept for itself cleared, the kist left as it is: a job, since the vault drops a whole domain and the page shows it under way.
            11 if got >= 65 => {
                let (developer, option): ([u8; 32], [u8; 32]) = (m[1..33].try_into().unwrap(), m[33..65].try_into().unwrap());
                // The list read here, not under the lock: a vault call waits.
                let k = ferros_kist::store::read(cap(grants, S_KISTS)).and_then(|l| l.by_identity(&developer, &option).cloned());
                let r = match k {
                    None => 1,
                    Some(k) => with(|s| {
                        if s.jobs.iter().any(|j| j.capsule == k.capsule && !finished(j.stage)) {
                            return 2;
                        }
                        if !make_room(s) {
                            return 3;
                        }
                        s.jobs.push(Job { kind: KIND_CLEAR, capsule: k.capsule, developer, option, name: k.name.clone(), stage: STAGE_QUEUED, why: 0, got: 0, total: 0, who: String::new(), offered: None, answer: None, unstow: 0, auto: false, puck: Some(k.is_puck()), pie: [0; 3] });
                        0
                    }),
                };
                reply(&tok, &[r]);
                if r == 0 {
                    kick();
                    ring();
                }
            }
            // The person's answer to an offer on the glass: Stow (1) or Cancel (0); the worker does it.
            5 if got >= 34 => {
                let capsule: [u8; 32] = m[1..33].try_into().unwrap();
                let stow = m[33] == 1;
                let r = if with(|s| answer(s, Some(&capsule), stow, false)) { 0 } else { 1 };
                reply(&tok, &[r]);
                if r == 0 {
                    kick();
                    ring();
                }
            }
            // Developer mode as the map has it (ferros_kist::offer::developer; docs/KISTS.md "Stowing", auto-stow), from the system's settings alone (the map: the Settings capability, never a kist), answered in the reply form.
            // Said on: an offer already on the glass is stowed now, as one checked after this is.
            ferros_kist::offer::developer::OP if got >= 2 => {
                let h = ferros_sys::caller(&tok).unwrap_or(0);
                let settings = h & ferros_sys::CALLER_SETTINGS != 0 && h & ferros_sys::CALLER_KIST == 0;
                if settings {
                    DEVELOPER.store(m[1] == 1, Ordering::Release);
                }
                let r = ferros_kist::offer::developer::Reply { error: !settings, why: String::from(if settings { "taken" } else { "only the system's settings say this" }), on: developer_mode() };
                match ferros_kist::offer::developer::build(&r, ferros_detail::eagle_now()) {
                    Some(doc) => reply(&tok, &doc),
                    None => reply(&tok, &[]),
                }
                if settings && developer_mode() && with(|s| answer(s, None, true, true)) {
                    say(b"kists: developer mode: the offer waiting on the person is stowed without the tap\n");
                    kick();
                    ring();
                }
            }
            6 if got >= 33 => {
                let capsule: [u8; 32] = m[1..33].try_into().unwrap();
                let r = with(|s| offer_reply(s, &capsule));
                reply(&tok, &r);
            }
            // The system update (`fetch_update`): only the system's settings ask (the map: the Settings capability, never a kist).
            9 => {
                let h = ferros_sys::caller(&tok).unwrap_or(0);
                let settings = h & ferros_sys::CALLER_SETTINGS != 0 && h & ferros_sys::CALLER_KIST == 0;
                if settings {
                    with(|s| s.update_wanted = true);
                    kick();
                }
                reply(&tok, &[!settings as u8]);
            }
            // What a stowed kist kept for itself, for its unstow sheet: its own domain sized by the vault process, which the kernel stamps for the Stow right (the stower never holds its keys). Answered here: the vault sums the heads, no value is read.
            7 if got >= 65 => {
                let (developer, option): ([u8; 32], [u8; 32]) = (m[1..33].try_into().unwrap(), m[33..65].try_into().unwrap());
                let r = match ferros_sys::kist_domain_size(cap(grants, S_STOW), &developer, &option) {
                    Some((values, bytes)) => {
                        let mut r = alloc::vec![0u8];
                        r.extend_from_slice(&bytes.to_le_bytes());
                        r.extend_from_slice(&values.to_le_bytes());
                        r
                    }
                    None => alloc::vec![1],
                };
                reply(&tok, &r);
            }
            _ => reply(&tok, &[]),
        }
    }
}

/// Op 2: the directory's entries from `from`, as many as fit a reply.
fn directory_reply(s: &State, from: u8) -> Vec<u8> {
    let Some(d) = s.dir.as_ref() else { return alloc::vec![0, 0] };
    // WHY: one byte counts the entries a page lists; a directory past 255 is shown to 255 until the page pages further.
    let all = d.kists.len().min(255);
    let mut r = alloc::vec![all as u8, 0];
    let mut n = 0u8;
    // Each entry's channel, after the entries (op 2's trailer).
    let mut channels = Vec::new();
    // Then each entry's icon (owner, 2026-12-29: the pandok shows a kist's icon before it is stowed): `[1][hp 32]`, or `[0]` and 32 zeros for an entry that names none, the map reading the decoded icon from `kists.` under that `hp`.
    let mut icons = Vec::new();
    for e in d.kists.iter().take(all).skip(from as usize) {
        // WHY: the page's rows; longer text is cut, never sent past one reply (4 KiB).
        let name = &e.name.as_bytes()[..e.name.len().min(32)];
        let about = &e.about.as_bytes()[..e.about.len().min(96)];
        // WHY: the part count is one byte. The version is sent as written (the page drops its leading zero parts itself, ferros_kist::significant); one past 255 parts is sent to its first 255, and an entry is then at most 32 * 3 + 8 + 1 + 255 * 8 + 2 + 32 + 96 = A#2275 bytes, so the first always fits the reply.
        let parts = &e.version.0[..e.version.0.len().min(255)];
        // With its channel byte and its icon, and the ones before it in the trailer.
        let need = 32 * 3 + 8 + 1 + (parts.len() << 3) + 2 + name.len() + about.len() + 1 + 33;
        if r.len() + channels.len() + icons.len() + need > 4000 {
            break;
        }
        r.extend_from_slice(&e.capsule);
        r.extend_from_slice(&e.developer);
        r.extend_from_slice(&e.option);
        r.extend_from_slice(&e.size.to_le_bytes());
        r.push(parts.len() as u8);
        for p in parts {
            r.extend_from_slice(&p.to_le_bytes());
        }
        r.push(name.len() as u8);
        r.extend_from_slice(name);
        r.push(about.len() as u8);
        r.extend_from_slice(about);
        channels.push(e.channel);
        icons.push(e.icon.is_some() as u8);
        icons.extend_from_slice(e.icon.as_ref().map_or(&[0u8; 32], |hp| hp.as_bytes()));
        n += 1;
    }
    r[1] = n;
    r.extend_from_slice(&channels);
    r.extend_from_slice(&icons);
    r
}

/// The person's list written here: the identity service told (fgtw op 34), which joins it to the person's space then and only then (it read the list every 4 s until 2026-11-22; owner, 2026-11-10: "No polling!"). From the worker, which may wait out fgtw's pass; a service not serving yet learns of it at its first join after the attest.
fn copy_changed(grants: u64) {
    let mut r = [0u8; 4];
    let _ = ferros_sys::call_live(cap(grants, S_FGTW), &[34], &mut r);
}

/// The identity service's doorbell (fgtw op 21), held on this thread: each time it rings and the person's space generation (op 17) moved, or its first pull has just settled, a restore pass is due. While fgtw is not serving (it starts after attest and may restart) it is asked again after a wait that doubles to a second, as the map's `fgtw_poller` does: no doorbell exists for a server coming up.
extern "C" fn space_watch(grants: u64) -> ! {
    let svc = cap(grants, S_FGTW);
    let mut count = u32::MAX;
    let mut seen: Option<(u32, u8)> = None;
    let mut absent = freq() >> 6;
    loop {
        let mut m = [21u8, 0, 0, 0, 0];
        m[1..].copy_from_slice(&count.to_le_bytes());
        let mut r = [0u8; 4];
        if ferros_sys::call_live(svc, &m, &mut r) != 4 {
            sleep_until(now() + absent);
            if absent < freq() {
                absent <<= 1;
            }
            continue;
        }
        absent = freq() >> 6;
        count = u32::from_le_bytes(r);
        let mut sp = [0u8; 8];
        if ferros_sys::call_live(svc, &[17], &mut sp) < 6 {
            continue;
        }
        // [generation u32][deck sync][first pull settled]...
        let now_seen = (u32::from_le_bytes([sp[0], sp[1], sp[2], sp[3]]), sp[5]);
        if now_seen.1 == 1 && seen != Some(now_seen) {
            seen = Some(now_seen);
            with(|s| s.restore_wanted = true);
            kick();
        }
    }
}

/// The network's doorbell (ip op 11 WATCH naming no ports, held on this thread until ip's flags change): each link that comes up is counted (`UPS`), and a restore the network failed is tried again then (ferros_kist::retry), never on a clock.
/// The owner's Pro, 2026-12-07 ("I only see one kist that has loaded thus far"; and 2026-12-08: "Once I manually opened settings and went to deck, everything immediately loaded"): the pass at the stower's start ran before any link was up, every capsule ended "no network", and nothing asked again until the Deck page opened.
/// One of ip's eight held watches (its `WATCHN`), held for as long as the stower runs: a ninth watcher has ip answer the oldest as things stand, which here is the same flags and one more call.
extern "C" fn link_watch(grants: u64) -> ! {
    let udp = cap(grants, S_UDP);
    let mut flags: Option<u8> = None;
    loop {
        let mut req = [0u8; 19];
        req[0] = 11;
        // Level mode: no datagram seen to compare with, and no port named.
        req[1] = 1;
        // G#FF: no flags seen yet, so the first watch is answered at once with them.
        req[2] = flags.unwrap_or(0xFF);
        req[3..7].copy_from_slice(b"kist");
        let mut r = [0u8; 8];
        let n = ferros_sys::call(udp, &req, &mut r);
        // An answer is 6 bytes with no port named. Anything else is ip going away: asked again 2^2 s on (WHY a wait: only a restarted ip can answer, and nothing rings for that; the identity service's watcher does the same).
        if n == ERR || n < 6 {
            flags = None;
            sleep_until(now() + (freq() << 2));
            continue;
        }
        if ferros_kist::retry::link_came(flags, r[0]) {
            UPS.fetch_add(1, Ordering::AcqRel);
            if with(|s| core::mem::take(&mut s.owed)) {
                keep("kists: a link came up: the restore the network failed is tried again");
                with(|s| s.restore_wanted = true);
                kick();
            }
            if with(|s| core::mem::take(&mut s.heal_owed)) {
                keep("kists: a link came up: the heal the network failed is tried again");
                with(|s| s.heal_wanted = true);
                kick();
            }
        }
        flags = Some(r[0]);
    }
}

/// What the worker does next: the directory when asked, then a queued job, then a restore pass.
enum Task {
    Directory,
    Job(usize),
    /// A restore pass: a fresh round (true) or more of the round under way (false).
    Restore(bool),
    Update,
    Heal,
}

extern "C" fn worker(grants: u64) -> ! {
    loop {
        ferros_sys::pet();
        let w = WORK.load(Ordering::Acquire);
        let task = with(|s| {
            if s.dir_wanted {
                s.dir_wanted = false;
                return Some(Task::Directory);
            }
            if let Some(i) = s.jobs.iter().position(|j| j.stage == STAGE_QUEUED) {
                return Some(Task::Job(i));
            }
            if s.restore_wanted {
                s.restore_wanted = false;
                s.restore_more = false;
                return Some(Task::Restore(true));
            }
            // Nothing queued: every job of the last pass has ended, so there is room for the capsules it could not queue.
            if s.restore_more {
                s.restore_more = false;
                return Some(Task::Restore(false));
            }
            if s.update_wanted {
                s.update_wanted = false;
                return Some(Task::Update);
            }
            if s.heal_wanted {
                s.heal_wanted = false;
                return Some(Task::Heal);
            }
            None
        });
        match task {
            Some(Task::Directory) => {
                fetch_directory(grants);
                directory_icons(grants);
            }
            Some(Task::Job(i)) => run(grants, i),
            Some(Task::Restore(fresh)) => restore_pass(grants, fresh),
            Some(Task::Update) => fetch_update(grants),
            Some(Task::Heal) => heal(grants),
            None => {
                ferros_sys::wait_world(&WORK, w, 0);
            }
        }
    }
}

/// Where system releases are served (tools/flash release.rs `HOST`, publish.sh `--upload`): plain HTTP, as every fetch here, since ferros speaks no TLS yet and the kernel checks every byte against the ferros key's signature and the release's BLAKE3 (get.ferros.org answers port 80 with the same files, measured 2026-12-06).
const UPDATE_HOST: &str = "get.ferros.org";

/// The system update (op 9; docs/FLASHER.md "Updating while locked" (a), "The programs ride with the kernel"): the release fetched whole (a few KiB) and offered to the kernel, which checks its signature against the ferros key, finds this board's boot image and programs in it, and reads the programs against the vault; then each program it asks for (op 29: the ones it does not hold) and the image, each named on the host by its BLAKE3, streamed to the kernel a receive at a time (never held here), which checks them whole and waits for the person's approve. Each end on the console and the flash log; the doorbell rings as they come, so the page's About rows follow it.
fn fetch_update(grants: u64) {
    let stow = cap(grants, S_STOW);
    let _ = ferros_sys::update::drop_stage(stow);
    let mut doc: Vec<u8> = Vec::new();
    // WHY the cap: the release is read whole in the heap; one past 1 MiB is no release (A#8595 bytes published 2026-12-05).
    let url = alloc::format!("http://{UPDATE_HOST}/release.vsf");
    if let Err(e) = net::get(cap(grants, S_UDP), &url, |_| Ok(()), |b| if doc.len() + b.len() > 1 << 20 { Err("the release is too large") } else { Ok(doc.extend_from_slice(b)) }) {
        keep(&alloc::format!("kists: update: the release not fetched from {url}: {e:?}"));
        ring();
        return;
    }
    if !ferros_sys::update::offer(stow, &doc) {
        keep("kists: update: the kernel refused the release (its words are on the flash log)");
        ring();
        return;
    }
    let Some(st) = ferros_sys::update::state(stow) else {
        keep("kists: update: the kernel's state unread after the offer");
        ring();
        return;
    };
    // The programs the kernel asks for (op 29), each fetched by its BLAKE3 and handed over a receive at a time (op 30, the hash before the bytes).
    // Read into room for a few dozen, then again into the record's whole length when it is longer: no count of programs is a ceiling here.
    let mut rec: Vec<u8> = alloc::vec![0u8; 1 << 12];
    let mut got = ferros_sys::update::programs(stow, &mut rec);
    if let Some(n) = got.filter(|&n| n > rec.len()) {
        rec = alloc::vec![0u8; n];
        got = ferros_sys::update::programs(stow, &mut rec);
    }
    // WHY the min: the record's whole length is returned even when it did not fit; only what was written is read.
    let wanted: Vec<([u8; 32], u64)> = match got.and_then(|n| ferros_sys::update::Programs::read(&rec[..n.min(rec.len())])) {
        Some(p) => p.wanted().map(|(h, size, _)| (h, size)).collect(),
        None => {
            keep("kists: update: the kernel's programs record unread after the offer");
            ring();
            return;
        }
    };
    let all = wanted.len();
    for (k, (h, size)) in wanted.into_iter().enumerate() {
        let name: String = h.iter().map(|b| alloc::format!("{b:02x}")).collect();
        let url = alloc::format!("http://{UPDATE_HOST}/{name}");
        let mut at = 0u64;
        let mut buf: Vec<u8> = Vec::new();
        let r = net::get(
            cap(grants, S_UDP),
            &url,
            |resp| match resp.body {
                Some(Body::Length(n)) if n != size => Err("the host's length is not the release's"),
                _ => Ok(()),
            },
            |b| {
                // WHY the bound: the host's body may run past the release's length; the kernel refuses past it anyway, and the stream stops here first.
                if b.len() as u64 > size - at {
                    return Err("the host sent more than the release's length");
                }
                buf.clear();
                buf.extend_from_slice(&h);
                buf.extend_from_slice(b);
                match ferros_sys::update::program_piece(stow, at, &buf) {
                    Some(n) => at = n,
                    None => return Err("the kernel refused a piece"),
                }
                Ok(())
            },
        );
        match r {
            Ok(()) if at == size => keep(&alloc::format!("kists: update: {} sent (A#{size} bytes)", ferros_kist::system::programs_words(k as u64 + 1, all as u64))),
            Ok(()) => {
                keep(&alloc::format!("kists: update: the host ended a program at A#{at} of A#{size} bytes"));
                ring();
                return;
            }
            Err(e) => {
                keep(&alloc::format!("kists: update: a program not fetched from {url}: {e:?} (A#{at} of A#{size} bytes)"));
                ring();
                return;
            }
        }
        ring();
    }
    let name: String = st.image.iter().map(|b| alloc::format!("{b:02x}")).collect();
    let url = alloc::format!("http://{UPDATE_HOST}/{name}");
    let size = st.size;
    let mut at = 0u64;
    // The doorbell rings about every MiB, so the page follows the download without a ring per receive.
    let mut rung = 0u64;
    let r = net::get(
        cap(grants, S_UDP),
        &url,
        |resp| match resp.body {
            Some(Body::Length(n)) if n != size => Err("the host's length is not the release's"),
            _ => Ok(()),
        },
        |b| {
            // WHY the bound: the host's body may run past the release's length; the kernel refuses past it anyway, and the stream stops here first.
            if b.len() as u64 > size - at {
                return Err("the host sent more than the release's length");
            }
            match ferros_sys::update::piece(stow, at, b) {
                Some(n) => at = n,
                None => return Err("the kernel refused a piece"),
            }
            if at >> 20 != rung {
                rung = at >> 20;
                ring();
            }
            Ok(())
        },
    );
    match r {
        Ok(()) if at == size => keep(&alloc::format!("kists: update: the boot image (A#{size} bytes) handed to the kernel, which checked it (its state says how)")),
        Ok(()) => keep(&alloc::format!("kists: update: the host ended the image at A#{at} of A#{size} bytes")),
        Err(e) => keep(&alloc::format!("kists: update: the boot image not fetched from {url}: {e:?} (A#{at} of A#{size} bytes)")),
    }
    ring();
}

/// The kernel's lack record read (ferros_sys::update `lacks`): each name with its BLAKE3 when the running set names one. None when it does not read whole.
fn lacks_read(b: &[u8]) -> Option<Vec<(String, Option<[u8; 32]>)>> {
    // WHY each `get`: the record is the kernel's, but cut at this process's room; what does not fit is not read.
    let n = u32::from_le_bytes(b.get(..4)?.try_into().unwrap());
    let mut at = 4;
    let mut out = Vec::new();
    for _ in 0..n {
        let has = *b.get(at)? == 1;
        let h: [u8; 32] = b.get(at + 1..at + 33)?.try_into().unwrap();
        let len = u16::from_le_bytes(b.get(at + 33..at + 35)?.try_into().unwrap()) as usize;
        let name = core::str::from_utf8(b.get(at + 35..at + 35 + len)?).ok()?;
        out.push((String::from(name), has.then_some(h)));
        at += 35 + len;
    }
    Some(out)
}

/// A piece of a heal's object handed to the kernel (op 30, the BLAKE3 before the bytes), `at` moved on by what it took.
fn heal_piece(stow: u64, h: &[u8; 32], size: u64, at: &mut u64, buf: &mut Vec<u8>, b: &[u8]) -> Result<(), &'static str> {
    // WHY the bound: a source's body may run past the object's length; the kernel refuses past it anyway, and the stream stops here first.
    if b.len() as u64 > size - *at {
        return Err("the source sent more than the object's length");
    }
    buf.clear();
    buf.extend_from_slice(h);
    buf.extend_from_slice(b);
    match ferros_sys::update::program_piece(stow, *at, buf) {
        Some(n) => {
            *at = n;
            Ok(())
        }
        None => Err("the kernel refused a piece"),
    }
}

/// What the device lacks of what it should hold, fetched unasked (docs/FLASHER.md "A fresh device comes up whole"; owner, 2026-12-17: "Can't be having someone flash a new OS, mint an identity, then get a blank screen"): at this process's start, and again when a link comes up after the network failed it (`link_watch`), never on a timer.
/// The kernel says what it lacks (op 35). A boot on a set knows each BLAKE3; a boot on the plain names learns them from the release of its own kernel, fetched from the host and checked by the kernel against the ferros key (op 36), which takes none of another kernel's.
/// Each object the kernel then asks for (op 29) is fetched by its BLAKE3, from the person's other devices first (`fleet_get`) and then from the host, and handed over as it comes (op 30); the kernel holds every byte to the BLAKE3 the ferros key signed and keeps it at once, with no approve (the owner, of the source: "If it's someone I don't even know and the hash checks out? We good.").
fn heal(grants: u64) {
    let stow = cap(grants, S_STOW);
    // Read into room for a few dozen, then again into the record's whole length when it is longer: no count is a ceiling here.
    let mut rec: Vec<u8> = alloc::vec![0u8; 1 << 12];
    let mut got = ferros_sys::update::lacks(stow, &mut rec);
    if let Some(n) = got.filter(|&n| n > rec.len()) {
        rec = alloc::vec![0u8; n];
        got = ferros_sys::update::lacks(stow, &mut rec);
    }
    // WHY the min: the record's whole length is returned even when it did not fit; only what was written is read.
    let Some(lacks) = got.and_then(|n| lacks_read(&rec[..n.min(rec.len())])) else { return };
    if lacks.is_empty() {
        return;
    }
    let names = lacks.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(" ");
    let mut doc: Vec<u8> = Vec::new();
    if lacks.iter().any(|(_, h)| h.is_none()) {
        // The plain names: only the release of this kernel names their bytes, and a development build's kernel names no commit, so no release is its own.
        if ferros_sys::update::state(stow).is_none_or(|st| st.running == [0; 20]) {
            keep(&alloc::format!("kists: heal: this device lacks {names}; its kernel names no commit (a development build), so no release is its own and nothing is fetched: store them over the cable"));
            return;
        }
        let url = alloc::format!("http://{UPDATE_HOST}/release.vsf");
        // WHY the cap: the release is read whole in the heap; one past 1 MiB is no release (`fetch_update`).
        if let Err(e) = net::get(cap(grants, S_UDP), &url, |_| Ok(()), |b| if doc.len() + b.len() > 1 << 20 { Err("the release is too large") } else { Ok(doc.extend_from_slice(b)) }) {
            keep(&alloc::format!("kists: heal: this device lacks {names}; the release not fetched from {url}: {e:?}; tried again when a link comes up"));
            with(|s| s.heal_owed = true);
            return;
        }
    }
    if !ferros_sys::update::heal(stow, &doc) {
        keep(&alloc::format!("kists: heal: this device lacks {names}; the kernel staged no heal (its words are on the flash log)"));
        return;
    }
    let mut rec: Vec<u8> = alloc::vec![0u8; 1 << 12];
    let mut got = ferros_sys::update::programs(stow, &mut rec);
    if let Some(n) = got.filter(|&n| n > rec.len()) {
        rec = alloc::vec![0u8; n];
        got = ferros_sys::update::programs(stow, &mut rec);
    }
    // WHY the min: as above.
    let Some(wanted) = got.and_then(|n| ferros_sys::update::Programs::read(&rec[..n.min(rec.len())])).map(|p| p.wanted().map(|(h, size, _)| (h, size)).collect::<Vec<_>>()) else {
        keep("kists: heal: the kernel's record of what it asks for unread");
        return;
    };
    let mut buf: Vec<u8> = Vec::new();
    for (h, size) in wanted {
        let hex: String = h.iter().map(|b| alloc::format!("{b:02x}")).collect();
        // The person's other devices first; a device that broke off part way is followed by the host from the start (the kernel lets go of what came: update.rs `program_piece`).
        let mut at = 0u64;
        let length = core::cell::Cell::new(0u64);
        let fleet = fleet_get(grants, &h, Some(size), None, &length, |b| heal_piece(stow, &h, size, &mut at, &mut buf, b));
        if fleet.is_ok() && at == size {
            keep(&alloc::format!("kists: heal: G#{} (A#{size} bytes) from a fleet device", &hex[..8]));
            continue;
        }
        at = 0;
        let url = alloc::format!("http://{UPDATE_HOST}/{hex}");
        let r = net::get(
            cap(grants, S_UDP),
            &url,
            |resp| match resp.body {
                Some(Body::Length(n)) if n != size => Err("the host's length is not the release's"),
                _ => Ok(()),
            },
            |b| heal_piece(stow, &h, size, &mut at, &mut buf, b),
        );
        match r {
            Ok(()) if at == size => keep(&alloc::format!("kists: heal: G#{} (A#{size} bytes) from {UPDATE_HOST} (no fleet device had it: {fleet:?})", &hex[..8])),
            r => {
                keep(&alloc::format!("kists: heal: G#{} not fetched: no fleet device had it ({fleet:?}), and {url} gave A#{at} of A#{size} bytes ({r:?}); tried again when a link comes up", &hex[..8]));
                with(|s| s.heal_owed = true);
                ring();
                return;
            }
        }
    }
    keep(&alloc::format!("kists: heal: everything asked for ({names}) handed to the kernel, which checks and keeps it (the flash log says how)"));
    ring();
}

/// The directory fetched, checked when the project key is pinned, and kept for the page.
fn fetch_directory(grants: u64) {
    with(|s| s.dir_state = 1);
    ring();
    let url = alloc::format!("http://{}{}", ferros_kist::directory::HOST, ferros_kist::directory::PATH);
    let mut doc: Vec<u8> = Vec::new();
    // WHY the cap: the directory is read whole in the heap; one past 1 MiB is no list of kists this device takes.
    let r = net::get(cap(grants, S_UDP), &url, |_| Ok(()), |b| if doc.len() + b.len() > 1 << 20 { Err("the directory is too large") } else { Ok(doc.extend_from_slice(b)) });
    let read = match r {
        Ok(()) => {
            let project = fgtw::pq::KeyBundle::from_bytes(PROJECT_BUNDLE).ok();
            match &project {
                Some(p) => ferros_kist::directory::verify_directory(&doc, p).map(|d| (d, true)).map_err(|_| ()),
                None => ferros_kist::directory::parse_directory(&doc).map(|d| (d, false)).map_err(|_| ()),
            }
        }
        Err(_) => Err(()),
    };
    match read {
        Ok((d, checked)) => {
            if !checked {
                say(b"kists: the directory's signature is not checked: the project key's bundle is not pinned yet\n");
            }
            // Each entry's version as this process parsed it, parts as written (2026-11-10: the page showed "Clock 0.0.0" for an entry the host parses as 0.1.0; the next run says which side read zeros).
            for e in &d.kists {
                let mut l = alloc::format!("kists: listed {} version", e.name);
                for (i, p) in e.version.0.iter().enumerate() {
                    l.push_str(&alloc::format!("{}A#{p}", if i == 0 { " " } else { "." }));
                }
                l.push('\n');
                say(l.as_bytes());
            }
            with(|s| {
                s.dir = Some(d);
                s.dir_state = 2;
                s.dir_checked = checked;
                // WHY wrapping: the page only asks whether it moved; past 2^32 reads it starts again, which a plain add would panic on in a debug build.
                s.dir_gen = s.dir_gen.wrapping_add(1);
            });
        }
        Err(()) => {
            say(b"kists: the directory could not be read\n");
            with(|s| s.dir_state = 3);
        }
    }
    ring();
}

/// The directory, read first if it has not been (a restore names capsules by blake3 alone).
fn directory(grants: u64) -> Option<Directory> {
    if with(|s| s.dir_state != 2) {
        fetch_directory(grants);
    }
    with(|s| s.dir.clone())
}

fn run(grants: u64, i: usize) {
    let job = with(|s| s.jobs[i].clone());
    let ups = UPS.load(Ordering::Acquire);
    let r = match job.kind {
        KIND_STOW => stow(grants, i, &job),
        // An offer stages and ends itself: checked, it waits on the person (`STAGE_ASKING`), and the answer makes it a job again.
        KIND_OFFER => return offer(grants, i, &job),
        KIND_UNSTOW => unstow(grants, i, &job),
        KIND_CLEAR => clear(grants, i, &job),
        _ => restore(grants, i, &job),
    };
    match r {
        Ok(()) => stage(i, STAGE_DONE, job.total, job.total),
        Err(why) => {
            // Every refusal and failure in the flash log, with the kist's name and the reason in words: a restore on a device with nobody at the console said nothing of why its circles stayed empty (the Pro, 2026-12-06, its first production install).
            let what = match job.kind {
                KIND_STOW => "stow",
                KIND_UNSTOW => "unstow",
                KIND_CLEAR => "clearing what it kept",
                _ => "restore",
            };
            keep(&alloc::format!("kists: {what} of {} not done: {} (why A#{why})", job.name, ferros_kist::offer::words(why)));
            fail(i, why)
        }
    }
    // A restore the network failed (ferros_kist::retry): tried again at once when a link came up while it ran, else when the next one does (`link_watch`).
    if job.kind == KIND_RESTORE {
        use ferros_kist::retry::Next;
        match ferros_kist::retry::next(r.err(), ups, UPS.load(Ordering::Acquire)) {
            Next::On => {}
            Next::Again => {
                with(|s| s.restore_wanted = true);
                kick();
            }
            Next::Wait => {
                // With no network at all, the capsules still queued in this round end with this one: each would wait out the resolver and a connection to learn the same, minutes in all, and a link coming up meanwhile would wait behind them.
                let ends = r.err().is_some_and(ferros_kist::retry::ends_round);
                let n = with(|s| {
                    s.owed = true;
                    let mut n = 0u32;
                    if ends {
                        s.restore_more = false;
                        for j in s.jobs.iter_mut().filter(|j| j.kind == KIND_RESTORE && j.stage == STAGE_QUEUED) {
                            j.stage = STAGE_FAILED;
                            j.why = WHY_NETWORK;
                            n += 1;
                        }
                    }
                    n
                });
                keep(&alloc::format!("kists: this restore waits for a link to come up{}", if n != 0 { alloc::format!("; A#{n} more capsules of the round wait with it, not asked for") } else { String::new() }));
                ring();
            }
        }
    }
}

/// Trust on first stow, kept: the developer's bundle pinned in the person's list when none was (`Kists::trust`); a pin that differs now (the space brought one in since the check) refuses. Ok(true) when the list changed and must be written.
fn pin(i: usize, list: &mut ferros_kist::Kists, developer: &[u8; 32], a: &ferros_kist::capsule::Admitted, now: i64) -> Result<bool, u8> {
    let Some(b) = a.bundle else { return Ok(false) };
    match list.trust(developer, &b, a.name.as_deref(), now) {
        ferros_kist::Trust::First => Ok(true),
        ferros_kist::Trust::Same => Ok(false),
        ferros_kist::Trust::Other(p) => Err(refused(i, &ferros_kist::capsule::Refused::OtherKey(p))),
    }
}

/// A capsule's developer entry by its blake3 from fgtw.org's phonebook (`http://kists.fgtw.org/capsules/<blake3>.entry.vsf`; docs/KIST-DISTRIBUTION.md 1.0, 1.1), verified alone (every egg against the bundle it carries), naming that capsule, and of the kist the person's list says (its developer and option) under the bundle the person pins for that developer, if they pin one. None when there is none, it does not verify, or it names anything else: the restore then goes on to its other sources.
fn entry_by_hash(grants: u64, capsule: &[u8; 32], developer: &[u8; 32], option: &[u8; 32], list: &ferros_kist::Kists) -> Option<Entry> {
    let url = alloc::format!("http://{}{}", ferros_kist::directory::HOST, ferros_kist::entry::path(capsule));
    let mut doc: Vec<u8> = Vec::new();
    // WHY the cap: an entry is about 10 KB (its SPHINCS+ egg most of it); a body past 64 KiB is no entry, and is not read into the heap.
    if net::get(cap(grants, S_UDP), &url, |_| Ok(()), |b| if doc.len() + b.len() > 1 << 16 { Err("longer than an entry") } else { Ok(doc.extend_from_slice(b)) }).is_err() {
        say(b"kists: no developer entry for this capsule on fgtw.org\n");
        return None;
    }
    let e = match ferros_kist::entry::verify(&doc) {
        Ok(e) => e,
        Err(_) => {
            say(b"kists: fgtw.org's entry for this capsule does not verify: dropped\n");
            return None;
        }
    };
    if e.capsule != *capsule || e.developer != *developer || e.option != *option {
        say(b"kists: fgtw.org's entry names another capsule or kist: dropped\n");
        return None;
    }
    if let ferros_kist::Trust::Other(_) = list.judge(&e.developer, &e.bundle.commit()) {
        say(b"kists: fgtw.org's entry is under another bundle than the person pins for its developer: dropped\n");
        return None;
    }
    say(alloc::format!("kists: {}'s entry from fgtw.org, its developer's every egg checked; its capsule at {}\n", e.name, e.web.join(" ")).as_bytes());
    Some(e)
}

/// The ferros key's warrant for a native kist by its capsule's BLAKE3 from kists.fgtw.org (`http://kists.fgtw.org/capsules/<blake3>.warrant.vsf`, ferros_kist::native `warrant_path`; the owner's interim choice of 2026-12-07, docs/KISTS.md "Native kists warranted by the ferros key"): checked here as the kernel checks it (`warrant_check`: the ferros key's signature over it, and that it names this capsule), then handed to the kernel with the capsule. None when there is none or it does not check: the native kist is refused as before.
/// The ferros project's own host alone: the warrant is the ferros key's word, so it is fetched where that key publishes, wherever the capsule came from.
fn warrant_by_hash(grants: u64, capsule: &[u8; 32]) -> Option<Vec<u8>> {
    let url = alloc::format!("http://{}{}", ferros_kist::directory::HOST, ferros_kist::native::warrant_path(capsule));
    let mut doc: Vec<u8> = Vec::new();
    // WHY the cap: a warrant is about 200 bytes (a header, one hash, one Ed25519 signature); a body past 4 KiB is no warrant, and is not read into the heap.
    if net::get(cap(grants, S_UDP), &url, |_| Ok(()), |b| if doc.len() + b.len() > 1 << 12 { Err("longer than a warrant") } else { Ok(doc.extend_from_slice(b)) }).is_err() {
        keep(&alloc::format!("kists: no ferros warrant for native capsule G#{:02X}{:02X}{:02X}{:02X} on {}", capsule[0], capsule[1], capsule[2], capsule[3], ferros_kist::directory::HOST));
        return None;
    }
    match ferros_kist::native::warrant_check(&doc, capsule) {
        Ok(()) => {
            keep(&alloc::format!("kists: the ferros key's warrant for native capsule G#{:02X}{:02X}{:02X}{:02X} checked: its capsule is fetched whole and stowed unmasked (the owner's interim choice of 2026-12-07)", capsule[0], capsule[1], capsule[2], capsule[3]));
            Some(doc)
        }
        Err(e) => {
            keep(&alloc::format!("kists: the warrant for native capsule G#{:02X}{:02X}{:02X}{:02X} refused: {e}", capsule[0], capsule[1], capsule[2], capsule[3]));
            None
        }
    }
}

/// `bring`, and when it refused native code at its first bytes (`WHY_NATIVE_HERE`, or `WHY_NATIVE` on a development build), the ferros key's warrant for the capsule looked for once (`warrant`: None not looked yet, Some(None) none found) and, with one, the capsule brought again from the same source with it. The one path for a restore and a stow from the directory.
#[allow(clippy::too_many_arguments)]
fn bring_warranted(grants: u64, i: usize, origin: Origin, expect: &[u8; 32], size: Option<u64>, developer: &[u8; 32], option: &[u8; 32], entry: Option<&Entry>, restore: bool, warrant: &mut Option<Option<Vec<u8>>>) -> Result<(Taken, ferros_kist::capsule::Admitted), u8> {
    let w = warrant.as_ref().and_then(|w| w.as_deref());
    let r = bring(grants, i, origin, expect, size, developer, option, entry, restore, w);
    if !matches!(r, Err(WHY_NATIVE_HERE | WHY_NATIVE)) || warrant.is_some() {
        return r;
    }
    let found = warrant_by_hash(grants, expect);
    let again = found.is_some();
    *warrant = Some(found);
    if !again {
        return r;
    }
    bring(grants, i, origin, expect, size, developer, option, entry, restore, warrant.as_ref().and_then(|w| w.as_deref()))
}

/// A stow (or an update) of the directory's entry: brought in through every stage, then into the person's list.
fn stow(grants: u64, i: usize, job: &Job) -> Result<(), u8> {
    let e = with(|s| s.dir.as_ref().and_then(|d| d.kists.iter().find(|e| e.capsule == job.capsule)).cloned()).ok_or(WHY_NOT_LISTED)?;
    // Each of the developer's web hosts in turn (the entry's `web`): the next only for a capsule the last did not have.
    let mut brought = Err(WHY_MISSING);
    // The ferros key's warrant for a native kist, looked for once at the first refusal of its native code (`bring_warranted`).
    let mut warrant = None;
    let mut url = String::new();
    for u in &e.web {
        url = u.clone();
        brought = bring_warranted(grants, i, Origin::Url(u), &e.capsule, Some(e.size), &e.developer, &e.option, Some(&e), false, &mut warrant);
        if !matches!(brought, Err(WHY_NETWORK | WHY_MISSING | WHY_BROKEN)) {
            break;
        }
    }
    let (taken, admitted) = brought?;
    stage(i, STAGE_STORING, e.size, e.size);
    let decl = ferros_kist::declaration(&taken.first).map_err(|_| WHY_NOT_KIST)?;
    // Its version as its signed declaration gives it (what the page compares a listed one against); a capsule without one (a manifest's artefact) takes the entry's, which its developer's signed manifest gave. A version field that does not read is no kist's.
    let version = ferros_kist::version_of(&taken.first).map_err(|_| WHY_NOT_KIST)?.unwrap_or_else(|| e.version.clone());
    // Its channel as its signed declaration gives it (the entry agreed with it, `entry::agrees`): what the hop back knows a development build by (ferros_kist `update_of`).
    let channel = ferros_kist::channel_of(&taken.first).map_err(|_| WHY_NOT_KIST)?;
    let list_cap = cap(grants, S_KISTS);
    let Some(mut list) = ferros_kist::store::read(list_cap) else {
        drop_capsule(grants, &e.capsule);
        return Err(WHY_NOBODY);
    };
    let at = ferros_detail::eagle_now();
    // The developer's bundle pinned with the kist, in one write of the list: the first kist by a developer trusts it, every later one was checked against it.
    if let Err(why) = pin(i, &mut list, &e.developer, &admitted, at) {
        drop_capsule(grants, &e.capsule);
        return Err(why);
    }
    let old = list.by_identity(&e.developer, &e.option).map(|k| k.capsule);
    let k = list.stow(e.capsule, e.developer, e.option, &decl);
    list.kists[k].source = Some(url);
    list.kists[k].stowed = at;
    list.kists[k].version = Some(version);
    list.kists[k].channel = channel;
    // Its icon's identity, from the capsule now in the vault, named in the list with the rest (icons ahead of capsules): the person's other devices ask for the icon by it before they have the capsule.
    let icon = capsule_icon(grants, &e.capsule);
    list.kists[k].icon = icon.as_ref().map(|(hp, _)| *hp);
    if !ferros_kist::store::write(list_cap, &list, at) {
        drop_capsule(grants, &e.capsule);
        return Err(WHY_VAULT);
    }
    red(i, 2);
    copy_changed(grants);
    unhide(grants, &e.developer, &e.option);
    index_icon_read(grants, icon.as_ref().map(|(hp, icon)| (&e.capsule, hp, icon)), &e.developer, &e.option);
    // An update: the version it replaced is named by no kist of the person's any more.
    if let Some(o) = old.filter(|o| *o != e.capsule && list.by_capsule(o).is_none()) {
        drop_capsule(grants, &o);
    }
    let mut l = Vec::new();
    l.extend_from_slice(b"kists: stowed ");
    l.extend_from_slice(e.name.as_bytes());
    l.extend_from_slice(b", checked and sealed\n");
    say(&l);
    Ok(())
}

/// An unstow, as its sheet chose (docs/KISTS.md "The unstow sheet"; `UNSTOW_*`). Everywhere: out of the person's list (the identity space carries the removal to their other devices), its answers kept (`kept`) unless the person unticked them (`Kists::forget`: forgotten everywhere, ferros_space), its capsule dropped when no kist of theirs names it. This device only: the kist stays in the person's list, left off this device's deck (`ferros_kist::Hidden`, never synced), its capsule dropped here. Then what it kept for itself, when the person cleared it: its own vault domain dropped whole, at once (owner, 2026-11-12: gone means gone; no bin). The kist is off the deck first, so nothing launches it while its domain goes; the map stopped it if it ran. Its key is no data: derived from the ira and its identity, never stored, so there is nothing of it to clear, and a stow again gets the same key and finds whatever was kept.
fn unstow(grants: u64, i: usize, job: &Job) -> Result<(), u8> {
    let list_cap = cap(grants, S_KISTS);
    let now = ferros_detail::eagle_now();
    let mut list = ferros_kist::store::read(list_cap).ok_or(WHY_NOBODY)?;
    let here_only = job.unstow & UNSTOW_HERE_ONLY != 0;
    let Some(k) = list.by_identity(&job.developer, &job.option).cloned() else { return Ok(()) };
    if here_only {
        let mut hidden = ferros_kist::store::read_hidden(list_cap).ok_or(WHY_NOBODY)?;
        hidden.hide(&job.developer, &job.option, now);
        if !ferros_kist::store::write_hidden(list_cap, &hidden, now) {
            return Err(WHY_VAULT);
        }
        // This device's copy: the person's other devices keep theirs.
        drop_capsule(grants, &k.capsule);
    } else {
        list.remove(&job.developer, &job.option);
        if job.unstow & UNSTOW_FORGET_ANSWERS != 0 {
            list.forget(&job.developer, &job.option);
        }
        if !ferros_kist::store::write(list_cap, &list, now) {
            return Err(WHY_VAULT);
        }
        copy_changed(grants);
        if list.by_capsule(&k.capsule).is_none() {
            drop_capsule(grants, &k.capsule);
        }
    }
    // Off this deck: its icon out of the index here.
    index_icon(grants, None, &job.developer, &job.option);
    let mut cleared = None;
    if job.unstow & UNSTOW_CLEAR_DATA != 0 {
        stage(i, STAGE_STORING, 0, 0);
        cleared = Some(ferros_sys::kist_domain_drop(cap(grants, S_STOW), &job.developer, &job.option).ok_or(WHY_NOT_CLEARED)?);
    }
    let l = alloc::format!(
        "kists: unstowed {}{}; its answers {}; {}\n",
        k.name,
        if here_only { " from this device only" } else { "" },
        if here_only || job.unstow & UNSTOW_FORGET_ANSWERS == 0 { "kept" } else { "forgotten" },
        match cleared {
            Some(n) => alloc::format!("what it kept for itself cleared (A#{n} values)"),
            None => String::from("what it kept for itself kept"),
        }
    );
    say(l.as_bytes());
    Ok(())
}

/// What a stowed kist or puck kept for itself cleared and nothing else (op 11; owner, 2026-12-30): its own vault domain dropped whole, at once, as an unstow that clears it drops it (gone means gone; the vault marks it free and writes over nothing).
/// The kist stays in the person's list with its answers, its capsule and its place on the deck; the map stopped it if it ran, and nothing here starts it again.
/// Its key is derived, never stored, so what it keeps after this is sealed as before.
fn clear(grants: u64, i: usize, job: &Job) -> Result<(), u8> {
    stage(i, STAGE_STORING, 0, 0);
    let n = ferros_sys::kist_domain_drop(cap(grants, S_STOW), &job.developer, &job.option).ok_or(WHY_NOT_CLEARED)?;
    say(alloc::format!("kists: {} kept stowed; what it kept for itself cleared (A#{n} values)\n", job.name).as_bytes());
    Ok(())
}

/// A kist stowed on this device again: back on its deck if it was left off (an unstow "this device only"). The list's write is the stow; this one only shows it here.
fn unhide(grants: u64, developer: &[u8; 32], option: &[u8; 32]) {
    let c = cap(grants, S_KISTS);
    let Some(mut hidden) = ferros_kist::store::read_hidden(c) else { return };
    if hidden.show(developer, option) && !ferros_kist::store::write_hidden(c, &hidden, ferros_detail::eagle_now()) {
        say(b"kists: the vault did not take this device's deck: a kist stowed again stays off it\n");
    }
}

/// A restore pass: a job for each capsule the person's list names that this device lacks (the list came back from their fleet after a reset, or a kist was stowed on another of their devices).
/// `fresh`: a new round (the space moved, the page opened, the start), every missing capsule tried again; else more of the round under way, passing by the capsules it already made a job for (`tried`), so a capsule that failed is not fetched again and again in one round.
/// The jobs are `JOBS_MAX` slots: a list naming more missing capsules than that (the Pro holds 16 kists) queues what fits, and the rest follow once those have ended (`restore_more`), never left waiting for the space to move again.
fn restore_pass(grants: u64, fresh: bool) {
    // A new pass asks the fleet again.
    with(|s| {
        s.fleet_quiet = false;
        if fresh {
            s.tried.clear();
            // A fresh round tries everything: nothing is owed until one of its jobs ends for the network.
            s.owed = false;
        }
    });
    // What this device leaves off its deck (an unstow "this device only") is not brought back.
    let Some(list) = ferros_kist::store::read_here(cap(grants, S_KISTS)) else { return };
    icon_pass(grants, &list);
    let Some(have) = capsules_here(grants) else { return };
    // The icons this device can name for the person's other devices, then the icons it lacks asked of them, before any capsule is queued (icons ahead of capsules, owner 2026-12-12).
    name_icons(grants, &have);
    icons_ahead(grants, &list, &have);
    let missing = ferros_space_missing(&list, &have);
    // What the map shows as not ready (op 10): told when it changed.
    if with(|s| {
        let changed = s.missing != missing;
        if changed {
            s.missing = missing.clone();
            s.deck_gen = s.deck_gen.wrapping_add(1);
        }
        changed
    }) {
        ring();
    }
    if missing.is_empty() {
        return;
    }
    let mut added = 0usize;
    let more = with(|s| {
        let busy: Vec<[u8; 32]> = s.jobs.iter().filter(|j| !finished(j.stage)).map(|j| j.capsule).collect();
        // The slots a job can take: those free, and those a finished job gives way in (`make_room`). Every job is pushed only after `make_room` said there is a slot, so the jobs (and those under way among them) are never more than `JOBS_MAX`.
        let room = JOBS_MAX - busy.len();
        let (take, more) = ferros_kist::restore_round(&missing, &s.tried, &busy, room);
        // With no slot at all (every one an offer waiting on the person) the rest wait for the next round: another pass now would find none either, and the worker would turn on it.
        s.restore_more = more && room > 0;
        for c in &take {
            let Some(k) = list.by_capsule(c) else { continue };
            if !make_room(s) {
                s.restore_more = true;
                break;
            }
            s.tried.push(*c);
            s.jobs.push(Job { kind: KIND_RESTORE, capsule: *c, developer: k.developer, option: k.option, name: k.name.clone(), stage: STAGE_QUEUED, why: 0, got: 0, total: 0, who: String::new(), offered: None, answer: None, unstow: 0, auto: false, puck: Some(k.is_puck()), pie: [0; 3] });
            added += 1;
        }
        s.restore_more
    });
    if added > 0 {
        // Kept in the flash log: what a restore set out to bring, so `ferros-bridge log kept` shows each kist's end against it.
        keep(&alloc::format!("kists: restoring A#{added} of the A#{} capsules the person's list names and this device lacks{}", missing.len(), if more { "; the rest once these end" } else { "" }));
        kick();
        ring();
    }
}

/// The capsules the list names that `have` lacks, in list order (ferros_space `missing_capsules`'s rule, without the space's crate in this process).
fn ferros_space_missing(list: &ferros_kist::Kists, have: &[[u8; 32]]) -> Vec<[u8; 32]> {
    list.kists.iter().map(|k| k.capsule).filter(|c| !have.contains(c)).collect()
}

/// The addresses in `capsules.` (a listing read like a large value, 32 bytes each). None when the vault refuses.
fn capsules_here(grants: u64) -> Option<Vec<[u8; 32]>> {
    let c = cap(grants, S_CAPSULES);
    let mut buf = [0u8; 4096];
    let mut out = Vec::new();
    let mut at = 0;
    loop {
        let whole = ferros_sys::store_addrs(c, at, &mut buf)?;
        // WHY: the listing's length is the vault's; the last read is shorter than the buffer.
        let n = (whole - at.min(whole)).min(buf.len());
        for a in buf[..n - n % 32].chunks_exact(32) {
            out.push(a.try_into().unwrap());
        }
        at += n;
        if n == 0 || at >= whole {
            return Some(out);
        }
    }
}

/// A restore of one capsule (docs/KIST-DISTRIBUTION.md section 2.0, the web rung of phase 1): the fleet's devices first (`fleet_get`); then its developer's entry by its blake3 from fgtw.org's phonebook (`entry_by_hash`) and each of the developer's web hosts it names (the owner's kists on holdmyoscilloscope, commons kists on kists.fgtw.org), the capsule checked against the entry's signed word as well; then where it was stowed from; then the directory's entry; then kists.fgtw.org by its blake3. The person's own devices before any server (owner, 2026-11-10: "BLE, then LAN, then WAN, then hopefully we shouldn't need to but fgtw.org"), so nothing is asked of fgtw.org until the fleet has said none.
fn restore(grants: u64, i: usize, job: &Job) -> Result<(), u8> {
    let list = ferros_kist::store::read(cap(grants, S_KISTS)).ok_or(WHY_NOBODY)?;
    let k = list.by_capsule(&job.capsule).cloned().ok_or(WHY_NOT_LISTED)?;
    let began = now();
    // The fleet and the web together (2026-11-24: a fleet of devices only heard cost each capsule the whole ask time): the fleet's ask for the first piece goes out on its own thread, and the developer's entry is fetched from fgtw.org meanwhile. A fleet device that answered by then is taken (the fleet preferred); one still asking is left, and the web goes on.
    let asked = probe_start(&job.capsule);
    let entry = entry_by_hash(grants, &job.capsule, &k.developer, &k.option, &list);
    let mut why = WHY_MISSING;
    // The ferros key's warrant for a native kist, looked for once at the first refusal of its native code (`bring_warranted`), then handed with it from every source.
    let mut warrant = None;
    if asked {
        if let Some(first) = probe_take(&job.capsule) {
            match bring_warranted(grants, i, Origin::Fleet(Some(&first)), &job.capsule, None, &k.developer, &k.option, None, true, &mut warrant) {
                Ok((taken, admitted)) => return restored(grants, i, job, &k, &taken, &admitted, "a fleet device", began),
                // The next source only for a capsule this one did not have; a capsule that failed its checks fails the same anywhere.
                Err(w @ (WHY_NETWORK | WHY_MISSING | WHY_BROKEN)) => why = w,
                Err(w) => return Err(w),
            }
        }
    }
    let mut sources: Vec<(String, Option<Entry>)> = Vec::new();
    let mut add = |u: &str, e: Option<&Entry>| {
        if !sources.iter().any(|(s, _)| s == u) {
            sources.push((String::from(u), e.cloned()));
        }
    };
    if let Some(e) = &entry {
        for u in &e.web {
            add(u, Some(e));
        }
    }
    if let Some(u) = &k.source {
        add(u, None);
    }
    let dir = directory(grants);
    if let Some(e) = dir.as_ref().and_then(|d| d.kists.iter().find(|e| e.capsule == job.capsule)) {
        for u in &e.web {
            add(u, Some(e));
        }
    }
    // The capsule by its own blake3 on kists.fgtw.org, listed or not (2026-11-23, the Pro after its vault's reset: nine kists in the person's list came back and not one capsule). The checks are the trust, whoever served the bytes.
    add(&alloc::format!("http://{}{}", ferros_kist::directory::HOST, ferros_kist::directory::capsule_path(&job.capsule)), None);
    for (u, e) in &sources {
        match bring_warranted(grants, i, Origin::Url(u), &job.capsule, e.as_ref().map(|e| e.size), &k.developer, &k.option, e.as_ref(), true, &mut warrant) {
            Ok((taken, admitted)) => return restored(grants, i, job, &k, &taken, &admitted, u, began),
            // A capsule that disagrees with its entry: that entry is dropped and the sources without one are tried.
            Err(w @ (WHY_NETWORK | WHY_MISSING | WHY_BROKEN | WHY_ENTRY)) => why = w,
            Err(w) => return Err(w),
        }
    }
    Err(why)
}

/// A restored capsule kept: its developer's bundle pinned when the person's list had no pin for them yet (a list from before pins, or one whose pin has not arrived from the space), its channel set from its own declaration (the space does not carry it: every device reads it from the capsule), its icon indexed and its identity named in the list where it was not, and the line that says where it came from and how long it took.
#[allow(clippy::too_many_arguments)]
fn restored(grants: u64, i: usize, job: &Job, k: &ferros_kist::Kist, taken: &Taken, admitted: &ferros_kist::capsule::Admitted, from: &str, began: u64) -> Result<(), u8> {
    stage(i, STAGE_STORING, job.total, job.total);
    let list_cap = cap(grants, S_KISTS);
    // `bring` refused a channel that does not read, so this reads.
    let channel = ferros_kist::channel_of(&taken.first).expect("bring checks the channel reads");
    let icon = capsule_icon(grants, &job.capsule);
    let mut named = false;
    if let Some(mut list) = ferros_kist::store::read(list_cap) {
        let at = ferros_detail::eagle_now();
        // Its channel where the list names this capsule (an update on another device came thru the space without it).
        let mut moved = false;
        for e in list.kists.iter_mut().filter(|e| e.capsule == job.capsule && e.channel != channel) {
            e.channel = channel;
            moved = true;
        }
        // Its icon's identity where the list names this capsule with another or none (an entry a device from before wrote): the capsule's own, now that it is here and checked.
        let hp = icon.as_ref().map(|(hp, _)| *hp);
        for e in list.kists.iter_mut().filter(|e| e.capsule == job.capsule && e.icon != hp) {
            e.icon = hp;
            named = true;
        }
        match pin(i, &mut list, &k.developer, admitted, at) {
            Ok(pinned) if (pinned || moved || named) && !ferros_kist::store::write(list_cap, &list, at) => return Err(WHY_VAULT),
            Ok(_) => {}
            Err(w) => {
                drop_capsule(grants, &job.capsule);
                return Err(w);
            }
        }
    }
    red(i, 2);
    // The icon's identity is the person's list's now: the identity service told, so their other devices have it.
    if named {
        copy_changed(grants);
    }
    index_icon_read(grants, icon.as_ref().map(|(hp, icon)| (&job.capsule, hp, icon)), &k.developer, &k.option);
    // Here now: out of what the map shows as not ready (the job's own end rings the doorbell).
    with(|s| {
        s.missing.retain(|c| *c != job.capsule);
        s.deck_gen = s.deck_gen.wrapping_add(1);
    });
    let ms = (now() - began) * 1000 / freq();
    keep(&alloc::format!("kists: restored {} from {from}, checked and kept, in A#{ms} ms", k.name));
    Ok(())
}

/// Where `bring` takes a capsule's bytes from.
#[derive(Clone, Copy)]
enum Origin<'a> {
    /// The person's other devices (docs/IDENTITY-SPACE.md "Capsules", source 2): `fleet_get`, from the first piece the probe already brought ([`Probed`]).
    Fleet(Option<&'a Probed>),
    /// Plain HTTP (net.rs).
    Url(&'a str),
}

/// A capsule from the person's own devices (docs/IDENTITY-SPACE.md "Capsules", source 2): fgtw op 38 a piece at a time, each a `capsule_want` over Photon Transport to the fleet's devices heard (the one that served the piece before it alone, after the first), answered from that device's `capsules.` by its stower (`fleet_answer`). Each piece goes to `body` as an HTTP body's bytes do, so the same Intake, vault pieces and checks follow; the bytes are trusted no more than a server's.
/// Missing when no device has it (none heard, each said none or was given up on, or none answered in time: fgtw's `capsule::ASK_US`), Network when the identity service is not serving.
fn fleet_get(grants: u64, capsule: &[u8; 32], size: Option<u64>, first: Option<&Probed>, length: &core::cell::Cell<u64>, mut body: impl FnMut(&[u8]) -> Result<(), &'static str>) -> Result<(), net::Fail> {
    let svc = cap(grants, S_FGTW);
    let mut ask = [0u8; 41];
    ask[0] = 38;
    ask[1..33].copy_from_slice(capsule);
    // On the heap, in the arc: [0][the whole length u64 LE][the bytes].
    let mut reply = alloc::vec![0u8; 9 + FLEET_PIECE];
    let mut at = 0u64;
    let mut probed = first;
    loop {
        ask[33..41].copy_from_slice(&at.to_le_bytes());
        // The first piece as the probe already took it, the rest asked here.
        let n = match probed.take() {
            Some(p) => {
                reply[..p.reply.len()].copy_from_slice(&p.reply);
                p.reply.len() as u64
            }
            None => ferros_sys::call_live(svc, &ask, &mut reply),
        };
        if n == ERR {
            return Err(net::Fail::Network);
        }
        if n < 10 || reply[0] != 0 {
            return Err(net::Fail::Missing(0));
        }
        let total = u64::from_le_bytes(reply[1..9].try_into().unwrap());
        if at == 0 {
            if size.is_some_and(|s| s != total) {
                return Err(net::Fail::Broken("its length is not the directory's"));
            }
            length.set(total);
            say(b"kists: a capsule from a fleet device\n");
        } else if total != length.get() {
            return Err(net::Fail::Broken("its length changed between pieces"));
        }
        // WHY the min: `n` is what fgtw sent, which may be more than the buffer took; the piece is what landed.
        let got = (n as usize).min(reply.len()) - 9;
        body(&reply[9..9 + got]).map_err(net::Fail::Broken)?;
        at += got as u64;
        if at >= total {
            return Ok(());
        }
    }
}

/// The fleet's answer to the probe: the first piece's reply as fgtw op 38 gave it ([0][the whole length u64 LE][the bytes]).
#[derive(Clone)]
struct Probed {
    reply: Vec<u8>,
}

/// The fleet probe's state, one capsule at a time.
#[derive(Clone)]
enum Probe {
    Idle,
    /// Asked for this capsule's first piece; the probe thread holds the call.
    Asking([u8; 32]),
    /// A fleet device answered with its first piece.
    Answered([u8; 32], Probed),
    /// Nobody answered (each said none, was given up on, or did not answer in time).
    Nobody,
}

/// The probe's doorbell: moved on when there is a capsule to ask the fleet for.
static PROBE_WORD: AtomicU64 = AtomicU64::new(0);

/// The fleet asked for this capsule's first piece on the probe's thread. False when not asked: the probe still holds an earlier ask (a sibling that has not answered that one is not asked another), or the fleet answered nobody earlier in this pass.
fn probe_start(capsule: &[u8; 32]) -> bool {
    let started = with(|s| {
        if s.fleet_quiet || matches!(s.probe, Probe::Asking(_)) {
            return false;
        }
        s.probe = Probe::Asking(*capsule);
        true
    });
    if started {
        PROBE_WORD.fetch_add(1, Ordering::AcqRel);
        ferros_sys::wake(&PROBE_WORD, 1);
    }
    started
}

/// The fleet's first piece of this capsule, if a device answered by now; None when it answered nobody or is still asking (the web goes on, and a late answer is left unused).
fn probe_take(capsule: &[u8; 32]) -> Option<Probed> {
    with(|s| match &s.probe {
        Probe::Answered(c, p) if c == capsule => {
            let p = p.clone();
            s.probe = Probe::Idle;
            Some(p)
        }
        _ => None,
    })
}

/// The fleet probe (2026-11-24): each capsule's first piece asked of the person's devices (fgtw op 38) on this thread, held as long as fgtw holds it (its own ask time, `capsule::ASK_US`), while the worker asks the web. Nobody answering marks the fleet quiet for the rest of the restore pass.
extern "C" fn fleet_probe(grants: u64) -> ! {
    let svc = cap(grants, S_FGTW);
    let mut reply = alloc::vec![0u8; 9 + FLEET_PIECE];
    loop {
        let seen = PROBE_WORD.load(Ordering::Acquire);
        let asking = with(|s| if let Probe::Asking(c) = s.probe { Some(c) } else { None });
        let Some(capsule) = asking else {
            ferros_sys::wait_world(&PROBE_WORD, seen, 0);
            continue;
        };
        let mut ask = [0u8; 41];
        ask[0] = 38;
        ask[1..33].copy_from_slice(&capsule);
        let n = ferros_sys::call_live(svc, &ask, &mut reply);
        let answered = n != ERR && n >= 10 && reply[0] == 0;
        with(|s| {
            if answered {
                // WHY the min: `n` is what fgtw sent, which may be more than the buffer took.
                s.probe = Probe::Answered(capsule, Probed { reply: reply[..(n as usize).min(reply.len())].to_vec() });
            } else {
                s.probe = Probe::Nobody;
                s.fleet_quiet = true;
            }
        });
        if !answered {
            say(b"kists: the fleet answered nobody for a capsule: not asked again in this restore pass\n");
        }
    }
}

/// The fleet's asks of this device (fgtw op 39, held until a sibling's `capsule_want` comes): each answered with the piece of `capsules.<blake3>` from its offset, or with none when the capsule is not here (fgtw op 40). While fgtw is not serving it is asked again after a wait that doubles to a second, as `space_watch` does: no doorbell exists for a server coming up.
extern "C" fn fleet_answer(grants: u64) -> ! {
    let svc = cap(grants, S_FGTW);
    let capsules = cap(grants, S_CAPSULES);
    // On the heap, in the arc: [40][id u32 LE][0][the whole length u64 LE][the bytes], or [40][id][1].
    let mut msg = alloc::vec![0u8; 14 + FLEET_PIECE];
    msg[0] = 40;
    let mut absent = freq() >> 6;
    loop {
        let mut w = [0u8; 44];
        let n = ferros_sys::call_live(svc, &[39], &mut w);
        if n == ERR {
            sleep_until(now() + absent);
            if absent < freq() {
                absent <<= 1;
            }
            continue;
        }
        absent = freq() >> 6;
        // Empty: another call took this one's place.
        if n != 44 {
            continue;
        }
        let mut capsule = [0u8; 32];
        capsule.copy_from_slice(&w[4..36]);
        let offset = u64::from_le_bytes(w[36..44].try_into().unwrap());
        msg[1..5].copy_from_slice(&w[..4]);
        // WHY the bound on the offset: SYS_STORE carries a read's offset in 32 bits (ferros_sys::store_get_addr_at), so a sibling's offset past them would read from the wrong place; no capsule here is that long.
        let read = if offset < 1 << 32 { ferros_sys::store_get_addr_at(capsules, &capsule, offset as usize, &mut msg[14..]) } else { None };
        let len = match read {
            Some(whole) if (offset as usize) < whole => {
                msg[5] = 0;
                msg[6..14].copy_from_slice(&(whole as u64).to_le_bytes());
                // WHY the min: the last piece is what the capsule holds past the offset, shorter than the buffer.
                14 + (whole - offset as usize).min(FLEET_PIECE)
            }
            _ => {
                msg[5] = 1;
                6
            }
        };
        let mut r = [0u8; 1];
        let _ = ferros_sys::call_live(svc, &msg[..len], &mut r);
    }
}

/// The offers' watcher (docs/KISTS.md "Stowing"): the kernel's offers' doorbell held on this thread; each time it rings, the offer not yet ended taken (SYS_OFFER op 1) and queued as a job for the worker. Taken again at start, so a stower that started again takes up an offer its predecessor left.
extern "C" fn offer_watch(grants: u64) -> ! {
    let stow = cap(grants, S_STOW);
    if !ferros_sys::offer::doorbell(stow, &OFFER_WORD) {
        say(b"kists: no offers' doorbell (a kernel without SYS_OFFER): no kist is stowed over USB\n");
        loop {
            ferros_sys::wait_world(&OFFER_WORD, OFFER_WORD.load(Ordering::Acquire), 0);
        }
    }
    loop {
        let seen = OFFER_WORD.load(Ordering::Acquire);
        if let Some((capsule, len)) = ferros_sys::offer::take(stow) {
            let added = with(|s| {
                if s.jobs.iter().any(|j| j.kind == KIND_OFFER && j.capsule == capsule && !finished(j.stage)) {
                    return None;
                }
                if !make_room(s) {
                    return Some(false);
                }
                s.jobs.push(Job { kind: KIND_OFFER, capsule, developer: [0; 32], option: [0; 32], name: String::new(), stage: STAGE_QUEUED, why: 0, got: 0, total: len, who: String::new(), offered: None, answer: None, unstow: 0, auto: false, puck: None, pie: [WHOLE, 0, 0] });
                Some(true)
            });
            match added {
                Some(true) => {
                    say(b"kists: a kist offered over USB, checking it to stow\n");
                    kick();
                    ring();
                }
                // Every job slot under way: refused for room, its bytes dropped.
                Some(false) => {
                    ferros_sys::offer::tell(stow, &capsule, ferros_kist::offer::REFUSED, WHY_ROOM, 0);
                    drop_offered(grants, &capsule);
                }
                None => {}
            }
        }
        ferros_sys::wait_world(&OFFER_WORD, seen, 0);
    }
}

/// A kist offered over USB (KIND_OFFER), on the worker: before the person's answer, every check the directory's path makes (`offer_check`), then the glass (`STAGE_ASKING`); after it, Stow into their list or Cancel (`offer_answer`). Each state told to the kernel, which answers the host's held read.
fn offer(grants: u64, i: usize, job: &Job) {
    let stow = cap(grants, S_STOW);
    let r = match job.answer {
        None => offer_check(grants, i, job),
        Some(stow) => offer_answer(grants, i, job, stow),
    };
    let (state, why, flags) = match r {
        Ok((state, flags)) => (state, 0, flags),
        Err(why) => {
            // A signed offer refused: kept in the flash log with the kist's name where it was read (the kernel keeps its own line with the computer and the reason). Asked before the offer is told ended, while the kernel still answers for it.
            // A fleet session's offer refused is kept the same way (docs/FLEET-SESSION.md "The stow verb").
            let whose = match ferros_sys::offer::signer(stow, &job.capsule) {
                ferros_sys::offer::Signer::Unsigned => None,
                ferros_sys::offer::Signer::Session { .. } | ferros_sys::offer::Signer::SessionOver => Some("a fleet session's offer"),
                _ => Some("a signed offer"),
            };
            if let Some(whose) = whose {
                let name = with(|s| s.jobs.iter().find(|j| j.kind == KIND_OFFER && j.capsule == job.capsule).map(|j| j.name.clone()).unwrap_or_default());
                let c = &job.capsule;
                let l = alloc::format!("kist offer: {whose} refused, nothing put to the person: {} (capsule G#{:02X}{:02X}{:02X}{:02X}): {}\n", if name.is_empty() { "a capsule not read as a kist" } else { name.as_str() }, c[0], c[1], c[2], c[3], ferros_kist::offer::words(why));
                ferros_sys::console_flash(grants, l.as_bytes());
            }
            drop_offered(grants, &job.capsule);
            fail(i, why);
            let mut l = Vec::new();
            l.extend_from_slice(b"kists: an offer not stowed: ");
            l.extend_from_slice(ferros_kist::offer::words(why).as_bytes());
            l.push(b'\n');
            say(&l);
            (ferros_kist::offer::REFUSED, why, 0)
        }
    };
    // The kernel answers the host's held read with it; one it no longer has (the person left, the device started again) is said here, as the host then hears "gone".
    if !ferros_sys::offer::tell(stow, &job.capsule, state, why, flags) {
        let mut l = Vec::new();
        l.extend_from_slice(b"kists: the kernel no longer has this offer, so the host did not hear it ");
        l.extend_from_slice(ferros_kist::offer::state_name(state).as_bytes());
        l.push(b'\n');
        say(&l);
    }
}

/// An offer's checks, as `bring` makes them for a capsule from the directory (SANDBOX.md's lifecycle, nothing skipped): the capsule read back from `capsules.` where the host put it and hashed as it passes (its blake3 must be the address offered, its length the one offered), its declaration, its version, every egg against the bundle it carries and the person's pin for its developer (`capsule::admit`), then the kernel's gate, checker and seal (`stow_check`; native code taken unchecked on a development build only). Ok(ASKING): on the glass, its job at `STAGE_ASKING` with what the page shows. Ok(CHECKING) in developer mode: its job queued again with Stow as its answer (auto-stow), the state the host has unchanged until the stow ends.
fn offer_check(grants: u64, i: usize, job: &Job) -> Result<(u8, u8), u8> {
    ferros_sys::offer::tell(cap(grants, S_STOW), &job.capsule, ferros_kist::offer::CHECKING, 0, 0);
    stage(i, STAGE_SIGNATURE, 0, job.total);
    let capsules = cap(grants, S_CAPSULES);
    let piece = unsafe { &mut *PIECE_BUF.0.get() };
    let mut intake = Intake::new();
    let mut at = 0usize;
    loop {
        let Some(whole) = ferros_sys::store_get_addr_at(capsules, &job.capsule, at, piece) else { return Err(WHY_VAULT) };
        if whole as u64 != job.total {
            return Err(WHY_SIZE);
        }
        // WHY: the value's length is the vault's; the last read is shorter than the piece.
        let n = (whole - at).min(piece.len());
        if n == 0 {
            return Err(WHY_VAULT);
        }
        intake.update(&piece[..n]).map_err(|_| WHY_EGGS)?;
        // The page's bar moves at each mebibyte.
        if (at + n) >> 20 != at >> 20 {
            stage(i, STAGE_SIGNATURE, (at + n) as u64, job.total);
        }
        at += n;
        if at >= whole {
            break;
        }
    }
    let taken = intake.finish().map_err(|_| WHY_EGGS)?;
    if taken.address != job.capsule {
        return Err(WHY_NOT_NAMED);
    }
    let (developer, option) = ferros_kist::identity(&taken.first).map_err(|_| WHY_NOT_KIST)?;
    let decl = ferros_kist::declaration(&taken.first).map_err(|_| WHY_NOT_KIST)?;
    let mut l = Vec::new();
    l.extend_from_slice(b"kists: ");
    l.extend_from_slice(decl.name.as_bytes());
    l.extend_from_slice(b" offered: read back from the vault whole, its blake3 the one offered; its signature next\n");
    say(&l);
    // Its version as its signed declaration gives it; one without (a capsule from before versions) is shown as 0.
    let version = ferros_kist::version_of(&taken.first).map_err(|_| WHY_NOT_KIST)?.unwrap_or_default();
    // Its channel: a channel this build does not know is no kist it takes.
    let channel = ferros_kist::channel_of(&taken.first).map_err(|_| WHY_NOT_KIST)?;
    with(|s| {
        if let Some(j) = s.jobs.iter_mut().find(|j| j.kind == KIND_OFFER && j.capsule == job.capsule) {
            j.developer = developer;
            j.option = option;
            j.name = decl.name.clone();
            j.puck = Some(decl.wants.iter().any(|w| w.0 == ferros_kist::PUCK));
        }
    });
    let list = ferros_kist::store::read(cap(grants, S_KISTS)).ok_or(WHY_NOBODY)?;
    let admitted = ferros_kist::capsule::admit(&taken.first, &taken.head.signer, &taken.head.eggs, &taken.file_hash, &list).map_err(|r| refused(i, &r))?;
    let mut l = Vec::new();
    l.extend_from_slice(b"kists: ");
    l.extend_from_slice(decl.name.as_bytes());
    l.extend_from_slice(b" offered: every egg checks out against its developer's keys; the kernel's check next\n");
    say(&l);
    stage(i, STAGE_CODE, 0, job.total);
    // A native kist offered to a production build: the ferros key's warrant for it from kists.fgtw.org, as a restore finds one (the owner's interim choice of 2026-12-07); none, and the kernel refuses it as before.
    let warrant = if !DEV && ferros_kist::native::kind(&taken.first) == ferros_kist::native::Kind::Native { warrant_by_hash(grants, &job.capsule) } else { None };
    let native = kernel_check(grants, i, &job.capsule, job.total, true, warrant.as_deref())?;
    // Every check has passed. An offer signed by a computer the person admitted (docs/KISTS.md "A signed offer"; the kernel verified the signature, and answers from its live list now) is held to two measures more before it is stowed with no tap: an update of a kist already in the person's list under this developer key and option, and not an older version (`ferros_kist::host::rule_for`, against the list `admit` just read). It never asks the person: one that fails either is refused with its reason, and so is one whose computer the person forgot meanwhile.
    // An offer a verified fleet session asked for (docs/FLEET-SESSION.md "The stow verb"; the owner, 2026-12-08: "for stows and things, that shouldn't need a tap on the glass") is stowed with no tap once every check has passed, with no measure more: the person asked for it, attested on their other device, and turned device remote control on here. The kernel answers for the session at this call: one that is over refuses.
    let (signed, session) = match ferros_sys::offer::signer(cap(grants, S_STOW), &job.capsule) {
        ferros_sys::offer::Signer::Unsigned => (false, false),
        ferros_sys::offer::Signer::Forgotten => return Err(WHY_NOT_ADMITTED),
        ferros_sys::offer::Signer::SessionOver => return Err(WHY_SESSION_OVER),
        ferros_sys::offer::Signer::Session { .. } => (false, true),
        ferros_sys::offer::Signer::Admitted { .. } => {
            ferros_kist::host::rule_for(&list, &developer, &option, &version)?;
            (true, false)
        }
    };
    // In developer mode (docs/KISTS.md "Stowing", auto-stow), and for a signed offer that passed its measures, the stower says Stow itself, on the path the person's tap takes (`answer`): the job queued again with its answer, never on the glass, and the host told nothing new until it is stowed.
    let auto = developer_mode() || signed || session;
    let mut l = Vec::new();
    l.extend_from_slice(b"kists: ");
    l.extend_from_slice(decl.name.as_bytes());
    l.extend_from_slice(if native { b" offered: native code, taken unchecked (a development build); ".as_slice() } else { b" offered: checked and sealed; " });
    l.extend_from_slice(if signed { b"stowing it without the tap (signed by an admitted computer: an update, not older)\n".as_slice() } else if session { b"stowing it without the tap (asked by a verified fleet session)\n" } else if auto { b"stowing it without the tap (developer mode)\n" } else { b"waiting on the person\n" });
    say(&l);
    with(|s| {
        if let Some(j) = s.jobs.iter_mut().find(|j| j.kind == KIND_OFFER && j.capsule == job.capsule) {
            j.offered = Some(Offered { decl, version, channel, admitted, native });
            j.got = j.total;
            j.stage = STAGE_ASKING;
            if auto {
                answer(s, Some(&job.capsule), true, true);
            }
        }
    });
    ring();
    if auto {
        return Ok((ferros_kist::offer::CHECKING, 0));
    }
    Ok((ferros_kist::offer::ASKING, if native { ferros_kist::offer::NATIVE } else { 0 }))
}

/// The person's answer to an offer (or the stower's own Stow in developer mode, `Job::auto`, which goes to the kernel with `offer::AUTO`): Stow puts it in their list (its developer's bundle pinned there at their first kist, as a stow from the directory does; an update keeps every answer for a right it still wants), Cancel drops its bytes and its job. Ok(STOWED or CANCELLED).
fn offer_answer(grants: u64, i: usize, job: &Job, stow: bool) -> Result<(u8, u8), u8> {
    if !stow {
        drop_offered(grants, &job.capsule);
        // By its capsule, not its place: another thread may have made room meanwhile.
        with(|s| s.jobs.retain(|j| !(j.kind == KIND_OFFER && j.capsule == job.capsule)));
        ring();
        let mut l = Vec::new();
        l.extend_from_slice(b"kists: ");
        l.extend_from_slice(job.name.as_bytes());
        l.extend_from_slice(b" not stowed: the person said Cancel\n");
        say(&l);
        return Ok((ferros_kist::offer::CANCELLED, 0));
    }
    let o = job.offered.clone().ok_or(WHY_NOT_KIST)?;
    stage(i, STAGE_STORING, job.total, job.total);
    let list_cap = cap(grants, S_KISTS);
    let mut list = ferros_kist::store::read(list_cap).ok_or(WHY_NOBODY)?;
    // A Stow the stower said itself (`Job::auto`) for a signed offer: the kernel's live list asked again, and the two measures taken again against the list as it is now, right before it is written. A computer forgotten since the check, or a list that changed under it, refuses here. A person's own tap, and developer mode's Stow of an offer not signed, ask nothing.
    let signer = if job.auto { ferros_sys::offer::signer(cap(grants, S_STOW), &job.capsule) } else { ferros_sys::offer::Signer::Unsigned };
    match signer {
        ferros_sys::offer::Signer::Unsigned => {}
        ferros_sys::offer::Signer::Forgotten => return Err(WHY_NOT_ADMITTED),
        // A fleet session's offer: the kernel asked again right before the list is written, so a session that ended since the check refuses here.
        ferros_sys::offer::Signer::SessionOver => return Err(WHY_SESSION_OVER),
        ferros_sys::offer::Signer::Session { .. } => {}
        ferros_sys::offer::Signer::Admitted { .. } => ferros_kist::host::rule_for(&list, &job.developer, &job.option, &o.version)?,
    }
    let signed = matches!(signer, ferros_sys::offer::Signer::Admitted { .. });
    let session = matches!(signer, ferros_sys::offer::Signer::Session { .. });
    let at = ferros_detail::eagle_now();
    pin(i, &mut list, &job.developer, &o.admitted, at)?;
    let old = list.by_identity(&job.developer, &job.option).map(|k| k.capsule);
    let k = list.stow(job.capsule, job.developer, job.option, &o.decl);
    // Carried in over USB: no URL to fetch it again from (a restore finds it on the person's other devices or in the directory by its blake3); an update's old source names the old capsule.
    list.kists[k].source = None;
    list.kists[k].stowed = at;
    list.kists[k].version = Some(o.version.clone());
    list.kists[k].channel = o.channel;
    // Its icon's identity, from the capsule in the vault, named in the list with the rest (as `stow`).
    let icon = capsule_icon(grants, &job.capsule);
    list.kists[k].icon = icon.as_ref().map(|(hp, _)| *hp);
    if !ferros_kist::store::write(list_cap, &list, at) {
        return Err(WHY_VAULT);
    }
    red(i, 2);
    copy_changed(grants);
    unhide(grants, &job.developer, &job.option);
    index_icon_read(grants, icon.as_ref().map(|(hp, icon)| (&job.capsule, hp, icon)), &job.developer, &job.option);
    if let Some(old) = old.filter(|c| *c != job.capsule && list.by_capsule(c).is_none()) {
        drop_capsule(grants, &old);
    }
    stage(i, STAGE_DONE, job.total, job.total);
    if signed {
        // A signed offer's Stow: kept in the flash log (it survives a reset) with who sent it and what went in, so a stow nobody tapped is on the record: the computer's name, the kist, its version, its capsule's first bytes.
        let mut l = String::new();
        l.push_str("kist offer: stowed with no tap, signed by the admitted computer ");
        l.push_str(signer.name());
        l.push_str(": ");
        l.push_str(&job.name);
        l.push_str(", version A#");
        let _ = ferros_kist::write_version(&mut l, ferros_kist::tatau::Fmt::new(ferros_kist::tatau::Base::Arabic, ferros_kist::tatau::Style::Words), &o.version.0);
        let c = &job.capsule;
        l.push_str(&alloc::format!(", capsule G#{:02X}{:02X}{:02X}{:02X}\n", c[0], c[1], c[2], c[3]));
        ferros_sys::console_flash(grants, l.as_bytes());
    } else if session {
        // A fleet session's Stow: kept in the flash log with what went in (the kernel keeps its own line with the device that asked).
        let mut l = String::new();
        l.push_str("kist offer: stowed with no tap, asked by a verified fleet session: ");
        l.push_str(&job.name);
        l.push_str(", version A#");
        let _ = ferros_kist::write_version(&mut l, ferros_kist::tatau::Fmt::new(ferros_kist::tatau::Base::Arabic, ferros_kist::tatau::Style::Words), &o.version.0);
        let c = &job.capsule;
        l.push_str(&alloc::format!(", capsule G#{:02X}{:02X}{:02X}{:02X}\n", c[0], c[1], c[2], c[3]));
        ferros_sys::console_flash(grants, l.as_bytes());
    } else if job.auto {
        // Developer mode's Stow: on the console and in the flash log (it survives a reset), with what was stowed, so a run without a tap still says what went in.
        let mut l = String::new();
        l.push_str("kist offer: stowed automatically (developer mode): ");
        l.push_str(&job.name);
        l.push_str(", version A#");
        let _ = ferros_kist::write_version(&mut l, ferros_kist::tatau::Fmt::new(ferros_kist::tatau::Base::Arabic, ferros_kist::tatau::Style::Words), &o.version.0);
        l.push('\n');
        ferros_sys::console_flash(grants, l.as_bytes());
    } else {
        let mut l = Vec::new();
        l.extend_from_slice(b"kists: stowed ");
        l.extend_from_slice(job.name.as_bytes());
        l.extend_from_slice(b", the person said Stow\n");
        say(&l);
    }
    // `AUTO` is developer mode's alone; a signed offer's flag (`offer::HOST`) and a fleet session's (`offer::SESSION`) are the kernel's to set, which knows where the offer came from.
    Ok((ferros_kist::offer::STOWED, o.native as u8 | if job.auto && !signed && !session { ferros_kist::offer::AUTO } else { 0 }))
}

/// An offered capsule's bytes dropped (refused or cancelled), unless the person's list names it already (the same capsule offered again: their kist stays).
fn drop_offered(grants: u64, capsule: &[u8; 32]) {
    if ferros_kist::store::read(cap(grants, S_KISTS)).is_some_and(|l| l.by_capsule(capsule).is_some()) {
        return;
    }
    drop_capsule(grants, capsule);
}

/// Op 6: a checked offer as the page shows it, or [1] when that capsule is no offer waiting on the person. [0][length u64 LE][flags: bit 0 native][developer 32][the version's part count u8, each part u64 LE (at most 16)][name length, name][developer's name length, name][wants n][per want: right u8, reason length u8, reason (at most 128 bytes)].
fn offer_reply(s: &State, capsule: &[u8; 32]) -> Vec<u8> {
    let Some((j, o)) = s.jobs.iter().filter(|j| j.kind == KIND_OFFER && j.capsule == *capsule && j.stage == STAGE_ASKING).find_map(|j| j.offered.as_ref().map(|o| (j, o))) else { return alloc::vec![1] };
    let mut r = Vec::with_capacity(512);
    r.push(0);
    r.extend_from_slice(&j.total.to_le_bytes());
    r.push(o.native as u8);
    r.extend_from_slice(&j.developer);
    // WHY each cut: one reply (4 KiB) holds it all: 16 parts, 32-byte names, eight wants of 128-byte reasons are under 1.5 KiB.
    let parts = &o.version.0[..o.version.0.len().min(16)];
    r.push(parts.len() as u8);
    for p in parts {
        r.extend_from_slice(&p.to_le_bytes());
    }
    let name = &o.decl.name.as_bytes()[..o.decl.name.len().min(32)];
    r.push(name.len() as u8);
    r.extend_from_slice(name);
    let dev = o.admitted.name.as_deref().unwrap_or("");
    let dev = &dev.as_bytes()[..dev.len().min(32)];
    r.push(dev.len() as u8);
    r.extend_from_slice(dev);
    let wants = &o.decl.wants[..o.decl.wants.len().min(16)];
    r.push(wants.len() as u8);
    for (right, reason) in wants {
        let reason = &reason.as_bytes()[..reason.len().min(128)];
        r.push(*right);
        r.push(reason.len() as u8);
        r.extend_from_slice(reason);
    }
    r
}

/// The capsule's bytes in the vault dropped (a failed stow, an unstow, an update's old version).
fn drop_capsule(grants: u64, capsule: &[u8; 32]) {
    let _ = ferros_sys::store_delete_addr(cap(grants, S_CAPSULES), capsule);
}

/// The icon a stowed kist's capsule carries, by its content identity (`hp`: ferros_kist `icon_section_hp`), put in the icon index (`kists.icons`, ferros_kept::icon), device data the map reads each circle's icon from; None for a kist whose capsule carries none, or once it is unstowed here. Only the section is read from the vault: the header's first bytes for where it lies, then its own bytes.
/// The kists here with no entry in the icon index (stowed before it existed, 2026-11-20, or while a stow's index write failed): each one's icon put in it, from the capsule already here. Run with each restore pass, which follows the identity service's doorbell: the stower's own start is too early, the person's list reading as no kists until their key is held (the Pro, 2026-11-20, b1063: "the icon pass at the start: A#0 kists").
fn icon_pass(grants: u64, list: &ferros_kist::Kists) {
    let Some(icons) = index_read(grants) else { return };
    // Also a kist in the index whose decoded icon does not read (`decoded_here`: kept by a stower from before 2026-12-13 with other primaries, which the map reads as no icon): decoded again from the capsule here, with no new stow.
    // The decoded icons are read for this once in the stower's life, at its first pass with kists in the list (each is A#262_311 bytes of the vault's, and a document written by this stower reads): later passes look at the index alone, as before.
    static READ_ONCE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    let read = !list.kists.is_empty() && !READ_ONCE.swap(true, core::sync::atomic::Ordering::Relaxed);
    let list_cap = cap(grants, S_KISTS);
    let todo: Vec<&ferros_kist::Kist> = list.kists.iter().filter(|k| !icons.iter().any(|(t, h)| *t == k.thing() && !(read && decoded_here(list_cap, h) == Some(false)))).collect();
    if todo.is_empty() {
        return;
    }
    keep(&alloc::format!("kists: the icon pass: A#{} of A#{} kists not in the index, or their decoded icon not readable", todo.len(), list.kists.len()));
    for k in todo {
        index_icon(grants, Some(&k.capsule), &k.developer, &k.option);
    }
    keep("kists: the icon pass done");
}

/// The `icon` section of a capsule this device holds, read from the vault: its content identity (`hp`) and the icon. Only the section is read: the header's first bytes for where it lies, then its own bytes. None for a capsule that is not here or carries none.
fn capsule_icon(grants: u64, c: &[u8; 32]) -> Option<(ferros_thing::Hp, ferros_kist::Icon)> {
    let caps = cap(grants, S_CAPSULES);
    let mut head = alloc::vec![0u8; 1 << 16];
    let n = ferros_sys::store_get_addr_at(caps, c, 0, &mut head)?;
    let Ok(Some((at, len))) = ferros_kist::icon_span(&head[..n.min(head.len())]) else { return None };
    // As large as the capsule carries (2026-11-24: the 1 MiB and 64 KiB icon ceilings are gone, founding rule 3): only memory that is not there refuses it, said so, rather than a guessed size.
    let mut section = Vec::new();
    if section.try_reserve_exact(len).is_err() {
        keep(&alloc::format!("kists: icon of capsule G#{:02X}{:02X}{:02X}{:02X}: its section of A#{len} bytes does not fit in memory; not read", c[0], c[1], c[2], c[3]));
        return None;
    }
    section.resize(len, 0);
    let got = ferros_sys::store_get_addr_at(caps, c, at, &mut section)?;
    if got < at + len {
        return None;
    }
    ferros_kist::icon_section_read(&section).ok()
}

/// Decoded once, at stow (`decode_icon`). Each step a kept line (`keep`), so a reset leaves where it got.
fn index_icon(grants: u64, capsule: Option<&[u8; 32]>, developer: &[u8; 32], option: &[u8; 32]) {
    let read = capsule.and_then(|c| {
        let read = capsule_icon(grants, c);
        if read.is_none() && ferros_sys::store_get_addr_at(cap(grants, S_CAPSULES), c, 0, &mut [0u8; 1]).is_none() {
            keep(&alloc::format!("kists: icon of capsule G#{:02X}{:02X}{:02X}{:02X}: its capsule not readable here", c[0], c[1], c[2], c[3]));
        }
        read.map(|r| (*c, r))
    });
    index_icon_read(grants, read.as_ref().map(|(c, (hp, icon))| (c, hp, icon)), developer, option);
}

/// `index_icon` with the capsule's icon already read (`capsule_icon`), so a stow that names the icon in the person's list reads it once.
fn index_icon_read(grants: u64, read: Option<(&[u8; 32], &ferros_thing::Hp, &ferros_kist::Icon)>, developer: &[u8; 32], option: &[u8; 32]) {
    let hp = read.and_then(|(c, hp, icon)| {
        keep(&alloc::format!("kists: icon {} of capsule G#{:02X}{:02X}{:02X}{:02X}: read from its capsule, A#{} bytes of AV1", hp_short(hp), c[0], c[1], c[2], c[3], icon.av1.len()));
        // Decoded once, at stow: what the display draws, in `kists.` under the icon's `hp` (one icon in two builds is decoded once). An icon that does not decode has no `hp` in the index, so its circle shows the slate and nothing asks for it.
        decode_icon(grants, hp, icon).then_some(*hp)
    });
    index_set(grants, ferros_thing::kist(developer, option), hp);
}

/// The icon index read (`kists.icons`): empty when none was written; None when the vault refuses or it does not fit the read.
fn index_read(grants: u64) -> Option<Vec<(ferros_thing::Ht, ferros_thing::Hp)>> {
    let mut b = alloc::vec![0u8; 1 << 16];
    match ferros_sys::store_read_at(cap(grants, S_KISTS), ferros_kept::icon::INDEX, 0, &mut b) {
        ferros_sys::NOTHING => Some(Vec::new()),
        n if n != ferros_sys::ERR && (n as usize) <= b.len() => Some(ferros_kept::icon::read_index(&b[..n as usize]).unwrap_or_default()),
        _ => None,
    }
}

/// A thing's icon set in the icon index (or taken out, with None), written when that changes it. True when the index was written.
fn index_set(grants: u64, thing: ferros_thing::Ht, hp: Option<ferros_thing::Hp>) -> bool {
    let Some(mut icons) = index_read(grants) else {
        keep("kists: the icon index not readable");
        return false;
    };
    if !ferros_kept::icon::set(&mut icons, thing, hp) {
        return false;
    }
    let ok = ferros_kept::icon::index(&icons, ferros_detail::eagle_now()).is_some_and(|d| ferros_sys::store_set(cap(grants, S_KISTS), ferros_kept::icon::INDEX, &d));
    keep(&alloc::format!("kists: the icon index {}: A#{} icons", if ok { "written" } else { "NOT taken by the vault" }, icons.len()));
    ok
}

/// The person's list names each kist's icon (ferros_kist `Kist::icon`, icons ahead of capsules, owner 2026-12-12) wherever this device holds the capsule and the entry names none yet: a list from before, or an entry that came from the space written by a device from before. Read from the capsule's signed `icon` section, written in one write of the list, and the identity service told, so the person's other devices learn which icon to ask for before they have the capsule.
/// A capsule that carries no icon is read again at each pass (its head, one read): nothing marks "none" in the list, where an absent field is a list from before.
fn name_icons(grants: u64, have: &[[u8; 32]]) {
    let list_cap = cap(grants, S_KISTS);
    let Some(mut list) = ferros_kist::store::read(list_cap) else { return };
    let mut named = 0usize;
    for k in list.kists.iter_mut().filter(|k| k.icon.is_none() && have.contains(&k.capsule)) {
        if let Some((hp, _)) = capsule_icon(grants, &k.capsule) {
            k.icon = Some(hp);
            named += 1;
        }
    }
    if named == 0 {
        return;
    }
    let ok = ferros_kist::store::write(list_cap, &list, ferros_detail::eagle_now());
    keep(&alloc::format!("kists: A#{named} kists' icons named in the person's list{}", if ok { "" } else { ": NOT taken by the vault" }));
    if ok {
        copy_changed(grants);
    }
}

/// Icons ahead of capsules (owner, 2026-12-12; docs/KISTS.md "Icons ahead of capsules"): for each kist the person's list names whose capsule is not on this device and whose icon the list names (`Kist::icon`), the icon alone asked of the person's other devices, before any capsule's restore is queued, so its circle has its picture (in the not-loaded look) while the capsule is still to come.
/// Over the fleet's capsule source as it stands (fgtw op 38, a piece of a capsule from an offset): the capsule's head, then its `icon` section's own bytes (ferros_kist::ahead). What comes is the AV1 icon as it sits in the capsule on the device that answered; it is taken only if its BLAKE3 is the `hp` the list names, then decoded as any icon is (`decode_icon`) and put in the icon index, the existing one in `kists.`.
/// An icon already decoded here (another build of the kist had it, or an earlier pass) is indexed with nothing asked.
/// The fleet answering nobody for one icon ends the asking for this pass, as the capsules' probe has it (`fleet_quiet`): devices only heard, or none, never hold the capsules' restore up one ask time an icon. The next pass (the space moved, a link came up, the page opened) asks again.
fn icons_ahead(grants: u64, list: &ferros_kist::Kists, have: &[[u8; 32]]) {
    let Some(icons) = index_read(grants) else { return };
    let todo: Vec<(&ferros_kist::Kist, ferros_thing::Hp)> = list.kists.iter().filter(|k| !have.contains(&k.capsule)).filter_map(|k| k.icon.map(|hp| (k, hp))).filter(|(k, hp)| !icons.iter().any(|(t, h)| *t == k.thing() && h == hp)).collect();
    if todo.is_empty() {
        return;
    }
    keep(&alloc::format!("kists: icons ahead: A#{} kists whose capsule is not here have an icon named and not indexed", todo.len()));
    let mut asking = true;
    let mut brought = 0usize;
    for (k, hp) in todo {
        let here = ferros_sys::store_get_addr(cap(grants, S_KISTS), hp.as_bytes(), &mut [0u8; 1]).is_some();
        let decoded = here
            || match asking.then(|| fleet_icon(grants, &k.capsule, hp)) {
                Some(Ok(icon)) => decode_icon(grants, &hp, &icon),
                Some(Err(why)) => {
                    keep(&alloc::format!("kists: icon {} of {} not brought from the fleet: {why}", hp_short(&hp), k.name));
                    // WHY the test by its words: nobody answering ends the asking for this pass; an icon that was refused says nothing of the next one.
                    asking = why != NOBODY;
                    false
                }
                None => false,
            };
        if decoded && index_set(grants, k.thing(), Some(hp)) {
            brought += 1;
            // The map reads the index again when the deck's generation moves: the circle has its icon now.
            // WHY wrapping: a generation is compared for change only, and a wrap after 2^32 changes is a change like any other.
            with(|s| s.deck_gen = s.deck_gen.wrapping_add(1));
            ring();
        }
    }
    keep(&alloc::format!("kists: icons ahead done: A#{brought} indexed"));
}

/// The pandok's icons (owner, 2026-12-29: "Need to see the icons in the pandok, they only show when stowed now."): each icon the directory's entries name (`Entry::icon`, its developer's signed word) that is not decoded here yet, brought alone from the developer's web host and decoded into `kists.` under its `hp`, where every icon is kept and the map reads it for the entry's card.
/// Nothing is put in the icon index: that names the icons of the person's own kists, and a directory entry is nobody's until it is stowed.
/// A network that is not there ends the pass (the directory came from a cache or the link fell since): the next read of the directory asks again.
fn directory_icons(grants: u64) {
    let Some(d) = with(|s| if s.dir_state == 2 { s.dir.clone() } else { None }) else { return };
    let list_cap = cap(grants, S_KISTS);
    let mut brought = 0usize;
    for e in &d.kists {
        let Some(hp) = e.icon else { continue };
        if ferros_sys::store_get_addr(list_cap, hp.as_bytes(), &mut [0u8; 1]).is_some() {
            continue;
        }
        match web_icon(grants, e, hp) {
            Ok(icon) => {
                if decode_icon(grants, &hp, &icon) {
                    brought += 1;
                    // The map reads the pandok's icons again when the deck's generation moves.
                    // WHY wrapping: as `icons_ahead`.
                    with(|s| s.deck_gen = s.deck_gen.wrapping_add(1));
                    ring();
                }
            }
            Err(why) => {
                keep(&alloc::format!("kists: icon {} of {} in the pandok not brought from the web: {why}", hp_short(&hp), e.name));
                if why == NO_NETWORK {
                    break;
                }
            }
        }
    }
    if brought != 0 {
        keep(&alloc::format!("kists: the pandok's icons: A#{brought} brought from the web and decoded"));
    }
}

/// Why `web_icon` brought nothing when no host could be reached at all.
const NO_NETWORK: &str = "the network is not there";

/// One kist's icon from its developer's web host, ahead of its capsule: the capsule's head, then its `icon` section from its own offset, each a ranged GET ended as soon as it has given what was wanted (ferros_kist::ahead `Stream`).
/// The host is not trusted: the section is taken only if its BLAKE3 is the `hp` the developer's signed entry names, and the capsule's length is the entry's.
/// A host that answers a ranged request with the whole capsule (a 200) is refused rather than read thru to the section.
fn web_icon(grants: u64, e: &Entry, want: ferros_thing::Hp) -> Result<ferros_kist::Icon, &'static str> {
    use ferros_kist::ahead::{Ahead, Step, Stream};
    let udp = cap(grants, S_UDP);
    let mut last = "its entry names no web host";
    for url in &e.web {
        let mut ahead = Ahead::new(want);
        let mut from = 0u64;
        loop {
            let mut stream = Stream::new(&mut ahead, e.size, from);
            let mut step = None;
            let r = net::get_from(
                udp,
                url,
                from,
                |resp| if resp.starts_at() == from { Ok(()) } else { Err("the host does not answer byte ranges") },
                |b| match stream.feed(b) {
                    None => Ok(()),
                    s => {
                        step = s;
                        // The request ends here: what was wanted of it has come.
                        Err("taken")
                    }
                },
            );
            match (step, r) {
                (Some(Step::Icon(icon)), _) => return Ok(icon),
                (Some(Step::Ask(next)), _) => from = next,
                (Some(Step::Refused(why)), _) => {
                    last = why;
                    break;
                }
                (None, Err(net::Fail::Network)) => {
                    last = NO_NETWORK;
                    break;
                }
                (None, Err(net::Fail::Missing(_))) => {
                    last = "the host does not have the capsule";
                    break;
                }
                (None, Err(net::Fail::Broken(why))) => {
                    last = why;
                    break;
                }
                (None, Ok(())) => {
                    last = "the capsule ended before its icon";
                    break;
                }
            }
        }
    }
    Err(last)
}

/// Why `fleet_icon` brought nothing when no device answered (none heard, each said none or was given up on, or their time ran out).
const NOBODY: &str = "no device of the fleet answered";

/// One kist's icon from the person's other devices, ahead of its capsule: the capsule's head and then its `icon` section, each an op 38 of the identity service (as `fleet_get` asks a capsule's pieces), checked against the `hp` the list names (ferros_kist::ahead `Ahead`).
fn fleet_icon(grants: u64, capsule: &[u8; 32], want: ferros_thing::Hp) -> Result<ferros_kist::Icon, &'static str> {
    use ferros_kist::ahead::{Ahead, Step};
    let svc = cap(grants, S_FGTW);
    let mut ask = [0u8; 41];
    ask[0] = 38;
    ask[1..33].copy_from_slice(capsule);
    // On the heap, in the arc: [0][the whole length u64 LE][the bytes].
    let mut reply = alloc::vec![0u8; 9 + FLEET_PIECE];
    let mut ahead = Ahead::new(want);
    let mut at = 0u64;
    loop {
        ask[33..41].copy_from_slice(&at.to_le_bytes());
        let n = ferros_sys::call_live(svc, &ask, &mut reply);
        if n == ERR {
            return Err("the identity service is not serving");
        }
        if n < 10 || reply[0] != 0 {
            return Err(NOBODY);
        }
        let total = u64::from_le_bytes(reply[1..9].try_into().unwrap());
        // WHY the min: `n` is what fgtw sent, which may be more than the buffer took; the piece is what landed.
        let got = (n as usize).min(reply.len());
        match ahead.piece(at, total, &reply[9..got]) {
            Step::Ask(next) => at = next,
            Step::Icon(icon) => return Ok(icon),
            Step::Refused(why) => return Err(why),
        }
    }
}

/// Whether `kists.` holds icon `hp` decoded: None nothing under it, Some(true) a document that reads as that icon's texels (ferros_kept::icon `read_decoded`, what the map hands the display), Some(false) something else (a document from a stower before 2026-12-13 that names other primaries, or a value cut short).
fn decoded_here(list_cap: u64, hp: &ferros_thing::Hp) -> Option<bool> {
    let mut probe = [0u8; 1];
    let total = ferros_sys::store_get_addr_at(list_cap, hp.as_bytes(), 0, &mut probe)?;
    // WHY: the length is the vault's word for a value under this name; a decoded icon is A#262_311 bytes, so anything past 1 MiB is not one and is not read (as the map's `read_decoded`).
    if total > 1 << 20 {
        return Some(false);
    }
    let mut doc = alloc::vec![0u8; total];
    let mut at = 0;
    while at < total {
        let end = (at + ferros_sys::STORE_MAX).min(total);
        if ferros_sys::store_get_addr_at(list_cap, hp.as_bytes(), at, &mut doc[at..end]) != Some(total) {
            return Some(false);
        }
        at = end;
    }
    Some(ferros_kept::icon::read_decoded(&doc, hp).is_some())
}

/// An icon decoded into what the display draws and kept in `kists.` under its `hp` (ferros_kept::icon `decoded`), unless it is there already: its AV1 handed to the icon decoder (std/icondec, `icons`, started on demand by the kernel, holding nothing but its endpoint) in pieces, the texels taken back in pieces. True once the decoded icon is in the vault.
fn decode_icon(grants: u64, hp: &ferros_thing::Hp, icon: &ferros_kist::Icon) -> bool {
    use ferros_kept::icon::{dec, TEXELS};
    let list_cap = cap(grants, S_KISTS);
    let name = hp_short(hp);
    // Decoded already only when what is kept reads as this icon (ferros_kept::icon `read_decoded`, as the map reads it): a document a stower from before 2026-12-13 wrote with other primaries is not read by anything, so the icon is decoded again from its capsule and the new document takes the old one's place.
    match decoded_here(list_cap, hp) {
        Some(true) => {
            keep(&alloc::format!("kists: icon {name}: decoded already"));
            return true;
        }
        Some(false) => keep(&alloc::format!("kists: icon {name}: what is kept under it does not read as a decoded icon; decoded again, to the decoder (icons)")),
        None => keep(&alloc::format!("kists: icon {name}: not decoded yet; to the decoder (icons)")),
    }
    let ep = cap(grants, S_ICONS);
    let encoding = if icon.encoding == ferros_kist::vsf::visual::Encoding::Gamma2 { dec::GAMMA2 } else { dec::G2T };
    let mut m = alloc::vec![0u8; 7 + dec::PIECE];
    let mut r = [0u8; 1];
    let pieces = icon.av1.chunks(dec::PIECE).count();
    for (k, piece) in icon.av1.chunks(dec::PIECE).enumerate() {
        m[0] = dec::OP_AV1;
        m[1] = encoding;
        m[2..6].copy_from_slice(&((k * dec::PIECE) as u32).to_le_bytes());
        m[6] = (k + 1 == pieces) as u8;
        m[7..7 + piece.len()].copy_from_slice(piece);
        let n = ferros_sys::call(ep, &m[..7 + piece.len()], &mut r);
        if k == 0 {
            keep(&alloc::format!("kists: icon {name}: the decoder answered its first piece ({})", if n == ferros_sys::ERR { "ERR".into() } else { alloc::format!("A#{n} bytes, G#{:X}", r[0]) }));
        }
        if n != 1 || r[0] != 0 {
            keep(&alloc::format!("kists: icon {name}: the decoder refused piece A#{k} of A#{pieces}"));
            return false;
        }
    }
    keep(&alloc::format!("kists: icon {name}: decoded; taking the texels"));
    let mut texels = alloc::vec![0u8; TEXELS];
    let mut at = 0;
    while at < TEXELS {
        let mut ask = [0u8; 5];
        ask[0] = dec::OP_TEXELS;
        ask[1..].copy_from_slice(&(at as u32).to_le_bytes());
        let n = ferros_sys::call(ep, &ask, &mut texels[at..(at + dec::PIECE).min(TEXELS)]);
        // WHY: the answer's length is the decoder's word; none (or an error) is no icon, and past what was asked is refused rather than trusted.
        if n == 0 || n == ferros_sys::ERR || n as usize > dec::PIECE {
            keep(&alloc::format!("kists: icon {name}: the texels stopped at A#{at}"));
            return false;
        }
        at += n as usize;
    }
    let ok = ferros_kept::icon::decoded(hp, &texels, ferros_detail::eagle_now()).is_some_and(|d| ferros_sys::store_set_addr(list_cap, hp.as_bytes(), &d));
    keep(&alloc::format!("kists: icon {name}: decoded icon {}", if ok { "kept in kists." } else { "NOT taken by the vault" }));
    ok
}

/// Stages 0 to 3 for one capsule from one URL: fetched into the vault as it streams, its signature checked (its blake3, its size, its identity, every egg against the developer bundle it carries, and that bundle the one the person pinned for its developer), committed, then checked and sealed by the kernel. On any failure its bytes are dropped. Returns what was taken in (its first bytes carry its declaration) and what to pin.
/// `entry`, when the capsule came by its developer's entry: its own signed declaration must agree with it (`entry::agrees`), or it is refused with `WHY_ENTRY`. `restore`: a capsule the person's list already names, which on a development build may be native (`RESTORE_NATIVE`). `warrant`: the ferros key's warrant for this capsule, already checked (`warrant_by_hash`): its native code is fetched whole and the kernel checks the warrant again and seals it, in either build (the owner's interim choice of 2026-12-07).
#[allow(clippy::too_many_arguments)]
fn bring(grants: u64, i: usize, origin: Origin, expect: &[u8; 32], size: Option<u64>, developer: &[u8; 32], option: &[u8; 32], entry: Option<&Entry>, restore: bool, warrant: Option<&[u8]>) -> Result<(Taken, ferros_kist::capsule::Admitted), u8> {
    let total = size.unwrap_or(0);
    let began = now();
    stage(i, STAGE_FETCHING, 0, total);
    let capsules = cap(grants, S_CAPSULES);
    let piece = unsafe { &mut *PIECE_BUF.0.get() };
    // A download of this capsule from this URL that broke in transit goes on from where it stopped (`Partial`; ferros_kist::fetch `resume_from`): its hashes, the vault's pieces and the bytes after them as they were, and only the rest asked for.
    let parked = match origin {
        Origin::Url(u) => with(|s| {
            let k = s.partials.iter().position(|p| p.capsule == *expect)?;
            (ferros_kist::fetch::resume_from(Some((&s.partials[k].url, s.partials[k].intake.len(), true)), u) != 0).then(|| s.partials.swap_remove(k))
        }),
        Origin::Fleet(_) => None,
    };
    let from = parked.as_ref().map_or(0, |p| p.intake.len());
    let st = core::cell::RefCell::new(match parked {
        Some(p) => {
            // The tail is what one piece held when it was kept: never longer than a piece.
            piece[..p.tail.len()].copy_from_slice(&p.tail);
            Take { fill: p.tail.len(), written: p.written, intake: p.intake, looked: false, told: 0 }
        }
        None => Take { intake: Intake::new(), fill: 0, written: 0, looked: false, told: 0 },
    });
    if from != 0 {
        stage(i, STAGE_FETCHING, from, total);
    }
    let length = core::cell::Cell::new(total);
    // Whether this host said it answers byte ranges for a body by its length: only then is a download that breaks kept.
    let ranges = core::cell::Cell::new(false);
    // Native code is taken only by a restore on a development build (`RESTORE_NATIVE`); anywhere else the kernel's check refuses it. Its first bytes say so (`Intake::code_kind`), so the fetch stops there rather than bringing a capsule of 50 to 90 MB in whole to drop it (the Pro, 2026-12-06, a production build restoring Photon, Mahere, Lumis and basecalc: every one downloaded whole, in turn, before any puck's turn came).
    // A kist the ferros key signed as its developer (Kuaha) needs no warrant: its own signature is the ferros key's, which the kernel's gate verifies.
    let native_ok = restore && RESTORE_NATIVE || warrant.is_some() || *developer == ferros_kist::native::FERROS_KEY;
    let body = |mut bytes: &[u8]| {
        let mut t = st.borrow_mut();
        let t = &mut *t;
        // The capsule's first byte from here: an earlier download of it kept from another URL is done with, as the vault starts the capsule over at a piece written at 0.
        if t.intake.is_empty() {
            with(|s| s.partials.retain(|p| p.capsule != *expect));
        }
        t.intake.update(bytes).map_err(|_| "not a signed capsule")?;
        if !native_ok && !t.looked {
            if let Some(k) = t.intake.code_kind() {
                t.looked = true;
                if k == ferros_kist::native::Kind::Native {
                    return Err("native code");
                }
            }
        }
        // WHY: the directory's size, when it gave one, is the most that is taken.
        if size.is_some_and(|s| t.intake.len() > s) {
            return Err("longer than the directory's size");
        }
        while !bytes.is_empty() {
            // A full piece goes out only once more bytes come, so the last piece is never empty and is held back for the commit.
            if t.fill == PIECE {
                if !ferros_sys::store_set_addr_at(capsules, expect, t.written, piece, true) {
                    return Err("the vault did not take a piece");
                }
                t.written += PIECE;
                t.fill = 0;
            }
            // WHY: what fits the piece now.
            let n = (PIECE - t.fill).min(bytes.len());
            piece[t.fill..t.fill + n].copy_from_slice(&bytes[..n]);
            t.fill += n;
            bytes = &bytes[n..];
        }
        // The page's bar moves at each mebibyte.
        if t.intake.len() >> 20 != t.told >> 20 {
            t.told = t.intake.len();
            stage(i, STAGE_FETCHING, t.told, length.get());
        }
        Ok(())
    };
    let r = match origin {
        Origin::Fleet(first) => fleet_get(grants, expect, size, first, &length, body),
        Origin::Url(url) => net::get_from(
            cap(grants, S_UDP),
            url,
            from,
            |resp| {
                ranges.set(resp.ranges && matches!(resp.body, Some(Body::Length(_))));
                // The rest was asked and the host sent the whole (a 200): the capsule starts over at its first byte, as the vault does at a piece written at 0.
                if resp.starts_at() != from {
                    *st.borrow_mut() = Take { intake: Intake::new(), fill: 0, written: 0, looked: false, told: 0 };
                }
                match (resp.whole(), size) {
                    (Some(n), Some(s)) if n != s => Err("its length is not the directory's"),
                    (Some(n), None) => {
                        length.set(n);
                        Ok(())
                    }
                    _ => Ok(()),
                }
            },
            body,
        ),
    };
    let Take { intake, fill, written, .. } = st.into_inner();
    let failed = |why: u8| {
        drop_capsule(grants, expect);
        Err(why)
    };
    // What came is kept for the next fetch of this URL when the connection broke under a host that answers ranges (ferros_kist::fetch `broke_in_transit`), and when a fetch that was to go on never reached the host: the bytes are sound as far as they go, and the whole is checked at its end as ever. Nothing is dropped from the vault then: its writer holds the pieces for the rest.
    let kept = match (&r, origin) {
        (Err(net::Fail::Broken(why)), Origin::Url(_)) => ferros_kist::fetch::broke_in_transit(why) && ranges.get() && !intake.is_empty(),
        (Err(net::Fail::Network), Origin::Url(_)) => from != 0,
        _ => false,
    };
    if let (true, Origin::Url(u)) = (kept, origin) {
        let why = if matches!(r, Err(net::Fail::Network)) { WHY_NETWORK } else { WHY_BROKEN };
        keep(&alloc::format!("kists: capsule G#{:02X}{:02X}{:02X}{:02X}: its download stopped at A#{} bytes of A#{}; kept, the rest asked by range when it is fetched again", expect[0], expect[1], expect[2], expect[3], intake.len(), length.get()));
        with(|s| s.partials.push(Partial { capsule: *expect, url: String::from(u), tail: piece[..fill].to_vec(), intake, written }));
        return Err(why);
    }
    match r {
        Ok(()) => {}
        Err(net::Fail::Network) => return failed(WHY_NETWORK),
        Err(net::Fail::Missing(_)) => return failed(WHY_MISSING),
        Err(net::Fail::Broken("not a signed capsule")) => return failed(WHY_EGGS),
        // Native code where it is not taken: a production build stows masked kists only (`WHY_NATIVE_HERE`), a development build never from the directory (`WHY_NATIVE`), as the kernel's check would answer.
        Err(net::Fail::Broken("native code")) => {
            keep(&alloc::format!("kists: capsule G#{:02X}{:02X}{:02X}{:02X} is native code: refused at its first A#{} bytes, not fetched whole", expect[0], expect[1], expect[2], expect[3], intake.len()));
            return failed(if DEV { WHY_NATIVE } else { WHY_NATIVE_HERE });
        }
        Err(net::Fail::Broken("the vault did not take a piece")) => return failed(WHY_VAULT),
        Err(net::Fail::Broken("its length is not the directory's" | "longer than the directory's size")) => return failed(WHY_SIZE),
        Err(net::Fail::Broken(_)) => return failed(WHY_BROKEN),
    }
    // 1: its signature, before its last piece commits it.
    stage(i, STAGE_SIGNATURE, intake.len(), intake.len());
    let len = intake.len();
    let Ok(taken) = intake.finish() else { return failed(WHY_EGGS) };
    if taken.address != *expect {
        return failed(WHY_NOT_NAMED);
    }
    if size.is_some_and(|s| s != len) {
        return failed(WHY_SIZE);
    }
    match ferros_kist::identity(&taken.first) {
        Ok((d, o)) if d == *developer && o == *option => {}
        _ => return failed(WHY_NOT_KIST),
    }
    // Its channel (docs/KISTS.md "The development channel"): one this build does not know is no kist it takes, from any source, so every caller reads it back from `taken` knowing it reads.
    if ferros_kist::channel_of(&taken.first).is_err() {
        return failed(WHY_NOT_KIST);
    }
    // The capsule's own signed word against its developer's entry (docs/KIST-DISTRIBUTION.md 1.0): developer, option, name, version, channel and the bundle it carries.
    if let Some(e) = entry {
        if let Err(w) = ferros_kist::entry::agrees(e, &taken.first) {
            say(alloc::format!("kists: refused against its entry: {w}\n").as_bytes());
            return failed(WHY_ENTRY);
        }
    }
    let fetched = now();
    // The kind on the deck, now its declaration is read.
    set_puck(i, developer, option, ferros_kist::want_codes(&taken.first).is_ok_and(|w| w.contains(&ferros_kist::PUCK)));
    // Every egg against the bundle the capsule carries, its Ed25519 key the kist's developer, and that bundle the one the person pinned for this developer if they pinned one (trust on first stow; Photon's release key against fgtw's pinned bundle).
    let Some(list) = ferros_kist::store::read(cap(grants, S_KISTS)) else { return failed(WHY_NOBODY) };
    let admitted = match ferros_kist::capsule::admit(&taken.first, &taken.head.signer, &taken.head.eggs, &taken.file_hash, &list) {
        Ok(a) => a,
        Err(r) => return failed(refused(i, &r)),
    };
    if fill == 0 || !ferros_sys::store_set_addr_at(capsules, expect, written, &piece[..fill], false) {
        return failed(WHY_VAULT);
    }
    // 2 and 3: the kernel reads it back, checks its code and seals it (SANDBOX.md: once, at stow).
    stage(i, STAGE_CODE, 0, len);
    let native = match kernel_check(grants, i, expect, len, native_ok, warrant) {
        Ok(n) => n,
        Err(why) => return failed(why),
    };
    let f = freq();
    keep(&alloc::format!("kists: {} A#{len} bytes: fetched in A#{} ms, checked{} in A#{} ms", ferros_kist::declaration(&taken.first).map(|d| d.name).unwrap_or_default(), (fetched - began) * 1000 / f, if native { " (native code, taken unchecked: a restore on a development build)" } else if warrant.is_some() { " and sealed (a native kist, its developer's signature and the ferros key's warrant)" } else { " and sealed" }, (now() - fetched) * 1000 / f));
    Ok((taken, admitted))
}

/// The kernel's check and seal of a stored capsule, each stage it tells shown: its reading of the capsule is the code stage's bar, then the checker, then the seal. With `native_ok` (an offer, or a restore under `RESTORE_NATIVE`: ferros_sys `stow_check`), native code on a development build is taken unchecked: Ok(true); a production build refuses it (`WHY_NATIVE_HERE`). Ok(false): checked and sealed.
/// With `warrant` (the ferros key's for a native kist, `warrant_by_hash`), the kernel reads native code whole, checks the warrant again against the capsule's BLAKE3, gates its developer's signature and seals it, in either build: Ok(false).
fn kernel_check(grants: u64, i: usize, capsule: &[u8; 32], len: u64, native_ok: bool, warrant: Option<&[u8]>) -> Result<bool, u8> {
    use ferros_sys::stow as k;
    KERNEL_WORD.store(u64::MAX, Ordering::Release);
    let asked = match warrant {
        Some(w) => {
            let mut req = alloc::vec![0u8; 72 + w.len()];
            req[72..].copy_from_slice(w);
            ferros_sys::stow_warranted(grants, S_STOW, capsule, &mut req, &KERNEL_WORD)
        }
        None if native_ok => ferros_sys::stow_check(grants, S_STOW, capsule, &KERNEL_WORD),
        None => ferros_sys::stow_kist(grants, S_STOW, capsule, &KERNEL_WORD),
    };
    if asked != 0 {
        return Err(WHY_ROOM);
    }
    let mut last = u64::MAX;
    loop {
        let w = KERNEL_WORD.load(Ordering::Acquire);
        if w != last {
            last = w;
            let (st, v) = k::split(w);
            match st {
                k::READING => stage(i, STAGE_CODE, v, len),
                k::CHECKING => stage(i, STAGE_CODE, len, len),
                k::SEALING => stage(i, STAGE_SEALING, len, len),
                k::DONE => return Ok(v == k::NATIVE),
                k::REFUSED => {
                    return Err(match v {
                        k::WHY_NATIVE if native_ok => WHY_NATIVE_HERE,
                        k::WHY_NATIVE => WHY_NATIVE,
                        k::WHY_CHECKER | k::WHY_MODES => WHY_CHECKER,
                        k::WHY_SIGNATURE | k::WHY_SECTIONS => WHY_EGGS,
                        k::WHY_NOT_NAMED => WHY_NOT_NAMED,
                        k::WHY_SECRET => WHY_SEAL,
                        k::WHY_KEPT | k::WHY_READ => WHY_VAULT,
                        _ => self::WHY_ROOM,
                    })
                }
                // u64::MAX: not told yet.
                _ => {}
            }
        }
        ferros_sys::wait_world(&KERNEL_WORD, w, 0);
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    ferros_sys::panic_report(env!("CARGO_BIN_NAME"), info)
}

// The entry and its image header (ferros_sys::entry!: the kernel sizes the arc from the image and its .bss).
ferros_sys::entry!(payload_main, grows HEAP_CEILING);
