//! fgtw on ferros: the OS's identity service, part of attest, never an app (owner, 2026-11-04: "Photon is just an app. on non ferros it just happens to have the FGTW bits in it too. Just like Mahere, or Lumis"). Elsewhere these FGTW bits ship inside the Photon app; on ferros they are the system's, and Photon the app is something a person stows like any other. It looks the attesting identity up (its fleet's devices nearby first, fgtw.org last), mints a genesis when there is none, joins this device to the identity's fleet and stands as one of its devices, and leaves the fleet on request. It reads no photons: messages are the Photon app's.
//!
//! The fleet over the LAN (photon docs/pairing-v2.md "The ceremony over the mesh"; STATUS.md "Enrollment / pairing"): an EL0 process on the `ip` process's UDP, it beacons as the stock app does (`pt_disc` to the app's multicast groups on 4384), hears the owner's other devices beaconing under the same handle, hands the nearest sponsor its binding request as a `bind_req` over Photon Transport, takes the chain (`fleet_resp`) and the fan-out (`fanout_resp`) the sponsor pushes back, folds the chain against its own roots and opens the fan-out with its own ira, and from then on answers pings as a fleet member. Everything it speaks is photon_core (pt, join, wire), pinned byte for byte against the app by tools/photon-interop.
//!
//! Identity: the device key is rooted in the kernel's ira (`ira_key("fgtw device")` → `join::DeviceKeys::derive`; "photon device" until 2026-11-04, changed when no fleet held this device), the same after a factory reset; the identity roots (`identity_seed`, `handle_proof`) come from the attest screen (op 4, in RAM) or are pushed into the vault scope `fgtw.` by the dev box (tools/photon-interop `roots` + `ferros-bridge store put`) - the handle itself never reaches the device. Once bound, the chain (`fgtw.chain`) and the fleet key (`fgtw.fleet_key`) live in the same scope. A departure under way is kept there too (`fgtw.depart`, whatever unlock-at-boot says: it holds no root) until it completes, so a restart resumes it. The 23 pairing words are printed on the console for the sponsor's human to type; the sponsor's screen also shows this device as a nearby candidate it can tap.
//!
//! Started by init once a person has attested (payloads/init), or from the bridge: ferros-bridge spawn fgtw.bin [hex: fam, address 16, port BE — a sponsor to hand the binding request (and a departure request) to directly, for a network whose access point does not pass multicast between its wireless clients; the vault key `fgtw.sponsor` holds the same sponsor for the boot-started service, as a VSF document (ferros_kept::sponsor: `ferros-bridge sponsor <address> <port> <out.vsf>`, then `ferros-bridge store put fgtw.sponsor @<out.vsf>`)] --name fgtw --use udp --store fgtw --ira --serve fgtw --entropy --use nfc --use bt --unlock --store map --store kists. The `fgtw` endpoint (the attest screen's): every op replies [state][fleet devices heard][words], the state as `V_*` below (0 no roots, 1 joining, 2 bound without the key, 3 member, 4 looking, 5 fresh, 6 wrong fleet, 7 grey, 8 leaving, 10 selected, 11 joining but not yet confirmed by this device's person) and the words the 23 pairing words while joining once confirmed (none before, none while leaving); op 1 the state alone, op 2 `[2][seed]` mint, the handle typed again (a result byte first: 6 when it is not the one handed over), op 3 roots replaced on disk, op 4 `[4][seed][proof]` roots in RAM, op 5 `[5][intent]` leave the fleet (a result byte first; intent 1 to a new owner, 2 to the desk; the departure runs on fgtw's shared machine, depart.rs), op 33 `[33][0][seed][proof]` remove this device (the handle typed on the attest screen to approve it, ahau_core::approve::REMOVE_DEVICE: the fleet told by the departure request, then every domain of the person's erased and the power off; `[33][1]` its dry run, remove.rs), op 32 `[32][1]` the join confirmed on this device (nothing of a join is sent before it: no binding request to the fleet or fgtw.org, no tap secret, no BLE or LAN beacon; owner 2026-11-22), `[32][0]` withdrawn, `[32][2]` the words asked for (fgtw.org's registry is the last rung: it gets the request then, or once no fleet device is heard on this network after the mint, `registry_step`). Grant slots: 0 console, 1 udp (use), 2 store fgtw, 3 ira, 4 serve fgtw, 5 entropy, 6 nfc (use), 7 bt (use), 8 the identity unlock right (bind when the fleet binds this device, release when a departure completes), 9 the vault scope `map.` and 10 the vault scope `kists.` (the person's identity space: their deck and their kists, joined to their fleet's, space.rs): while unbound, each binding request's tap secret is served on the NFC tag and its beacon id advertised over BLE (`radios`). Runs on its own 128 KiB thread stack (Falcon's degree-512 signing key is about 60 KiB by value) over a 160 KiB heap in `.data`.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec::Vec;
use core::cell::UnsafeCell;
use ferros_sys::{cap, now, svc, ERR};
use fgtw::pq::FleetSigner;
use photon_core::join::{self, DeviceKeys, Inbound};
use photon_core::pt::{self, Addr, Event, Pt};
use photon_core::wire::{self, Frame};

mod add;
mod addview;
/// This device's addresses published to fgtw.org's phonebook (docs/FLEET-SESSION.md "What ferros lacks", item 0).
mod announce;
/// The fleet's capsule source's bookkeeping (ops 38, 39, 40; `capsule_want`).
mod capsule;
mod depart;
/// The facets (docs/FACETS.md): be you and the people on the `facets` endpoint, and the person's people added and listed.
mod facets;
mod kept;
mod remove;
mod route;
/// The Security page's acts carried out here (fgtw::security): shred (op 33 [2]), revoke and reinstate (approved on the attest screen, taken from the kernel), and the page's line (op 41).
mod security;
/// Where a service answers, kept and handed to the process that asks (op 49; docs/SERVICES.md).
mod service;
/// The fleet session's far end (docs/FLEET-SESSION.md "The first slice").
mod session;
mod space;

/// The heap and the work thread's stack, in .bss: the entry's header (`ferrosRT`, ferros_rt's) tells the kernel how much zeroed memory follows the code, so the arc holds them (payload.ld). Was 160 KiB in .data to fit a 1 MiB arc: a re-minted binding request (an SLH-DSA signature, 7856 B) then found no free run once the client had run a while, and the client panicked (2026-10-28).
/// 8 MiB since 2026-11-17: at 2 MiB the Pro's service ended on "memory allocation of 67075 bytes failed" (b916) as the desktop's Photon, reloaded, began its sibling ceremony with this device's member key (baf3dec7 is a fleet member, so every Photon of the fleet takes it for a sibling until the alias cutover, PHOTON.md M4): its 573806-byte ClutchOffer arrives as a transfer this service takes in whole (photon_core pt, MAX_TRANSFER 4 MiB), beside the held chain (about 207 KB) and the bindings. A transfer as large as MAX_TRANSFER now fits beside the rest.
/// The heap's ceiling in the image header: what the device holds (ferros_sys::HEAP_DEVICE, docs/NO-CEILINGS.md step 3; the kernel takes the least of it and its pool), refused only when the device is out. Addresses only: the kernel maps the start at spawn and the rest as the heap grows (SYS_ARC, ferros_heap::ArcHeap). Until docs/NO-CEILINGS.md step 1 the heap was a static array of 8 MiB, held whole from spawn to end.
const HEAP_CEILING: usize = ferros_sys::HEAP_DEVICE;
/// The most one peer's transfer may ask of this heap, and the most all of them in flight may hold together (`Pt::bound_inbound`).
const IN_MOST: usize = 1 << 21;
/// The largest piece of a capsule the stower hands back in one op 40 (payloads/kists `FLEET_PIECE`, the same): the serve loop's request buffer holds it and its header. A longer one is taken short, and the asker asks the rest from where it ends.
const CAPSULE_PIECE: usize = 1 << 16;
/// WHY 4 MiB: half the 8 MiB static heap this was until docs/NO-CEILINGS.md step 1, kept as it was; the heap grows now, and this becomes a share of the device's free memory with the kernel's ARC_FREE (NO-CEILINGS.md, section 4, row N5).
const IN_BUDGET: usize = 1 << 22;
/// The work thread's stack. 128 KiB was not enough: minting the binding request (Falcon-512 and SLH-DSA-128s signatures) ran past its base. In .data that landed on the unused top of the heap; in .bss it landed on the allocator's lock byte, which then never cleared (2026-10-28: the client spun in `LockedHeap::alloc`). The stack is painted at start, and each minting logs how deep it went (`stack_used`).
const STACK_BYTES: usize = 1 << 20;
/// What an untouched stack byte holds.
const STACK_PAINT: u8 = 0xA5;

/// How much of the work thread's stack has been written: from the base, the first byte that is no longer the paint.
fn stack_used() -> usize {
    let s = unsafe { &*STACK.0.get() };
    STACK_BYTES - s.iter().position(|&b| b != STACK_PAINT).unwrap_or(STACK_BYTES)
}

#[repr(C, align(16))]
struct Region<const N: usize>(UnsafeCell<[u8; N]>);
unsafe impl<const N: usize> Sync for Region<N> {}
/// Both zero-initialised, so in `.bss`: the kernel zeroes the tail the header names.
static STACK: Region<STACK_BYTES> = Region(UnsafeCell::new([0; STACK_BYTES]));
/// The network watcher's stack (`net_watch`): it only calls and stores, nothing allocated.
static WATCH_STACK: Region<{ 1 << 14 }> = Region(UnsafeCell::new([0; 1 << 14]));

use core::sync::atomic::{AtomicU64, Ordering};

/// The loop's doorbell for the network (`net_watch`): counted up at each answer of ip's WATCH, the idle wait on it (owner, 2026-11-10: "No polling!"). Until 2026-11-13 the loop asked ip RECV on both ports and INFO every 20 ms, 150 calls a second at rest.
static NET_BELL: AtomicU64 = AtomicU64::new(0);
/// The ports with news since the loop last looked: bit 0 `join::PORT`, bit 1 `join::BEACON_PORT` (the loop takes them with a swap).
static NET_PORTS: AtomicU64 = AtomicU64::new(0);
/// INFO's flags byte as the watch last said it, with bit 8 set once said; `NO_WATCH` while ip answers no WATCH (an ip from before op 11), and the loop asks every pass as before.
static NET_FLAGS: AtomicU64 = AtomicU64::new(0);
/// The counter when fgtw.org's transport last took a request to post (`SeedHttp::post`): a signed request's signature ends there, so the push's signature is timed apart from its exchange (`space_seed`).
static SEED_POSTED: AtomicU64 = AtomicU64::new(0);
/// Counter ticks this pass's `space_step` spent signing its push to fgtw.org (`space_seed`), for the pass's line (`Lap`): zeroed before the step, read after it.
static PUSH_SIGN_TICKS: AtomicU64 = AtomicU64::new(0);
const NO_WATCH: u64 = u64::MAX;
/// The watch's id at ip (op 11; op 12 KICK would name it): "fgtw" in ASCII, one watcher in this process.
const WATCH_ID: [u8; 4] = *b"fgtw";

/// The network watcher thread: one WATCH held at ip on both ports and the flags, answered when a datagram comes for either or the flags change (a route, the call, the person), never on a clock; the news into `NET_PORTS` and `NET_FLAGS`, the loop rung on `NET_BELL`. The datagram it was told of goes back as seen, so a datagram the loop has not read yet never answers again.
extern "C" fn net_watch(grants: u64) -> ! {
    let ports = [join::PORT, join::BEACON_PORT];
    // 0xFF: no flags seen yet, so the first watch is answered at once with them.
    let (mut flags, mut seen) = (0xFFu8, 0u32);
    let mut req = [0u8; 23];
    let mut r = [0u8; 64];
    loop {
        req[0] = 11;
        // Level mode on the first watch (no flags seen yet): every datagram waiting counts, the seen number meaning nothing yet.
        req[1] = (flags == 0xFF) as u8;
        req[2] = flags;
        req[3..7].copy_from_slice(&WATCH_ID);
        req[7..11].copy_from_slice(&seen.to_be_bytes());
        // Deadline 0: none; the loop keeps its own timers.
        req[19..21].copy_from_slice(&ports[0].to_be_bytes());
        req[21..23].copy_from_slice(&ports[1].to_be_bytes());
        let n = ferros_sys::call(cap(grants, S_UDP), &req, &mut r);
        // An answer is 6 bytes and two for each port named. Anything else is an ip without WATCH (its [3]) or one going away: the loop asks every pass as before, and the watch is tried again 4 s on (WHY a timer: only a restarted ip can answer it, and nothing rings for that).
        if n == ERR || n < 6 {
            NET_FLAGS.store(NO_WATCH, Ordering::Release);
            NET_BELL.fetch_add(1, Ordering::AcqRel);
            ferros_sys::wake(&NET_BELL, 1);
            flags = 0xFF;
            ferros_sys::sleep_until(now() + 4 * ferros_sys::freq());
            continue;
        }
        flags = r[0];
        seen = u32::from_be_bytes([r[1], r[2], r[3], r[4]]);
        // WHY the min: the count is ip's word; only the ports the reply holds are read.
        let k = (r[5] as usize).min((n as usize - 6) >> 1).min(ports.len());
        let mut news = 0u64;
        for i in 0..k {
            let p = u16::from_be_bytes([r[6 + 2 * i], r[7 + 2 * i]]);
            news |= (p == ports[0]) as u64 | ((p == ports[1]) as u64) << 1;
        }
        NET_PORTS.fetch_or(news, Ordering::AcqRel);
        NET_FLAGS.store(1 << 8 | flags as u64, Ordering::Release);
        NET_BELL.fetch_add(1, Ordering::AcqRel);
        ferros_sys::wake(&NET_BELL, 1);
    }
}

/// The identity's lock bell (kernel SYS_BELL `BELL_IDENTITY`, 2026-11-17): the kernel writes its lock epoch here and wakes `id_watch` whenever it moves (the identity locked: the lock op, an unlock that locks what was open first, a release).
/// The loop compares it with the epoch the roots in hand were taken at (`Client::lock_epoch`) and wipes what it holds of the identity when they differ (`locked_out`).
/// Owner, 2026-11-17: "once we lock it there's ZERO way someone can get into those keys".
static ID_BELL: AtomicU64 = AtomicU64::new(0);
/// `id_watch`'s stack: it only waits and rings, nothing allocated.
static ID_STACK: Region<{ 1 << 14 }> = Region(UnsafeCell::new([0; 1 << 14]));

/// The identity's lock watcher: asleep on `ID_BELL` until the kernel moves it, then rings the loop (`NET_BELL`), which does the wipe on its own thread.
/// A doorbell, never a poll.
extern "C" fn id_watch(_: u64) -> ! {
    loop {
        let e = ID_BELL.load(Ordering::Acquire);
        ferros_sys::wait_world(&ID_BELL, e, 0);
        NET_BELL.fetch_add(1, Ordering::AcqRel);
        ferros_sys::wake(&NET_BELL, 1);
    }
}

/// Bytes of the identity's (its roots, the fleet key, the person key) overwritten in a way the compiler keeps, then a compiler fence so nothing after moves before them: ahau's `roots_thread` wipe.
/// The kernel also cleans the lines to DRAM (keys.rs `wipe_to_dram`); EL0 cannot, so these zeros may sit in a dirty cache line for a while (docs/KEY_REGISTERS.md "The identity's keys in the kernel alone").
pub(crate) fn wipe(b: &mut [u8]) {
    for x in b.iter_mut() {
        unsafe { core::ptr::write_volatile(x, 0) };
    }
    core::sync::atomic::compiler_fence(Ordering::SeqCst);
}

/// A key held as an option: its bytes overwritten where they lie, then None.
pub(crate) fn wipe_key(k: &mut Option<[u8; 32]>) {
    if let Some(b) = k.as_mut() {
        wipe(b);
    }
    *k = None;
}

/// A value that holds the roots by value (the add and departure machines keep the identity seed and the handle proof in themselves, fgtw::flow): dropped where it lies, its bytes overwritten, then None.
/// Setting the option to None or replacing it moves or drops the value and leaves its bytes in place.
pub(crate) fn wipe_slot<T>(slot: &mut Option<T>) {
    let p = slot as *mut Option<T>;
    // SAFETY: the value is dropped in place once, its bytes then overwritten and a None written over them without reading or dropping them; nothing reads the slot in between (`&mut` holds it).
    unsafe {
        core::ptr::drop_in_place(p);
        let b = p as *mut u8;
        for k in 0..core::mem::size_of::<Option<T>>() {
            core::ptr::write_volatile(b.add(k), 0);
        }
        core::ptr::write(p, None);
    }
    core::sync::atomic::compiler_fence(Ordering::SeqCst);
}

ferros_sys::entry!(fgtw_main, grows HEAP_CEILING);

unsafe extern "C" {
    /// The end of .bss (payload.ld): the heap starts there, in the zeroed tail the kernel maps after it.
    static __bss_end: u8;
}

#[global_allocator]
static ALLOC: Heap = Heap(ferros_heap::ArcHeap::new(ferros_heap::Kernel));

/// The heap, saying what it held when an allocation fails: the panic's message (which the kernel keeps in the flash log's deaths) carries the bytes in use, the peak, the free bytes, how many free blocks they lie in and the largest of them, so a failure tells a heap too small from one too fragmented (2026-11-22, the Pro b1136: "memory allocation of 573806 bytes failed", and nothing else to go on).
struct Heap(ferros_heap::ArcHeap<ferros_heap::Kernel>);

unsafe impl core::alloc::GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: core::alloc::Layout) -> *mut u8 {
        let p = unsafe { self.0.alloc(layout) };
        if p.is_null() {
            heap_failed(layout.size());
        }
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: core::alloc::Layout) {
        unsafe { self.0.dealloc(ptr, layout) }
    }
}

/// An allocation of `size` bytes failed: a panic that says the heap's state (nothing allocated to say it; the payloads panic without unwinding, so no allocator unwinds). The allocator's lock is free again once its `alloc` returned; `try_lock` all the same, so a failure inside it says zeros rather than spin.
#[inline(never)]
fn heap_failed(size: usize) -> ! {
    use core::sync::atomic::Ordering::Relaxed;
    let (free, blocks, largest) = ALLOC.0.try_stats().unwrap_or((0, 0, 0));
    let (held, (grows, refused)) = (ALLOC.0.held(), ALLOC.0.grow_counts());
    panic!("memory allocation of A#{size} bytes failed; the heap holds A#{held} after A#{grows} grows, A#{refused} refused: in use A#{}, peak A#{}, free A#{free} in A#{blocks} blocks, the largest A#{largest}", ferros_heap::IN_USE.load(Relaxed), ferros_heap::PEAK.load(Relaxed));
}

const S_UDP: u64 = 1;
const S_STORE: u64 = 2;
const S_IRA: u64 = 3;
const S_SERVE: u64 = 4;
/// Grant slot 5: entropy (the kernel's KOHI stream), for fgtw's fleet-key minting (fgtw::set_entropy).
const S_ENTROPY: u64 = 5;
/// Grant slots 6 and 7: the NFC and Bluetooth drivers (docs/NFC.md, docs/BT.md), the joiner's two proximity carriers (pairing-v2 "Transports"): the tap serves the request's secret S, the beacon advertises its id.
const S_NFC: u64 = 6;
const S_BT: u64 = 7;
/// Grant slot 8: the identity unlock right (AUTH.md): the device is bound to the identity when its fleet binds this device, and released when a departure completes.
const S_UNLOCK: u64 = 8;
/// Grant slot 11: use display (ferros_shell; docs/FLEET-SESSION.md "The screen"). One call is made with it: the display's op 94, the screen for a verified fleet session (session.rs).
const S_DISPLAY: u64 = 11;

struct Log {
    grants: u64,
    buf: Vec<u8>,
}

/// One pass of the loop timed step by step (2026-11-17, the Pro: a kist's first wait for be you, facets op 2, was answered 5 to 6 s after it came, held behind the pass's other work): the counter at each named step's end, said on the console when the whole pass took longer than an eighth of a second, so the step that holds it is named.
struct Lap {
    t0: u64,
    marks: [(&'static [u8], u64); 1 << 5],
    n: usize,
}

impl Lap {
    fn new() -> Self {
        Self { t0: now(), marks: [(b"", 0); 1 << 5], n: 0 }
    }

    /// The step `name` ended now.
    fn mark(&mut self, name: &'static [u8]) {
        self.marks[self.n] = (name, now());
        self.n += 1;
    }

    /// The step `name` ended `ticks` before now: what follows it to the next mark is a part of the same step timed on its own (the push's signature inside `space_step`), said after it altho it ran within it.
    fn mark_before(&mut self, name: &'static [u8], ticks: u64) {
        self.marks[self.n] = (name, now() - ticks);
        self.n += 1;
    }

    /// The pass's steps in ms, each with its time, when the pass took longer than 2^-3 s.
    fn said(&self, log: &mut Log) {
        let f = ferros_sys::freq();
        let end = now();
        if end - self.t0 <= f >> 3 {
            return;
        }
        log.put(b"fgtw: a long pass, A#");
        log.dec((end - self.t0) * 1000 / f);
        log.put(b" ms:");
        let mut prev = self.t0;
        for &(name, t) in &self.marks[..self.n] {
            // Only the steps that took a millisecond or more: the rest are noise in the line.
            if (t - prev) * 1000 / f >= 1 {
                log.put(b" ");
                log.put(name);
                log.put(b" A#");
                log.dec((t - prev) * 1000 / f);
            }
            prev = t;
        }
        log.line();
    }
}

impl Log {
    fn put(&mut self, s: &[u8]) {
        self.buf.extend_from_slice(s);
    }
    fn dec(&mut self, mut v: u64) {
        let mut b = [0u8; 20];
        let mut i = b.len();
        loop {
            i -= 1;
            b[i] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        let d = b;
        self.put(&d[i..]);
    }
    /// A key's first four bytes in hex: the fingerprint the app's logs use (`fp`), never a whole key.
    fn fp(&mut self, k: &[u8]) {
        let h = b"0123456789abcdef";
        for &c in &k[..4] {
            self.put(&[h[(c >> 4) as usize], h[(c & 15) as usize]]);
        }
    }
    fn addr(&mut self, a: &Addr) {
        if a.fam == 4 {
            for k in 0..4 {
                if k > 0 {
                    self.put(b".");
                }
                self.dec(a.ip[k] as u64);
            }
        } else {
            let h = b"0123456789abcdef";
            for g in 0..8 {
                if g > 0 {
                    self.put(b":");
                }
                for k in 0..2 {
                    let b = a.ip[2 * g + k];
                    self.put(&[h[(b >> 4) as usize], h[(b & 15) as usize]]);
                }
            }
        }
        self.put(b":");
        self.dec(a.port as u64);
    }
    fn line(&mut self) {
        self.put(b"\n");
        let mut r = [0u8; 16];
        ferros_sys::call(cap(self.grants, 0), &self.buf, &mut r);
        self.buf.clear();
    }
    /// `line`, kept in the flash log as well (ferros_sys `console_flash`): for the few lines a person must be able to read afterwards.
    fn kept(&mut self) {
        self.put(b"\n");
        ferros_sys::console_flash(self.grants, &self.buf);
        self.buf.clear();
    }
}

/// The `ip` process's UDP endpoint (payloads/ip): 1 SEND [fam][addr 16][dport][sport][payload], 2 RECV [port] → [fam][addr 16][sport][dport][payload], 3 INFO.
struct Udp {
    grants: u64,
    base: u64,
}

impl Udp {
    fn call(&self, req: &[u8], out: &mut [u8]) -> u64 {
        svc(ferros_sys::nr::CALL, cap(self.grants, S_UDP), req.as_ptr() as u64 - self.base, req.len() as u64, out.as_mut_ptr() as u64 - self.base, out.len() as u64)
    }
    fn send(&self, to: &Addr, sport: u16, payload: &[u8]) -> u8 {
        let mut m = Vec::with_capacity(22 + payload.len());
        m.push(1);
        m.push(to.fam);
        m.extend_from_slice(&to.ip);
        m.extend_from_slice(&to.port.to_be_bytes());
        m.extend_from_slice(&sport.to_be_bytes());
        m.extend_from_slice(payload);
        let mut r = [0u8; 16];
        // A first send may only resolve the next hop (status 1): a few tries, a moment apart.
        for _ in 0..8 {
            let n = self.call(&m, &mut r);
            if n == 1 && r[0] != 1 {
                return r[0];
            }
            ferros_sys::sleep_until(now() + ferros_sys::freq() / 500);
        }
        1
    }
    /// One datagram waiting on `port`, as (from, payload).
    fn recv(&self, port: u16, out: &mut [u8]) -> Option<(Addr, usize)> {
        // [2, port, wait 0, deadline 0 (at once), the watcher's id]: the datagrams this process has yet to take, Photon keeping its own copy of each (ip `pins`).
        let mut q = [0u8; 16];
        q[0] = 2;
        q[1..3].copy_from_slice(&port.to_be_bytes());
        q[12..16].copy_from_slice(&WATCH_ID);
        let n = self.call(&q, out);
        if n == 0 || n == ERR || n < 21 {
            return None;
        }
        let n = (n as usize).min(out.len());
        let mut ip = [0u8; 16];
        ip.copy_from_slice(&out[1..17]);
        let from = Addr { fam: out[0], ip, port: u16::from_be_bytes([out[17], out[18]]) };
        out.copy_within(21..n, 0);
        Some((from, n - 21))
    }
    /// Join a multicast group (op 8): the stack reports our membership so a snooping access point forwards the group to us.
    fn join(&self, fam: u8, group: [u8; 16]) {
        let mut m = [0u8; 18];
        m[0] = 8;
        m[1] = fam;
        m[2..].copy_from_slice(&group);
        let mut r = [0u8; 16];
        let _ = self.call(&m, &mut r);
    }
    /// INFO's reply as far as the flags byte (op 3: the addresses traffic of each family leaves with, announce.rs `entries`), or None when the stack did not answer.
    fn info(&self) -> Option<[u8; announce::INFO_BYTES]> {
        let mut out = [0u8; announce::INFO_BYTES];
        let n = self.call(&[3], &mut out);
        (n >= 51 && n != ERR).then_some(out)
    }
    /// INFO's flags byte (bit 0 an IPv4 route, bit 1 an IPv6 one) and whether the stack answered at all.
    fn flags(&self) -> Option<u8> {
        let mut out = [0u8; 64];
        let n = self.call(&[3], &mut out);
        (n >= 51 && n != ERR).then_some(out[50])
    }
    /// `host`'s address from ip's resolver (op 10 RESOLVE, the device's one cache; the call held until the lookup ends, 16 s at most), or None (nobody present, no route or server, no such name, no answer).
    /// Family 0: the family the route will use, in ip's order (IPv6 first on the same link, else the family on WiFi first: owner, 2026-10-29 and 2026-11-27). Until 2026-11-13 this asked for IPv4 alone, and a network that gave no DHCPv4 lease but a working IPv6 left the identity service grey (the 8a: fgtw.org answered httptest over IPv6 while fgtw never saw a network).
    fn resolve(&self, host: &[u8]) -> Option<SeedAddr> {
        let mut q = Vec::with_capacity(3 + host.len());
        q.extend_from_slice(&[10, 0, 1 << 4]);
        q.extend_from_slice(host);
        let mut r = [0u8; 22];
        let n = self.call(&q, &mut r);
        // Status 0, found: the family and the address follow (an empty reply: nobody present).
        if n == ERR || n < 22 || r[0] != 0 || (r[1] != 4 && r[1] != 6) {
            return None;
        }
        let mut ip = [0u8; 16];
        ip.copy_from_slice(&r[2..18]);
        Some(SeedAddr { fam: r[1], ip })
    }

    /// One HTTP POST of `body` to `/` on port 80 of `to` (the `ip` process's client TCP, ops 4-7, either family), as (status, body); None when the connection or the exchange fails, or takes longer than 16 s.
    /// The request goes into the connection's send buffer as soon as it is asked for (ip sends it once the connection opens); each receive is held by ip until data comes or the connection's state changes, a second at most, never a poll (owner, 2026-11-10: "No polling!").
    fn post(&self, to: SeedAddr, host: &[u8], body: &[u8]) -> Option<(u16, Vec<u8>)> {
        let f = ferros_sys::freq();
        let deadline = now() + 16 * f;
        let mut c = [0u8; 20];
        c[0] = 4;
        c[1] = to.fam;
        c[2..18].copy_from_slice(&to.ip);
        c[18..20].copy_from_slice(&80u16.to_be_bytes());
        let mut r = [0u8; 16];
        if self.call(&c, &mut r) != 3 || r[0] != 0 {
            return None;
        }
        // The handle: two bytes (payloads/ip ops 4-7).
        let h = [r[1], r[2]];
        let mut req = Vec::with_capacity(160 + body.len());
        req.extend_from_slice(b"POST / HTTP/1.1\r\nHost: ");
        req.extend_from_slice(host);
        req.extend_from_slice(b"\r\nUser-Agent: ferros\r\nContent-Type: application/octet-stream\r\nConnection: close\r\nContent-Length: ");
        let mut digits = [0u8; 20];
        let mut k = digits.len();
        let mut v = body.len();
        loop {
            k -= 1;
            digits[k] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        req.extend_from_slice(&digits[k..]);
        req.extend_from_slice(b"\r\n\r\n");
        req.extend_from_slice(body);
        let mut sent = 0usize;
        let mut got = Vec::new();
        // One receive's most: 4 KiB on the heap, the state byte ahead of it.
        let most: usize = 1 << 12;
        let mut out = alloc::vec![0u8; 1 + most];
        let mut state = 0u8;
        // The counter before any of the request left and when the answer's first bytes came: the server stamped its answer between the two (`stamp_to_clock`).
        let (asked, mut answered) = (now(), 0u64);
        while now() < deadline {
            if sent < req.len() {
                // A call carries 4096 bytes: the op and handle, and 4093 of the request.
                let n = (req.len() - sent).min((1 << 12) - 3);
                let mut s = Vec::with_capacity(3 + n);
                s.extend_from_slice(&[5, h[0], h[1]]);
                s.extend_from_slice(&req[sent..sent + n]);
                if self.call(&s, &mut r) == 3 && r[0] == 0 {
                    sent += u16::from_be_bytes([r[1], r[2]]) as usize;
                }
            }
            // Held a second at most once the request is all in ip's hands; at once while it is not.
            let wait = if sent < req.len() { 0 } else { 1 };
            let mut q = [6, h[0], h[1], wait, 0, 0, 0, 0];
            q[4..8].copy_from_slice(&(most as u32).to_be_bytes());
            let n = self.call(&q, &mut out);
            if n == 0 || n == ERR {
                break;
            }
            let n = (n as usize).min(out.len());
            state = out[0];
            if n > 1 && answered == 0 {
                answered = now();
            }
            got.extend_from_slice(&out[1..n]);
            if state >= 3 && n == 1 {
                break;
            }
            // The send buffer full (a body larger than its 256 KiB): a millisecond before more of it.
            if n == 1 && wait == 0 {
                ferros_sys::sleep_until(now() + f / 1000);
            }
        }
        let _ = self.call(&[7, h[0], h[1]], &mut r);
        if state != 3 {
            return None;
        }
        // The status line's code, then everything after the blank line (the worker answers with a Content-Length and closes, as asked).
        let end = got.windows(4).position(|w| w == b"\r\n\r\n")?;
        let code = got.get(9..12).and_then(|c| core::str::from_utf8(c).ok()).and_then(|c| c.parse::<u16>().ok())?;
        stamp_to_clock(&got[..end], asked, answered);
        Some((code, got[end + 4..].to_vec()))
    }

    /// Our IPv4 subnet's broadcast address (address | !mask), once bound.
    fn subnet_broadcast(&self) -> Option<[u8; 4]> {
        let mut out = [0u8; 64];
        let n = self.call(&[3], &mut out);
        if n < 51 || n == ERR || out[50] & 1 == 0 {
            return None;
        }
        let mut b = [0u8; 4];
        for k in 0..4 {
            b[k] = out[6 + k] | !out[10 + k];
        }
        Some(b)
    }
}

/// The server's stamp on an answer that came anyway, handed to the clock as the network family's reading (kernel rtc.rs `witness_held`; docs/TIME.md "Witnesses"; owner, 2026-12-08: "an ET stamp from a random cloudflare packet we get", and 2026-12-14: "We get time from cloudflare too, no?"): the answer's `Date` header, which the edge that served it writes in whole seconds.
/// `head` is the answer's header block; `asked` and `answered` the counter before the request left and at the answer's first bytes. The server wrote second S somewhere between the two, so at `answered` the time lies from S to S + 1 s + the exchange's length: the reading is the middle of that, its bound half of it. A slow exchange only widens its own bound.
/// Over plain HTTP the stamp is unsigned, anyone on the path can write it: one family's word, which moves nothing alone.
fn stamp_to_clock(head: &[u8], asked: u64, answered: u64) {
    // WHY: an answer with no bytes before the connection closed has no instant to hang a stamp on.
    if answered == 0 {
        return;
    }
    // The header's name in any case (RFC 9110), its value after the colon and the spaces.
    let Some(value) = head.split(|&c| c == b'\n').find_map(|l| {
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        (l.len() > 5 && l[..5].eq_ignore_ascii_case(b"date:")).then(|| l[5..].trim_ascii())
    }) else {
        return;
    };
    let Some(second) = ferros_tz::eagle_from_http_date(value) else { return };
    let ops = ferros_sys::EAGLE_OSCILLATIONS_PER_SECOND as u128;
    let exchange = (answered - asked) as u128 * ops / ferros_sys::freq() as u128;
    let half = ((ops + exchange) / 2) as u64;
    let _ = ferros_sys::zone::reading(second * ops as i64 + half as i64, half, answered, answered - asked);
}

/// Where this device stands with the identity whose roots it holds (the `fgtw` endpoint's op 1 state byte; pairing-v2's lamp). 0 no roots, 1 joining (the identity has a fleet, this device is not in it yet: RED, words shown), 2 bound waiting for the fleet key, 3 a member with the key, 4 looking the identity up, 5 fresh (fgtw.org holds no chain and no fleet device is heard: it may be minted), 6 wrong fleet (the seed's chain for this handle has another identity's genesis), 7 unreachable (no peer heard and no seed answer: GREY, never a verdict), 8 leaving (a departure request out), 9 owned elsewhere (fgtw.org says this device is in another identity's fleet: no words), 10 selected, 11 joining but not confirmed (`V_CONFIRM`).
const V_NONE: u8 = 0;
const V_JOIN: u8 = 1;
const V_LOOKING: u8 = 4;
const V_FRESH: u8 = 5;
const V_WRONG: u8 = 6;
const V_UNREACHABLE: u8 = 7;
/// Leaving: a departure request is out (op 5) to the fleet's devices, each of which asks its person, Approve or Deny, until one approves and the chain no longer holds this device.
const V_LEAVING: u8 = 8;
/// Owned elsewhere: fgtw.org refused this device's binding request because the device is in another identity's fleet (`device_owned`). No words; only that fleet can let it go.
const V_OWNED: u8 = 9;
/// Selected: a member picked this joining device (the Fleet page's button or an NFC tap) and said so (`bind_select`, owner 2026-11-10: "if you tap, it shouldn't become part of the fleet, it should just get notified it was selected"). Nothing is bound: the attest screen turns green with the selecting device's name (op 1's words), and the join completes when the new chain folds this device in and a fan-out wrap opens, as before. Op 1 only; never a verdict.
const V_SELECTED: u8 = 10;
/// Joining, not confirmed: the identity has a fleet, and the person on this device has not yet pressed the join's confirmation (op 32 [1], `join_confirmed`; owner, 2026-11-22). Nothing of the join has left the device: the attest screen asks "Yes, I really would like to add this device and this is my identity and not a typo", and only then (state 1) is the request out, the device told to be held to the other one. Op 1 only; the verdict under it is still joining.
const V_CONFIRM: u8 = 11;
/// How long after a binding request is minted it waits for a fleet device to be heard on this network before fgtw.org's registry gets it (`registry_step`): 2^22 µs, about 4.2 s, past the 3 s every device beacons at, so a fleet device on this network has been heard by then.
const REGISTRY_WAIT_US: u64 = 1 << 22;

/// One transfer of the vault (the kernel's STORE_MAX): larger values go in pieces.
const STORE_PIECE: usize = 4096;

/// The seed (photon docs/peers-are-fgtw.md: peers first, the seed last). Plain HTTP on port 80, which fgtw.org serves (checked 2026-10-28; Claude memories/fgtw_plain_http_for_ferros.md): every call is one POST of a signed VSF document, and every answer is verified and folded here, so the transport carries no trust.
const SEED_HOST: &[u8] = b"fgtw.org";

/// The seed's address as ip's resolver gave it: the family (4 or 6) and the address (IPv4 in the first four bytes).
#[derive(Clone, Copy)]
struct SeedAddr {
    fam: u8,
    ip: [u8; 16],
}

/// fgtw's transport on ferros: one plain-HTTP POST of a request to fgtw.org through the `ip` process (Udp::post), the address resolved once and again after a failure. fgtw (feature `protocol`) builds every request and reads every answer; this only carries bytes.
struct SeedHttp<'a> {
    udp: &'a Udp,
    ip: core::cell::Cell<Option<SeedAddr>>,
}

impl fgtw::client::FgtwTransport for SeedHttp<'_> {
    fn post(&self, body: Vec<u8>) -> Result<fgtw::client::FgtwResponse, alloc::string::String> {
        SEED_POSTED.store(now(), Ordering::Release);
        let ip = match self.ip.get() {
            Some(ip) => ip,
            None => {
                let ip = self.udp.resolve(SEED_HOST).ok_or_else(|| alloc::string::String::from("fgtw.org does not resolve"))?;
                self.ip.set(Some(ip));
                ip
            }
        };
        match self.udp.post(ip, SEED_HOST, &body) {
            Some((status, body)) => Ok(fgtw::client::FgtwResponse { status, body }),
            None => {
                self.ip.set(None);
                Err("fgtw.org did not answer".into())
            }
        }
    }
}

/// fgtw's entropy (fleet-key minting): the kernel's stream, through this process's entropy grant.
fn kernel_entropy(buf: &mut [u8]) {
    for chunk in buf.chunks_mut(4096) {
        ferros_sys::entropy(cap(unsafe { GRANTS }, S_ENTROPY), chunk);
    }
}

// ferros_sys keeps Eagle time's rate without vsf (`eagle_now`, the documents' stamp): the two must be the one definition.
const _: () = assert!(ferros_sys::EAGLE_OSCILLATIONS_PER_SECOND == vsf::OSCILLATIONS_PER_SECOND);

/// Eagle oscillations now, from the kernel's Eagle base (0 until it has one; the app treats a zero stamp as a frame from a clockless device).
fn eagle() -> i64 {
    ferros_sys::eagle_now()
}

fn now_us() -> u64 {
    now() / (ferros_sys::freq() / 1_000_000).max(1)
}

/// What a read of the published fan-out found for a copy sealed under another fleet key (`fanout_check`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FanCheck {
    /// A newer key wrapped to this device, adopted: the copy is opened again.
    Adopted,
    /// fgtw.org did not answer, or answered with an error of its own: nothing learnt.
    Unreachable,
    /// Read, and nothing to adopt (the published key is the one held, not newer, refused): waits for an event.
    Nothing,
    /// Read, and no wrap opens for this device: locked out or removed. Waits for an event, never a timer.
    NoWrap,
}

struct Sponsor {
    key: [u8; 32],
    addr: Addr,
    /// The request stamp this sponsor was handed last (0 = none yet).
    asked_t: i64,
    heard_us: u64,
    online: bool,
}


struct Client {
    log: Log,
    udp: Udp,
    keys: DeviceKeys,
    me: [u8; 32],
    identity_seed: Option<[u8; 32]>,
    hp: Option<[u8; 32]>,
    bound: bool,
    fleet_key: Option<[u8; 32]>,
    /// The fan-out revision the fleet key in hand came with (a fan-out from a sibling or from fgtw.org, this device's mint, a recovery), 0 unknown: a key kept on disk and loaded at start carries none until a fan-out holding it is seen (`fanout_check`). The floor a new key must pass, so an older fan-out never takes the key back (`key_floor`).
    fleet_rev: u64,
    /// The frame names this service does not handle that it has said already (`on_frame`): the Photon app's frames on the shared port, said once a name.
    unhandled_said: Vec<alloc::string::String>,
    /// The kernel's lock epoch (`ID_BELL`) when the roots in hand were taken (op 4, op 3, the vault at start): once the bell moves past it the identity was locked, and what is held of it goes (`locked_out`).
    lock_epoch: u64,
    /// The fleet's members as the last chain this client adopted folds them (the Fleet page's list, op 6): device keys, this one among them.
    members: Vec<[u8; 32]>,
    /// Remove this device under way (op 33, remove.rs): told the fleet, then the erase and the power off.
    removing: Option<remove::Removing>,
    /// The Security page's last act carried out here, for its line (op 41, security.rs).
    sec: Option<security::Sec>,
    /// Roots were handed in since an approved revoke or reinstatement was last looked for: looked for once, as soon as this device is a bound member holding the fleet key (`security_step`).
    sec_check: bool,
    /// The chain held changed since this device last looked for itself among the locked out (`lockout_step`).
    lock_check: bool,
    /// Whether the chain last looked at had this device locked out, for the roots in hand: None before any chain was looked at with them.
    lock_seen: Option<bool>,
    /// The chain's ops said on the console so far (`note_members`): its whole history the first time this run adopts one, then each op added after.
    chain_seen: usize,
    pt: Pt,
    sponsors: Vec<Sponsor>,
    /// What this round's pings asked with, and the round's before: a pong counts only when it echoes one of them.
    asked: [[u8; 32]; 2],
    /// This device's current binding request and its stamp (re-minted every 210 s while unbound, as the app re-posts).
    request_t: i64,
    request_frame: Vec<u8>,
    /// The person on this device pressed the join's confirmation (op 32 [1]; the attest screen's "Yes, I really would like to add this device and this is my identity and not a typo"; owner, 2026-11-22, after a fleet notification reached his devices before he had confirmed on the new one).
    /// Until it is set nothing of the join leaves this device: no binding request is minted, so none is handed to a fleet device on the network, none is posted to fgtw.org's registry, no tap secret is served on the NFC tag and no beacon id is advertised over BLE; no LAN beacon goes out under the handle; the pairing words are neither said on the console nor in op 1's reply; and a select is not taken. What runs before it is the look-up alone (a signed question to the person's devices, then fgtw.org), which announces nothing: a handle typed alone rings no device. Forgotten with the roots (`forget_identity`), so a handle typed again (the same or another) asks again.
    join_confirmed: bool,
    /// fgtw.org has been asked, for these roots, whether another identity holds this device (`owner_ask`), or the lookup asked it.
    /// A join reached by a fleet device's beacon alone never passed the lookup's question: komodo, 2026-12-16, bound at fgtw.org to one identity, offered to join a second whose devices were on its network.
    owner_asked: bool,
    /// When a join not yet asked about was first seen by the service loop (0: none), for `owner_ask`'s quarter second.
    owner_due_us: u64,
    /// Whether any identity holds this device, as fgtw.org's registry answered before a handle was typed (`holder_ask`): 0 not known, 1 none, 2 one does. The attest screen's first line reads it (op 48).
    holder: u8,
    /// `holder_ask` has been tried since the network last came up.
    holder_asked: bool,
    /// The binding request as minted (`request_frame` is its framed copy), kept for fgtw.org's registry, which is the last rung only (owner's HARD rule, 2026-11-18, restated 2026-11-22: peers first, fgtw.org only when no LAN broadcast is heard and no WAN peer answers). Posted (`registry_step`) when no fleet device has been heard on this network for `REGISTRY_WAIT_US` after the mint (ferros has no WAN peer path yet, so that is the whole test), or at once when the person asked for the words ("Not in range?", op 32 [2]: a fleet device not in range finds the request there by them). `request_posted` is the stamp of the request last posted, 0 none.
    request: Option<fgtw::fleet::BindRequest>,
    request_posted: i64,
    registry_asked: bool,
    registry_due_us: u64,
    /// Whether the tap secret and the beacon are out (`radios`).
    radios_on: bool,
    /// The secret and beacon id last handed out, a handover that missed a driver, and when it was tried (`radios`).
    radios_last: Option<([u8; 32], [u8; 16])>,
    radios_missed: bool,
    radios_at: u64,
    /// A device leaving its fleet, both halves, on fgtw's machine (depart.rs): this device's own request and a fleet device's request waiting for this device's person.
    dep: depart::Departing,
    /// Whether the network has been up, either family (the first address triggers a look-up), and the look-up ticks spent with no network while looking.
    net_up: bool,
    offline_looks: u8,
    last_beacon_us: u64,
    last_ping_us: u64,
    last_words_us: u64,
    /// Unlock at boot (device.unlock_at_boot, ferros_sys::PREF_UNLOCK_AT_BOOT): when on, the seed, proof, chain and fleet key are kept in the vault so the device unlocks without the handle being typed; when off (the default), nothing of the identity touches the disk and it is all derived again from the handle and the ira (owner, 2026-10-28: "sand on the beach with no keys anywhere"). Read at start and whenever roots are set, and followed each pass since 2026-11-18 (`follow_persist`): turned on mid-session (the Security page), the roots in hand are kept at once; until then they were kept only if it was on when they were handed in, while the kernel keeps its own seed at the next unlock that has it on, so the two keeps could part (the Pro, b970: the kernel unlocked at boot and this service had nothing).
    persist: bool,
    /// The last chain adopted, as its bytes (`keep_chain`): kept here as well as on disk, so turning unlock at boot on mid-session keeps it at once with the roots (`follow_persist`). The chain is public; it goes with the identity (`forget_identity`).
    chain_held: Vec<u8>,
    /// Where this device stands with the identity (V_*), and when the seed was last asked.
    verdict: u8,
    last_lookup_us: u64,
    /// When fgtw.org last answered a fetch (`now_us`), 0 never: the Fleet page says how long ago (2026-11-08: offline it said nothing).
    seed_heard_us: u64,
    /// When the seed's chain was last read for this device's Add while joining (`join_check`).
    join_checked_us: u64,
    /// The seed's address, once resolved.
    seed_ip: Option<SeedAddr>,
    /// A sponsor named at spawn (its address; the key is learnt from its frames), handed the request directly.
    given: Option<Addr>,
    given_asked_t: i64,
    /// The chains and fan-outs this device holds (fgtw::held, the rule Photon's held set follows): the seed's copy when it answers, this one when it does not.
    held: core::cell::RefCell<fgtw::held::HeldChains>,
    /// The last answer of `member_held` with what it was asked of: the handle proof, this device's key, and the hash over every op of the chain folded.
    member_memo: core::cell::Cell<Option<([u8; 32], [u8; 32], [u8; 32], bool)>>,
    held_fan: core::cell::RefCell<fgtw::held::HeldFanouts>,
    /// Adding a device, the sponsor's side, on fgtw's machine (add.rs).
    add: add::Sponsoring,
    /// Whether the radios are listening (`sponsor_radios`): the NFC reader while the add machine wants it or a fleet device's departure waits here with its question on the glass (`depart_shown`: a tap of the leaving device approves it), the BLE scan while the add machine wants it.
    listening: (bool, bool),
    /// The Fleet page on the glass showing a departure asked about here (op 8 [2], payloads/map): the NFC reader reads for the leaving device's tap only then (the security review of 2026-11-22: no radio listens unless the person has the page in front of them). False at the start, as the map tells it.
    depart_shown: bool,
    /// Loop passes since the radios were last told to listen: told again every 64 while either listens, so a driver restarted meanwhile listens again (both answer a repeat with nothing changed). And what they last answered, so only a change is said.
    listen_pass: u32,
    listen_said: (u8, u8),
    /// The members of the latest chain for our handle handed to this device before it was bound (a sponsor pushes it ahead of its `bind_select`): what a select's sender is checked against.
    offered: Vec<[u8; 32]>,
    /// A `bind_select` for this device that came before any chain its sender is in (the frames crossed): its sender, checked again when a chain arrives.
    select_waiting: Option<[u8; 32]>,
    /// The member that selected this device, once its select checked out: the green screen until the join completes.
    selected_by: Option<[u8; 32]>,
    /// Words wanted from the person (op 15, the Fleet page): 0 none, 1 a newcomer's pairing words (the last resort when a tap and BLE fail; a departure takes no words since 2026-11-10), 2 a person's handle and 3 the name given them (the People page). The person's own handle is never asked for here since 2026-11-24 (5 to 7 were attest at boot, the Android disclaimer and the removal): what needs it is approved on the attest screen itself (docs/AUTH.md "Approve on the attest screen"). The keyboard's host (the attest screen, ahau) asks for it (op 16), sends what is typed (ops 11, 14), and closes when the words match or the person cancels (op 15 [0]).
    entry: u8,
    /// The person's identity space (space.rs, docs/IDENTITY-SPACE.md): their kists, answers and deck, kept here and synced with their fleet.
    space: space::SpaceSync,
    /// The doorbell (op 21; owner, 2026-11-10: "No polling! ... It should be push or doorbell"): callers waiting for a change (their reply tokens), the change count they are answered with, and what they watch (`watch_state`) when it was last counted.
    watchers: Vec<[u8; 32]>,
    watch_gen: u32,
    watch_seen: Vec<u8>,
    /// When this lookup asked FGTW (the person's devices on this network and the fleet peers known) before fgtw.org (`ask_fgtw`); 0 not yet. The owner, 2026-11-10: "are we consulting the FGTW first or fgtw.org?"
    fgtw_asked_us: u64,
    /// The facets served to kists and the person's people (facets.rs).
    facets: facets::Facets,
    /// The fleet's capsule source (capsule.rs): the stower's asks out to the person's devices, and their asks waiting for the stower here.
    capsules: capsule::Capsules,
    /// The fleet sessions open with this device as their far end (session.rs): dropped at the lock.
    sessions: session::Sessions,
    /// This device's address set at fgtw.org's phonebook (announce.rs, `announce_step`).
    announce: announce::Announce,
    /// The edge `declare_step` last looked at: INFO's flags and how many ops the chain held had.
    declare_seen: Option<(u8, usize)>,
    /// The edge `put_back_step` last asked fgtw.org at: INFO's flags and how many ops the chain held had.
    put_back_tried: Option<(u8, usize)>,
    /// How many ops the chain held had when fgtw.org last answered `put_back_step`: with a chain of its own, or by taking this one.
    put_back_answered: Option<usize>,
}

impl Client {
    fn store_get(&self, key: &[u8], buf: &mut [u8]) -> Option<usize> {
        ferros_sys::store_get(cap(self.log.grants, S_STORE), key, buf)
    }
    /// Every write whole, whatever its size: one transfer takes at most 4096 bytes, and a fleet chain past that was refused and never kept (found 2026-11-07).
    fn store_set(&self, key: &[u8], value: &[u8]) -> bool {
        self.store_set_whole(key, value)
    }
    /// Write a value of any size: in one transfer when it fits, else in pieces the kernel assembles and commits with the last one.
    fn store_set_whole(&self, key: &[u8], value: &[u8]) -> bool {
        let c = cap(self.log.grants, S_STORE);
        if value.len() <= STORE_PIECE {
            return ferros_sys::store_set(c, key, value);
        }
        let mut ok = true;
        for (k, piece) in value.chunks(STORE_PIECE).enumerate() {
            let at = k * STORE_PIECE;
            ok &= ferros_sys::store_set_at(c, key, at, piece, at + piece.len() < value.len());
        }
        ok
    }
    /// Read a value of any size, piece by piece; None when it is absent.
    fn store_get_whole(&self, key: &[u8]) -> Option<Vec<u8>> {
        let c = cap(self.log.grants, S_STORE);
        let mut piece = alloc::vec![0u8; STORE_PIECE];
        let total = ferros_sys::store_get_at(c, key, 0, &mut piece)?;
        let mut v = Vec::with_capacity(total);
        let mut at = 0;
        while at < total {
            // WHY the min: the last piece is shorter than a transfer, and only what the value holds is read into the copy.
            let n = (total - at).min(STORE_PIECE);
            if at > 0 {
                ferros_sys::store_get_at(c, key, at, &mut piece[..n])?;
            }
            v.extend_from_slice(&piece[..n]);
            at += n;
        }
        Some(v)
    }

    /// Read the unlock-at-boot preference (this process's own grants page).
    fn read_persist(&mut self) {
        self.persist = ferros_sys::pref(ferros_sys::PREF_UNLOCK_AT_BOOT) == 1;
    }

    /// Store a value only when unlock-at-boot is on; otherwise make sure it is not on disk.
    fn persist_set(&self, key: &[u8], value: &[u8]) -> bool {
        if self.persist {
            self.store_set(key, value)
        } else {
            let _ = ferros_sys::store_delete(cap(self.log.grants, S_STORE), key);
            true
        }
    }

    /// A 32-byte root kept as its document (ferros_kept::secret: the identity seed `hI`, the handle proof `hP`, the fleet key `kc`), only when unlock-at-boot is on (`persist_set`); the document's bytes wiped once handed to the vault.
    fn persist_secret(&self, kind: ferros_kept::secret::Kind, key: &[u8], value: &[u8; 32]) -> bool {
        let Some(mut doc) = ferros_kept::secret::build(kind, value, ferros_sys::eagle_now()) else { return false };
        let ok = self.persist_set(key, &doc);
        wipe(&mut doc);
        ok
    }

    /// A 32-byte root from its document, None when absent, refused or not that document; the read's buffer wiped after.
    fn get_secret(&self, kind: ferros_kept::secret::Kind, key: &[u8]) -> Option<[u8; 32]> {
        let mut b = [0u8; 1 << 8];
        let n = self.store_get(key, &mut b);
        // WHY: the vault says the value's whole length and copies at most the buffer; a longer one is not a root's document, and reading past the copy would be the buffer's end.
        let v = n.filter(|&n| n <= b.len()).and_then(|n| ferros_kept::secret::parse(kind, &b[..n]));
        wipe(&mut b);
        v
    }

    /// A chain adopted: held here (`chain_held`) and kept on disk when unlock at boot is on.
    fn keep_chain(&mut self, chain: &[u8]) {
        self.chain_held.clear();
        self.chain_held.extend_from_slice(chain);
        self.lock_check = true;
        self.persist_set(b"chain", chain);
    }

    /// Unlock at boot as the kernel has it now, followed (`ferros_kept::secret::follow`): turned on (the Security page), the roots, the fleet key and the chain in hand are kept now, each as its document, so the next boot finds them; turned off, everything of the identity goes from the disk at once (off is always safe; AUTH.md).
    /// Nothing when it has not changed.
    /// The kernel keeps its own seed at a typed attest with the setting on, and at the approve that turns it on (a tag unlock never keeps it); that unlock hands the roots here (op 4), which keeps them as well.
    fn follow_persist(&mut self) {
        use ferros_kept::secret::{Follow, Kind};
        let on = ferros_sys::pref(ferros_sys::PREF_UNLOCK_AT_BOOT) == 1;
        match ferros_kept::secret::follow(on, self.persist) {
            Follow::Unchanged => {}
            Follow::Forget => {
                self.persist = false;
                self.forget_disk();
                self.log.put(b"fgtw: unlock at boot off: nothing of the identity on disk");
                self.log.line();
            }
            Follow::Keep => {
                self.persist = true;
                if self.hp.is_none() {
                    self.log.put(b"fgtw: unlock at boot on: no roots in hand yet; the next handed in are kept");
                    self.log.line();
                    return;
                }
                // Each from where it is held, by reference: no copy of a root on this stack.
                let mut kept = true;
                if let Some(s) = self.identity_seed.as_ref() {
                    kept &= self.persist_secret(Kind::IdentitySeed, b"identity_seed", s);
                }
                if let Some(p) = self.hp.as_ref() {
                    kept &= self.persist_secret(Kind::HandleProof, b"handle_proof", p);
                }
                if let Some(k) = self.fleet_key.as_ref() {
                    kept &= self.persist_secret(Kind::FleetKey, b"fleet_key", k);
                }
                if !self.chain_held.is_empty() {
                    kept &= self.store_set(b"chain", &self.chain_held);
                }
                self.log.put(if kept { b"fgtw: unlock at boot on: the roots, fleet key and chain in hand kept for the next boot" } else { b"fgtw: unlock at boot on, but the vault did not take all of the roots (a boot that unlocks shows the attest screen for the handle)" });
                self.log.line();
            }
        }
    }

    /// Everything of the identity gone from the vault (unlock-at-boot off, or a wipe): the seed, proof, chain and fleet key. The handle itself was never on disk.
    fn forget_disk(&self) {
        for key in [&b"identity_seed"[..], b"handle_proof", b"chain", b"fleet_key"] {
            let _ = ferros_sys::store_delete(cap(self.log.grants, S_STORE), key);
        }
    }

    fn load(&mut self) {
        self.load_saying(true);
    }

    /// `load`, saying where the client stands only when `say` (the two-second look for roots is quiet until they appear).
    fn load_saying(&mut self, say: bool) {
        use ferros_kept::secret::Kind;
        if self.given.is_none() {
            let mut g = [0u8; 1 << 8];
            // WHY the length check: the vault says the whole length and copies at most the buffer; a longer value is not a sponsor's document.
            if let Some((fam, ip, port)) = self.store_get(b"sponsor", &mut g).filter(|&n| n <= g.len()).and_then(|n| ferros_kept::sponsor::parse(&g[..n])) {
                self.given = Some(Addr { fam, ip, port });
            }
        }
        if let Some(mut b) = self.get_secret(Kind::IdentitySeed, b"identity_seed") {
            self.identity_seed = Some(b);
            wipe(&mut b);
        }
        if let Some(mut b) = self.get_secret(Kind::HandleProof, b"handle_proof") {
            self.hp = Some(b);
            wipe(&mut b);
        }
        if let Some(mut b) = self.get_secret(Kind::FleetKey, b"fleet_key") {
            self.fleet_key = Some(b);
            wipe(&mut b);
        }
        // The lock epoch they belong to (kept on disk only with unlock at boot, read while this identity is unlocked).
        self.lock_epoch = ID_BELL.load(Ordering::Acquire);
        // The chain we hold, if bound before: folded again against our roots, so a bad write never binds us.
        if let (Some(hp), Some(seed)) = (self.hp, self.identity_seed) {
            // Read whole, piece by piece, exactly its own size (one transfer holds at most 4096 bytes, and a fleet chain grows past that; a 128 KiB buffer asked of a 160 KiB heap that has been running a while need not find one free run).
            if let Some(chain) = self.store_get_whole(b"chain") {
                if !chain.is_empty() {
                    if let Ok((blob, bound)) = join::adopt_chain(&hp, &seed, &self.me, &chain) {
                        self.bound = bound;
                        self.note_members(&blob);
                        self.chain_held = chain.clone();
                        self.lock_check = true;
                        self.log.put(b"fgtw: chain held, ");
                        self.log.dec(blob.ops.len() as u64);
                        self.log.put(if bound { b" op(s), this device is a member" } else { b" op(s), this device is not in it" });
                        self.log.line();
                    }
                }
            }
        }
        // The departure machine (depart.rs), made now the roots are in hand: a departure under way when the device last stopped is resumed, and finished at once if the chain held here (the machine's first fold) already lacks this device.
        self.depart_start();
        // The add machine (add.rs), made the same way: an add kept from before a restart is resumed once a fold is told.
        self.add_start();
        if !say && self.hp.is_none() {
            return;
        }
        self.log.put(b"fgtw: device key ");
        self.log.fp(&self.me);
        self.log.put(match (self.hp.is_some(), self.bound, self.fleet_key.is_some()) {
            (false, _, _) => b" - no identity in hand: waiting for the attest screen to hand the roots over",
            (true, false, _) => b" - paired, waiting to be bound by a sponsor on this network",
            (true, true, false) => b" - bound, waiting for the fleet key",
            (true, true, true) => b" - a fleet member with the fleet key",
        });
        self.log.line();
    }

    fn show_words(&mut self) {
        let (Some(seed), false) = (self.identity_seed, self.bound) else { return };
        // Leaving (a departure resumed before the chain is adopted again), or a join its person has not confirmed: no pairing words.
        if self.depart_asking() || !self.join_confirmed {
            return;
        }
        let words = join::pair_words(&self.me, &seed);
        self.log.put(b"fgtw: pairing words - ");
        self.log.put(words.as_bytes());
        self.log.line();
    }

    fn send_all(&mut self, out: Vec<(Addr, Vec<u8>)>) {
        for (to, d) in out {
            self.udp.send(&to, join::PORT, &d);
        }
    }

    /// A reply to a call this loop answers or held, its token and bytes in the arc as every buffer here.
    fn reply(&self, tok: &[u8; 32], r: &[u8]) {
        svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
    }

    /// Whether a capsule frame comes from a device of this person's fleet: the same handle proof, a member of the chain, not locked out, not this device.
    fn capsule_member(&self, hp: &[u8; 32], sender: &[u8; 32]) -> bool {
        Some(*hp) == self.hp && *sender != self.me && self.members.contains(sender) && !self.fleet_locked().contains(sender)
    }

    /// Op 38: a piece of `capsule` from `offset` asked of the person's devices heard (in the last two minutes, as the pings go: on this network, and any heard from beyond it), the call held (`capsule::Capsules::ask`); NOBODY at once with no handle proof or none heard.
    fn capsule_ask(&mut self, tok: [u8; 32], capsule: [u8; 32], offset: u64) {
        let nobody = [capsule::NOBODY];
        let Some(hp) = self.hp else { return self.reply(&tok, &nobody) };
        let t = now_us();
        let (members, locked) = (self.fleet_members(), self.fleet_locked());
        let heard: Vec<([u8; 32], Addr)> = self.sponsors.iter().filter(|s| t - s.heard_us < 120_000_000 && s.key != self.me && members.contains(&s.key) && !locked.contains(&s.key)).map(|s| (s.key, s.addr)).collect();
        let to = self.capsules.targets(&capsule, offset, &heard);
        if to.is_empty() {
            if offset == 0 {
                self.log.put(b"fgtw: capsules: a capsule asked for, and no fleet device heard to ask");
                self.log.line();
            }
            return self.reply(&tok, &nobody);
        }
        let Ok(frame) = fgtw::protocol::capsule_want(&hp, &capsule, offset, self.keys.keypair(), eagle()) else { return self.reply(&tok, &nobody) };
        let hash = *blake3::hash(&frame).as_bytes();
        if offset == 0 {
            self.log.put(b"fgtw: capsules: A#");
            self.log.dec(to.len() as u64);
            self.log.put(b" fleet device(s) asked for a capsule, before fgtw.org");
            self.log.line();
        }
        for (_, a) in &to {
            let out = self.pt.send(*a, frame.clone(), now_us(), eagle());
            self.send_all(out);
        }
        self.capsules.ask(tok, capsule, offset, hash, &to, t);
    }

    /// The asks that ended with no piece: each held op 38 answered NOBODY.
    fn capsule_nobody(&mut self, toks: Vec<[u8; 32]>) {
        if toks.is_empty() {
            return;
        }
        let r = [capsule::NOBODY];
        for tok in &toks {
            self.reply(tok, &r);
        }
        self.log.put(b"fgtw: capsules: no fleet device has the piece asked for (each said none, was given up on, or did not answer in time)");
        self.log.line();
    }

    /// A sibling's `capsule_want`: handed to this device's stower (op 39), or a `capsule_none` at once when no stower answers here.
    pub fn on_capsule_want(&mut self, from: Addr, bytes: &[u8]) {
        let Ok((hp, capsule, offset, sender)) = fgtw::protocol::parse_capsule_want(bytes) else { return };
        if !self.capsule_member(&hp, &sender) {
            return;
        }
        match self.capsules.want(sender, from, capsule, offset) {
            capsule::Wanted::None => {
                self.capsule_send(from, &hp, &capsule, None);
            }
            capsule::Wanted::Queued => {}
            capsule::Wanted::Ring(tok, r) => self.reply(&tok, &r),
        }
    }

    /// A sibling's piece: the held op 38 it answers given it.
    pub fn on_capsule_piece(&mut self, bytes: &[u8]) {
        let Ok((hp, capsule, offset, total, piece, sender)) = fgtw::protocol::parse_capsule_piece(bytes) else { return };
        if !self.capsule_member(&hp, &sender) {
            return;
        }
        if let Some((tok, r)) = self.capsules.piece(&sender, &capsule, offset, total, &piece) {
            if offset == 0 {
                self.log.put(b"fgtw: capsules: ");
                self.log.fp(&sender);
                self.log.put(b" has the capsule asked for, A#");
                self.log.dec(total);
                self.log.put(b" bytes");
                self.log.line();
            }
            self.reply(&tok, &r);
        }
    }

    /// A sibling's none: that device out of the asks for the capsule, NOBODY once every one asked is.
    pub fn on_capsule_none(&mut self, bytes: &[u8]) {
        let Ok((hp, capsule, sender)) = fgtw::protocol::parse_capsule_none(bytes) else { return };
        if !self.capsule_member(&hp, &sender) {
            return;
        }
        let ended = self.capsules.none(&sender, &capsule);
        self.capsule_nobody(ended);
    }

    /// Op 40: the stower's answer to want `id`, a piece (the whole length and the bytes) or none, signed and sent to the sibling that asked. 0 sent, 1 no such want, 2 not sent.
    fn capsule_answer(&mut self, id: u32, piece: Option<(u64, &[u8])>) -> u8 {
        let Some(w) = self.capsules.take(id) else { return 1 };
        let Some(hp) = self.hp else { return 2 };
        let piece = piece.filter(|(_, b)| !b.is_empty());
        if w.offset == 0 && piece.is_some() {
            self.log.put(b"fgtw: capsules: a capsule served to ");
            self.log.fp(&w.sender);
            self.log.line();
        }
        if self.capsule_send(w.from, &hp, &w.capsule, piece.map(|(total, b)| (w.offset, total, b))) {
            0
        } else {
            2
        }
    }

    /// A `capsule_piece` (offset, whole length, bytes) or, with none, a `capsule_none` to `to`. Whether the frame built.
    fn capsule_send(&mut self, to: Addr, hp: &[u8; 32], capsule: &[u8; 32], piece: Option<(u64, u64, &[u8])>) -> bool {
        let frame = match piece {
            Some((at, total, b)) => fgtw::protocol::capsule_piece(hp, capsule, at, total, b, self.keys.keypair(), eagle()),
            None => fgtw::protocol::capsule_none(hp, capsule, self.keys.keypair(), eagle()),
        };
        let Ok(frame) = frame else { return false };
        let out = self.pt.send(to, frame, now_us(), eagle());
        self.send_all(out);
        true
    }

    /// A frame to every fleet device heard in the last two minutes (as the pings go), and to `extra` (a newcomer's address) once.
    fn push_to_fleet(&mut self, frame: Vec<u8>, extra: Option<Addr>) {
        let t = now_us();
        let mut to: Vec<Addr> = self.sponsors.iter().filter(|s| t - s.heard_us < 120_000_000).map(|s| s.addr).collect();
        if let Some(a) = extra {
            if !to.iter().any(|x| x.fam == a.fam && x.ip == a.ip && x.port == a.port) {
                to.push(a);
            }
        }
        for a in to {
            let out = self.pt.send(a, frame.clone(), now_us(), eagle());
            self.send_all(out);
        }
    }

    /// The beacon to the app's two multicast groups and, as the app also does, to the subnet broadcast — many access points pass no multicast between wireless clients (this one, 2026-10-26).
    fn beacon(&mut self) {
        let Some(hp) = self.hp else { return };
        let frame = join::beacon(hp, join::PORT, self.me, eagle());
        let mut v4 = [0u8; 16];
        v4[..4].copy_from_slice(&join::BEACON_V4);
        self.udp.send(&Addr { fam: 4, ip: v4, port: join::BEACON_PORT }, join::BEACON_PORT, &frame);
        self.udp.send(&Addr { fam: 6, ip: join::BEACON_V6, port: join::BEACON_PORT }, join::BEACON_PORT, &frame);
        if let Some(b) = self.udp.subnet_broadcast() {
            let mut ip = [0u8; 16];
            ip[..4].copy_from_slice(&b);
            self.udp.send(&Addr { fam: 4, ip, port: join::BEACON_PORT }, join::BEACON_PORT, &frame);
        }
        // A sponsor named at spawn: the request goes to it directly, once per stamp.
        if let Some(to) = self.given {
            if !self.bound && !self.request_frame.is_empty() && self.given_asked_t != self.request_t {
                self.given_asked_t = self.request_t;
                self.log.put(b"fgtw: handing our binding request to the sponsor named at spawn, ");
                self.log.addr(&to);
                self.log.line();
                let f = self.request_frame.clone();
                let out = self.pt.send(to, f, now_us(), eagle());
                self.send_all(out);
            }
        }
    }

    /// The lookup's question to FGTW: a signed `fleet_req` for this handle proof to this network (the beacon groups and the subnet broadcast, where beacons go) and to each fleet peer known by address. Answered by a member with its beacon, or its chain for a device it knows (`on_fleet_req`).
    fn ask_fgtw(&mut self, hp: &[u8; 32]) {
        // Signed with the Ed25519 key alone, as the app's fleet_req is (Photon `build_fleet_req_vsf`, `envelope_signer`): one datagram on a broadcast, where every scheme's signature (about 10 KB) would not fit.
        let frame = match fgtw::protocol::fleet_req(hp, self.keys.keypair(), eagle()) {
            Ok(f) => f,
            Err(e) => {
                self.log.put(b"fgtw: lookup: the question to FGTW did not build: ");
                self.log.put(e.as_bytes());
                self.log.line();
                return;
            }
        };
        self.log.put(b"fgtw: lookup: asking FGTW first (this network");
        let mut v4 = [0u8; 16];
        v4[..4].copy_from_slice(&join::BEACON_V4);
        self.udp.send(&Addr { fam: 4, ip: v4, port: join::BEACON_PORT }, join::BEACON_PORT, &frame);
        self.udp.send(&Addr { fam: 6, ip: join::BEACON_V6, port: join::BEACON_PORT }, join::BEACON_PORT, &frame);
        if let Some(b) = self.udp.subnet_broadcast() {
            let mut ip = [0u8; 16];
            ip[..4].copy_from_slice(&b);
            self.udp.send(&Addr { fam: 4, ip, port: join::BEACON_PORT }, join::BEACON_PORT, &frame);
        }
        let peers: Vec<Addr> = self.sponsors.iter().map(|s| s.addr).collect();
        for a in &peers {
            self.udp.send(&Addr { port: join::BEACON_PORT, ..*a }, join::BEACON_PORT, &frame);
        }
        self.log.put(b" and ");
        self.log.dec(peers.len() as u64);
        self.log.put(b" fleet peer(s) known)");
        self.log.line();
    }

    /// A device asking FGTW who holds a handle proof (`fleet_req` on 4384). Ours, and this device a member: a device the fleet holds gets the chain (`fleet_resp`), any other our beacon, unicast (a few bytes, what listening to beacons would tell it, so no amplification); a device asking for another handle, or this one not a member, gets nothing.
    fn on_fleet_req(&mut self, from: Addr, hp: [u8; 32], asker: [u8; 32]) {
        if Some(hp) != self.hp || asker == self.me || !self.bound {
            return;
        }
        let chain = self.held.borrow().get(&hp).and_then(|b| b.to_vsf_bytes().ok());
        if let (true, Some(chain)) = (self.members.contains(&asker), chain) {
            if let Ok(frame) = fgtw::protocol::fleet_resp(&hp, &chain, &self.keys, eagle()) {
                let out = self.pt.send(Addr { port: join::PORT, ..from }, frame, now_us(), eagle());
                self.send_all(out);
                self.log.put(b"fgtw: FGTW: our chain to ");
                self.log.fp(&asker);
                self.log.line();
            }
            return;
        }
        let frame = join::beacon(hp, join::PORT, self.me, eagle());
        self.udp.send(&Addr { port: join::BEACON_PORT, ..from }, join::BEACON_PORT, &frame);
        self.log.put(b"fgtw: FGTW: our beacon to ");
        self.log.fp(&asker);
        self.log.put(b", which asked who holds this identity");
        self.log.line();
    }

    /// A beacon on 4384: a device of our fleet on this network is a sponsor - remembered, and handed our binding request while we are unbound.
    fn on_beacon(&mut self, from: Addr, bytes: &[u8]) {
        let Some((hp, port, Some(key))) = join::parse_beacon(bytes) else {
            // Not a beacon: a device's question to FGTW, perhaps.
            if let Ok((hp, asker)) = fgtw::protocol::parse_fleet_req(bytes) {
                self.on_fleet_req(from, hp, asker);
            }
            return;
        };
        if Some(hp) != self.hp || key == self.me {
            return;
        }
        let addr = Addr { port, ..from };
        let t = now_us();
        let idx = match self.sponsors.iter().position(|s| s.key == key) {
            Some(i) => {
                self.sponsors[i].addr = addr;
                self.sponsors[i].heard_us = t;
                i
            }
            None => {
                self.log.put(b"fgtw: fleet device ");
                self.log.fp(&key);
                self.log.put(b" beaconing at ");
                self.log.addr(&addr);
                self.log.line();
                self.sponsors.push(Sponsor { key, addr, asked_t: 0, heard_us: t, online: false });
                // A fleet device newly heard may hold the fleet's current key and its copy of the space: a space pull waiting on an event asks again (the fleet first).
                self.space_wake(b"a fleet device is heard on this network");
                // Not bound: that device is asked for the chain at once, unicast (a member is answered with it, `on_fleet_req` on its side), so a member of the fleet binds from its own devices.
                // The Pro, b913 (2026-11-17): the lookup's broadcast went before the MacBook beaconed and fgtw.org did not answer, so the verdict went GREY; the MacBook's beacon 57 s later made it "joining", the lookup is not run again while joining, and a member of the fleet sat minting a binding request with no person key, so Photon got no alias.
                if !self.bound {
                    if let Some(hp) = self.hp {
                        if let Ok(frame) = fgtw::protocol::fleet_req(&hp, self.keys.keypair(), eagle()) {
                            self.udp.send(&Addr { port: join::BEACON_PORT, ..from }, join::BEACON_PORT, &frame);
                            self.log.put(b"fgtw: lookup: asking ");
                            self.log.fp(&key);
                            self.log.put(b" for our fleet's chain");
                            self.log.line();
                        }
                    }
                }
                // A device beaconing under our handle: the identity has a fleet, whatever the seed said.
                if matches!(self.verdict, V_LOOKING | V_FRESH | V_UNREACHABLE) {
                    self.verdict = V_JOIN;
                }
                self.sponsors.len() - 1
            }
        };
        // A fleet device heard: handed whatever departure frame or fan-out it has not taken. One not in the fold is a newcomer on this network, nearby for the add machine.
        self.reachable(key);
        if self.bound {
            self.add_lan_heard(key);
        }
        if !self.bound && !self.request_frame.is_empty() && self.sponsors[idx].asked_t != self.request_t {
            self.sponsors[idx].asked_t = self.request_t;
            self.log.put(b"fgtw: handing our binding request to ");
            self.log.fp(&key);
            self.log.line();
            let frame = self.request_frame.clone();
            let out = self.pt.send(addr, frame, t, eagle());
            self.send_all(out);
        }
    }

    /// The fleet's chain names this device: bound, and the kernel binds the device to this identity (one identity per device, AUTH.md: from now on only its handle opens the device, until a departure releases it).
    fn became_bound(&mut self) {
        if !self.bound && !ferros_sys::bind_identity(cap(unsafe { GRANTS }, S_UNLOCK)) {
            self.log.put(b"fgtw: the kernel did not bind the device to this identity");
            self.log.line();
        }
        self.bound = true;
    }

    /// A member with no key recovers it from the published fan-out, into RAM (the default; stored only if unlock-at-boot is on).
    fn recover_key(&mut self) {
        let (Some(hp), Some(seed)) = (self.hp, self.identity_seed) else { return };
        if !self.bound || self.fleet_key.is_some() {
            return;
        }
        fgtw::set_clock(eagle());
        let kp = self.keys.keypair();
        let (recovered, ip) = {
            let t2 = self.seed();
            // With its revision: the floor a later key must pass (`key_floor`).
            let r = fgtw::client::recover_fleet_key_with_epoch(&t2, &hp, kp, &seed).ok().flatten();
            (r, t2.ip.get())
        };
        self.seed_ip = ip;
        if recovered.is_some() {
            self.seed_heard_us = now_us();
        }
        if let Some((rev, k)) = recovered {
            self.fleet_key = Some(k);
            self.fleet_rev = rev;
            self.persist_secret(ferros_kept::secret::Kind::FleetKey, b"fleet_key", &k);
            self.log.put(b"fgtw: the fleet key recovered from the published fan-out");
            self.log.line();
            self.add_key();
        }
    }

    /// The fleet's members as the chain held here folds them: the last chain adopted (`chain_held`, kept by every adoption, a sibling's included), else the members noted (`members`).
    pub(crate) fn fleet_members(&self) -> Vec<[u8; 32]> {
        match fgtw::fleet::MembershipBlob::from_vsf_bytes(&self.chain_held).ok().and_then(|b| b.fold().ok()) {
            Some(m) => m,
            None => self.members.clone(),
        }
    }

    /// This device, locked out by its fleet (a revoke on another device's Security page), locks itself and asks for the handle (owner, 2026-12-24: "remote lock, does that disable auto-attest and prompt for the handle on the locked device?"; 2026-12-25, of its reach: "the moment it does go back online").
    /// Looked at once for every chain adopted. With attest at boot on the device opened with no handle typed, so it is locked whenever the chain says so (kernel SYS_UNLOCK op 38: attest at boot off, the kept seed deleted, the identity locked, the attest screen up).
    /// With it off the handle was typed this boot: the device is locked only when the news comes while it is open (a chain looked at with these roots had it live, and this one has it locked out). A handle typed on a device already locked out leaves it open, or it could never be opened to be read or reinstated.
    /// It reaches a device only once it has a network; the kernel's lock wipes what this service holds (`locked_out`).
    fn lockout_step(&mut self) {
        if !self.lock_check {
            return;
        }
        self.lock_check = false;
        if self.hp.is_none() || self.chain_held.is_empty() {
            return;
        }
        let locked = self.fleet_locked().contains(&self.me);
        let before = self.lock_seen.replace(locked);
        let auto = ferros_sys::pref(ferros_sys::PREF_UNLOCK_AT_BOOT) == 1;
        if !ferros_kept::secret::locks_itself(locked, auto, before) {
            return;
        }
        let done = ferros_sys::locked_out_identity(cap(unsafe { GRANTS }, S_UNLOCK));
        self.log.put(if done { b"fgtw: the fleet locked this device out: attest at boot off, the identity locked, the handle asked for".as_slice() } else { b"fgtw: the fleet locked this device out, and the kernel did NOT lock it" });
        self.log.line();
    }

    /// The members of the chain held here that it has locked out (`chain_held`; none when it does not fold).
    pub(crate) fn fleet_locked(&self) -> Vec<[u8; 32]> {
        fgtw::fleet::MembershipBlob::from_vsf_bytes(&self.chain_held).ok().and_then(|b| b.locked_out().ok()).unwrap_or_default()
    }

    /// A sibling's `fanout_req` (fgtw 7785592; the owner's rule, devices before fgtw.org): our fan-out handed back as a plain `fanout_resp`, only to a live member of the chain held here and only when ours is strictly newer than the revision it holds, so an answer never hands a device an older key. Nothing is sent otherwise: silence is the answer "nothing newer here".
    pub fn on_fanout_req(&mut self, from: Addr, bytes: &[u8]) {
        let Ok((hp, theirs, sender)) = fgtw::protocol::parse_fanout_req(bytes) else { return };
        if Some(hp) != self.hp || !self.bound || sender == self.me || !self.fleet_members().contains(&sender) || self.fleet_locked().contains(&sender) {
            return;
        }
        let (rev, blob) = {
            let h = self.held_fan.borrow();
            (h.revision(&hp), h.blob(&hp).map(|b| b.to_vec()))
        };
        let Some(blob) = blob.filter(|_| rev > theirs) else { return };
        let Ok(frame) = fgtw::protocol::fanout_resp(&hp, &blob, &self.keys, eagle()) else { return };
        self.log.put(b"fgtw: fan-out revision A#");
        self.log.dec(rev);
        self.log.put(b" to ");
        self.log.fp(&sender);
        self.log.put(b", which holds A#");
        self.log.dec(theirs);
        self.log.line();
        let out = self.pt.send(from, frame, now_us(), eagle());
        self.send_all(out);
    }

    /// Ask the fleet devices heard on this network for their fan-out (`fanout_req`, with the revision held here), before fgtw.org: the frames' BLAKE3s, so their delivery can be followed (`space_ask_sent`). Empty when no live member is heard.
    pub(crate) fn fanout_ask(&mut self) -> Vec<[u8; 32]> {
        let Some(hp) = self.hp else { return Vec::new() };
        let (members, locked) = (self.fleet_members(), self.fleet_locked());
        let to: Vec<([u8; 32], Addr)> = self.sponsors.iter().filter(|s| members.contains(&s.key) && !locked.contains(&s.key)).map(|s| (s.key, s.addr)).collect();
        if to.is_empty() {
            return Vec::new();
        }
        let Ok(frame) = fgtw::protocol::fanout_req(&hp, self.key_floor(&hp), &self.keys, eagle()) else { return Vec::new() };
        let hash = *blake3::hash(&frame).as_bytes();
        let mut sent = Vec::new();
        for (k, addr) in to {
            self.log.put(b"fgtw: fan-out: asking ");
            self.log.fp(&k);
            self.log.put(b" for a newer one, before fgtw.org");
            self.log.line();
            let out = self.pt.send(addr, frame.clone(), now_us(), eagle());
            self.send_all(out);
            sent.push(hash);
        }
        sent
    }

    /// The revision a new fleet key must pass: the higher of the revision the key in hand came with and the fan-out this device last grew or was handed (`held_fan`). 0 when neither is known (a kept key loaded at start, no fan-out seen since).
    fn key_floor(&self, hp: &[u8; 32]) -> u64 {
        // WHY the max: two records of revisions this device has seen for its key, kept by different paths (the add machine's grow keeps `held_fan`); the floor is the later of the two, not a bound on a value.
        self.fleet_rev.max(self.held_fan.borrow().revision(hp))
    }

    /// The heap's state on the line being said: in use, the peak, and the largest free block with the number of free blocks (a heap that runs short, too small or fragmented).
    fn heap_said(&mut self) {
        use core::sync::atomic::Ordering::Relaxed;
        let (blocks, largest) = (ALLOC.0.free_blocks(), ALLOC.0.largest_free());
        self.log.put(b"; heap: in use A#");
        self.log.dec(ferros_heap::IN_USE.load(Relaxed) as u64);
        self.log.put(b", peak A#");
        self.log.dec(ferros_heap::PEAK.load(Relaxed) as u64);
        self.log.put(b", the largest free A#");
        self.log.dec(largest as u64);
        self.log.put(b" of A#");
        self.log.dec(blocks as u64);
        self.log.put(b" free blocks");
    }

    /// fgtw.org's chain for this identity adopted when it still names this device and folds against our roots (`join::adopt_chain`; `fgtw::held::fetch` keeps the held copy where the seed's is not preferred): for a fan-out whose rotator joined after the chain held here. Whether a chain was adopted.
    fn refresh_chain(&mut self) -> bool {
        let (Some(hp), Some(seed)) = (self.hp, self.identity_seed) else { return false };
        fgtw::set_clock(eagle());
        let fetched = {
            let s = self.seed();
            fgtw::held::fetch(&s, &self.held, &hp)
        };
        let Ok(Some(b)) = fetched else { return false };
        let Ok(bytes) = b.to_vsf_bytes() else { return false };
        match join::adopt_chain(&hp, &seed, &self.me, &bytes) {
            Ok((blob, true)) => {
                self.note_members(&blob);
                self.keep_chain(&bytes);
                true
            }
            Ok((_, false)) => {
                self.log.put(b"fgtw: fan-out: fgtw.org's chain no longer names this device");
                self.log.line();
                false
            }
            Err(e) => {
                self.log.put(b"fgtw: fan-out: fgtw.org's chain was refused: ");
                self.log.put(e.as_bytes());
                self.log.line();
                false
            }
        }
    }

    /// A copy of the person's space sealed under a fleet key this device does not hold (fingerprint `slot_kfp`): the published fan-out read from fgtw.org and checked as the key's own path checks it, and its key adopted when it is newer and wrapped to this device.
    /// The checks, in order: the served document's envelope signature, its signer the blob's rotator, the rotator a member of the chain held here (`fetch_fanout_verified`; fgtw.org's chain read once when it is not, for a rotator added since); the revision newer than the key held (`key_floor`; with no floor known, the fan-out's key must be the one the copy is sealed under); a wrap that opens with this device's own key under the identity seed, whose key the fingerprint names (`fanout_open`); the header's epoch bundle the one that key derives.
    /// Only fingerprints are said, never a key.
    pub(crate) fn fanout_check(&mut self, slot_kfp: &[u8; 32]) -> FanCheck {
        // The key held is read where it lies, for its fingerprint only: no copy of it on this stack.
        let (Some(hp), Some(seed), Some(ours)) = (self.hp, self.identity_seed, self.fleet_key.as_ref().map(fgtw::fanout::fleet_key_fingerprint)) else { return FanCheck::Nothing };
        if !self.bound {
            return FanCheck::Nothing;
        }
        if ours == *slot_kfp {
            return FanCheck::Nothing;
        }
        self.log.put(b"fgtw: fan-out: a copy is sealed under key fingerprint ");
        self.log.fp(slot_kfp);
        self.log.put(b", the key here is ");
        self.log.fp(&ours);
        self.log.put(b": reading the published fan-out");
        self.log.line();
        fgtw::set_clock(eagle());
        let mut members = self.fleet_members();
        let mut chain_read = false;
        let f = loop {
            let (got, ip) = {
                let s = self.seed();
                let r = fgtw::client::fetch_fanout_verified(&s, &hp, &members);
                (r, s.ip.get())
            };
            self.seed_ip = ip;
            match got {
                Ok(Some((f, _))) => {
                    self.seed_heard_us = now_us();
                    break f;
                }
                Ok(None) => {
                    self.seed_heard_us = now_us();
                    self.log.put(b"fgtw: fan-out: fgtw.org holds none for this identity");
                    self.log.line();
                    return FanCheck::Nothing;
                }
                // A rotator added after the chain held here: fgtw.org's chain read once, and the fan-out checked against it.
                Err(e) if e.starts_with("fanout: rotator is not a current fleet member") && !chain_read => {
                    self.seed_heard_us = now_us();
                    chain_read = true;
                    if !self.refresh_chain() {
                        self.log.put(b"fgtw: fan-out: REFUSED: its rotator is not a member of the chain held here");
                        self.log.line();
                        return FanCheck::Nothing;
                    }
                    members = self.fleet_members();
                }
                // Read but refused: the envelope, the signer, the rotator or the blob does not check out.
                Err(e) if e.starts_with("fanout:") => {
                    self.seed_heard_us = now_us();
                    self.log.put(b"fgtw: fan-out: REFUSED: ");
                    self.log.put(e.as_bytes());
                    self.log.line();
                    return FanCheck::Nothing;
                }
                Err(e) => {
                    self.log.put(b"fgtw: fan-out: fgtw.org: ");
                    self.log.put(e.as_bytes());
                    self.log.line();
                    return FanCheck::Unreachable;
                }
            }
        };
        let floor = self.key_floor(&hp);
        self.log.put(b"fgtw: fan-out: revision A#");
        self.log.dec(f.revision);
        self.log.put(b", key fingerprint ");
        self.log.fp(&f.kfp);
        self.log.put(b", A#");
        self.log.dec(f.wraps.len() as u64);
        self.log.put(b" wrap(s), published by ");
        self.log.fp(&f.rotator_ed);
        self.log.put(b" (a member); the key here came with revision ");
        if floor == 0 {
            self.log.put(b"unknown");
        } else {
            self.log.put(b"A#");
            self.log.dec(floor);
        }
        self.log.line();
        if f.kfp == ours {
            // The key in hand is the published one: its revision is the floor from now on, and the copy is sealed under a key the fan-out does not carry (an older one, or a rotation not yet published).
            if f.revision > self.fleet_rev {
                self.fleet_rev = f.revision;
            }
            self.held_fan.borrow_mut().hold(&hp, f.revision, &fgtw::fanout::fanout_to_bytes_past(f.revision, &f.kfp, &f.rotator_ed, &f.epoch_pub, &f.wraps, &f.past));
            self.log.put(b"fgtw: fan-out: the published key is the one held here; the copy waits for the fleet");
            self.log.line();
            return FanCheck::Nothing;
        }
        if f.revision <= floor {
            self.log.put(b"fgtw: fan-out: REFUSED: not newer than the key held here (never back to an older fan-out)");
            self.log.line();
            return FanCheck::Nothing;
        }
        // No floor known (a key kept on disk, loaded at start, no fan-out seen since): the published key is taken only when it is the one the fleet sealed the copy under, so a fan-out older than the key in hand, served again, is not.
        if floor == 0 && f.kfp != *slot_kfp {
            self.log.put(b"fgtw: fan-out: REFUSED: the revision held here is unknown and the published key is not the one the copy is sealed under");
            self.log.line();
            return FanCheck::Nothing;
        }
        let Some(mut key) = fgtw::fanout::fanout_open(&hp, &f.kfp, &f.wraps, self.keys.keypair(), &seed) else {
            self.log.put(b"fgtw: fan-out: NO WRAP FOR THIS DEVICE in revision A#");
            self.log.dec(f.revision);
            self.log.put(b": it was locked out or removed from the fleet's key. Not asked again until the fleet's chain or key changes");
            self.log.line();
            return FanCheck::NoWrap;
        };
        // Either side of the lattice move (fgtw `epoch_bundle_named`): a header written before it names the key's Falcon epoch bundle until the fan-out is next written.
        if fgtw::pq::epoch_bundle_named(&key, &f.epoch_pub).is_none() {
            wipe(&mut key);
            self.log.put(b"fgtw: fan-out: REFUSED: its header's epoch bundle is not the one the key derives (a tampered header)");
            self.log.line();
            return FanCheck::Nothing;
        }
        self.fleet_key = Some(key);
        self.fleet_rev = f.revision;
        self.persist_secret(ferros_kept::secret::Kind::FleetKey, b"fleet_key", &key);
        wipe(&mut key);
        // Kept to answer a sibling's `fanout_req` (`on_fanout_req`): the blob as published, rebuilt from the verified fan-out.
        self.held_fan.borrow_mut().hold(&hp, f.revision, &fgtw::fanout::fanout_to_bytes_past(f.revision, &f.kfp, &f.rotator_ed, &f.epoch_pub, &f.wraps, &f.past));
        self.log.put(b"fgtw: fan-out: THE FLEET KEY MOVES to fingerprint ");
        self.log.fp(&f.kfp);
        self.log.put(b" (revision A#");
        self.log.dec(f.revision);
        self.log.put(b"), from ");
        self.log.fp(&ours);
        self.log.line();
        // A key that arrives while the Fleet page shows opens the add flow there.
        self.add_key();
        FanCheck::Adopted
    }

    /// Joining: fgtw.org's chain for this identity, read quietly; once it holds this device (a sponsor's Add, by the words or the tap), the chain is adopted, the device bound, the tap secret and the beacon stopped, and the fleet key recovered from the published fan-out. The LAN hand-over does the same when the sponsor knows this device's address.
    fn join_check(&mut self) {
        let Some(hp) = self.hp else { return };
        fgtw::set_clock(eagle());
        let (fetched, ip) = {
            let s = self.seed();
            let r = fgtw::client::fetch(&s, &hp);
            (r, s.ip.get())
        };
        self.seed_ip = ip;
        if fetched.is_ok() {
            self.seed_heard_us = now_us();
        }
        let Ok(Some(b)) = fetched else { return };
        let Ok(bytes) = b.to_vsf_bytes() else { return };
        if !self.hold_chain(&bytes) {
            return;
        }
        self.log.put(b"fgtw: fgtw.org's chain holds this device: THIS DEVICE IS BOUND (a sponsor's Add)");
        self.log.line();
        self.radios(None);
        self.recover_key();
    }

    /// A chain this device should hold: kept, and the device is a member when the fold names it.
    fn hold_chain(&mut self, chain: &[u8]) -> bool {
        let (Some(hp), Some(seed)) = (self.hp, self.identity_seed) else { return false };
        match join::adopt_chain(&hp, &seed, &self.me, chain) {
            Ok((blob, true)) => {
                self.note_members(&blob);
                self.keep_chain(chain);
                self.became_bound();
                self.bound
            }
            _ => false,
        }
    }


    /// Keep the members a chain folds to (the Fleet page's list), and tell the add machine its fold.
    fn note_members(&mut self, blob: &fgtw::fleet::MembershipBlob) {
        if let Ok(m) = blob.fold() {
            let changed = m != self.members;
            self.members = m;
            self.say_chain(blob);
            // The held copy too (fgtw::held): what a sponsor's Add extends when the seed does not answer.
            fgtw::held::ChainHold::hold(&self.held, blob);
            // The chain's word for this device's lattice key (join.rs `chain_says`). On the turn to the Spirix key every binding answered this run was signed by the Falcon key, which the chain no longer knows: the answers go, and the next be you signs anew (a kept one is checked against the chain as it stands, `binding_kept`).
            if self.keys.chain_says(blob) {
                self.forget_made();
                self.log.put(b"fgtw: the chain knows this device by its Spirix lattice key; it signs with that key from here on");
                self.log.line();
            }
            self.add_fold(blob);
            // A change of the fleet may come with a new fan-out: a space pull waiting on an event asks again.
            if changed {
                self.space_wake(b"the fleet's members changed");
            }
        }
    }

    /// The fleet's history on the console (owner, 2026-11-09, after a device joined with nobody remembering how: "do we have logs of the event?"): each op of the chain this run has not said yet, what it did to which device, signed by which, and when. The chain itself is the record, signed op by op and held by fgtw.org and every member; this is it read out.
    fn say_chain(&mut self, blob: &fgtw::fleet::MembershipBlob) {
        if blob.ops.len() <= self.chain_seen {
            return;
        }
        let seed = self.identity_seed;
        for (i, op) in blob.ops.iter().enumerate().skip(self.chain_seen) {
            use fgtw::fleet::OpKind as K;
            self.log.put(b"fgtw: fleet op ");
            self.log.dec(i as u64);
            self.log.put(match op.kind {
                K::Genesis => b": founded by ".as_slice(),
                K::Add => b": added ",
                K::Remove => b": removed ",
                K::Checkpoint => b": checkpoint by ",
                K::Declare => b": keys declared by ",
                K::Lock => b": locked out ",
                K::Unlock => b": unlocked ",
                // fgtw 5ce096e (owner, 2026-11-18): a member locked out a device that is not a member, a Photon on the alias alone (a ferros Photon among them), lost, stolen or gone without signing out; it has no unlock, and any device list naming it is refused wherever it is checked (fgtw::alias_devices::check).
                // Nothing else here changes with it: it is never a member, so the fold, the add and the departure (members only) are as they were; the crate refuses the lists.
                K::LockListed => b": locked out for good (outside the fleet, on the alias) ",
            });
            self.say_device(&op.device_pubkey, seed);
            if op.signer_pubkey != op.device_pubkey {
                self.log.put(b", signed by ");
                self.say_device(&op.signer_pubkey, seed);
            }
            self.log.put(b", at Eagle second ");
            self.log.dec((op.eagle_time / vsf::OSCILLATIONS_PER_SECOND as i64) as u64);
            self.log.line();
        }
        self.chain_seen = blob.ops.len();
    }

    /// A device as the Fleet page names it (its two words, when the identity is in hand) and its key's fingerprint.
    fn say_device(&mut self, key: &[u8; 32], seed: Option<[u8; 32]>) {
        if let Some(s) = seed {
            let name = fgtw::pair::device_name_default(key, &s);
            self.log.put(name.as_bytes());
            self.log.put(b" ");
        }
        self.log.put(b"(");
        self.log.fp(key);
        self.log.put(b")");
        if *key == self.me {
            self.log.put(b" this device");
        }
    }

    /// Op 6, the Fleet page's list: `[count][count × (the device key's first 8 bytes, flags: bit 0 this device)]`, then each row's name `[length][UTF-8]`. Bound with no list yet (the chain only in RAM since unlock-at-boot is off, and none adopted this session), the seed's copy is read first.
    fn members_reply(&mut self) -> Vec<u8> {
        // Only with a network: offline the fetch only waited out its timeout, and the Fleet page with it, every time it asked (2026-11-08).
        if self.members.is_empty() && self.bound && self.net_up {
            if let (Some(hp), Some(seed)) = (self.hp, self.identity_seed) {
                fgtw::set_clock(eagle());
                let (fetched, ip) = {
                    let s = self.seed();
                    let r = fgtw::client::fetch(&s, &hp);
                    (r, s.ip.get())
                };
                self.seed_ip = ip;
                if fetched.is_ok() {
                    self.seed_heard_us = now_us();
                }
                if let Ok(Some(b)) = fetched {
                    if let Ok(bytes) = b.to_vsf_bytes() {
                        if let Ok((blob, _)) = join::adopt_chain(&hp, &seed, &self.me, &bytes) {
                            self.note_members(&blob);
                        }
                    }
                }
            }
        }
        // WHY the cap: the reply's count is one byte and the Fleet page lays out at most 16 rows.
        let n = self.members.len().min(16);
        let locked = self.fleet_locked();
        let mut r = Vec::with_capacity(1 + n * (9 + 1 + 36));
        r.push(n as u8);
        for k in &self.members[..n] {
            r.extend_from_slice(&k[..8]);
            // Bit 0 this device; bit 1 heard on this network (a fleet device beaconing, `sponsors`, online); bit 2 revoked (the chain locked it out; the Security page offers reinstate); bit 3, on this device's row, this device holds the fleet key (a revoke mints the next one).
            let heard = self.sponsors.iter().any(|s| s.online && s.key == *k);
            let revoked = locked.contains(k);
            r.push((*k == self.me) as u8 | (heard as u8) << 1 | (revoked as u8) << 2 | ((*k == self.me && self.fleet_key.is_some()) as u8) << 3);
        }
        // The names after the rows, one `[length][UTF-8]` per row in the same order: the two-word name every device of this fleet computes for a member (`fgtw::pair::device_name_default`, the one Photon's Fleet page and pairing screen show), length 0 when there is no identity seed to compute it with. A reader that knows only the rows stops before them.
        for k in &self.members[..n] {
            match self.identity_seed {
                Some(seed) => {
                    let name = fgtw::pair::device_name_default(k, &seed);
                    // Two voca words: at most 36 bytes (the longest word is 18), so the length fits its byte.
                    r.push(name.len() as u8);
                    r.extend_from_slice(name.as_bytes());
                }
                None => r.push(0),
            }
        }
        r
    }

    /// The proximity carriers: with a request, its secret served on the NFC tag and its beacon id advertised; without, both stopped. The calls carry CALL_LIVE: a driver that is down, or still bringing its chip up (Bluetooth gives WiFi 16 s at boot), fails the call at once instead of holding this client and, through it, the attest screen. One that missed its handover is tried again every 16 s from the loop (`radios_retry`); the words work meanwhile.
    fn radios(&mut self, on: Option<(&[u8; 32], &[u8; 16])>) {
        let (nfc, bt) = (cap(unsafe { GRANTS }, S_NFC), cap(unsafe { GRANTS }, S_BT));
        // Each driver's reply is [0 done, else refused] (payloads/nfc, payloads/bt): read, not just whether it answered. Until 2026-11-04 any answer logged "ok", so a refused advertise looked like a beacon out.
        let (mut ra, mut rb) = ([0u8; 4], [0u8; 4]);
        let (a, b) = match on {
            Some((s, id)) => {
                let mut m = [0u8; 33];
                m[0] = 1;
                m[1..].copy_from_slice(s);
                let a = ferros_sys::call_live(nfc, &m, &mut ra);
                let mut m = [0u8; 17];
                m[0] = 1;
                m[1..].copy_from_slice(id);
                (a, ferros_sys::call_live(bt, &m, &mut rb))
            }
            None => (ferros_sys::call_live(nfc, &[2], &mut ra), ferros_sys::call_live(bt, &[2], &mut rb)),
        };
        let said = |n: u64, r: &[u8; 4]| -> &'static [u8] { if n == ERR { b"not running" } else if n >= 1 && r[0] != 0 { b"refused" } else { b"ok" } };
        self.radios_on = on.is_some();
        self.radios_missed = on.is_some() && (a == ERR || b == ERR);
        self.radios_at = now();
        if let Some((s, id)) = on {
            self.radios_last = Some((*s, *id));
        }
        self.log.put(if on.is_some() { b"fgtw: tap secret and beacon out: nfc " } else { b"fgtw: tap secret and beacon stopped: nfc " });
        self.log.put(said(a, &ra));
        self.log.put(b", bt ");
        self.log.put(said(b, &rb));
        self.log.line();
    }

    /// Everything held for the identity whose roots were in the vault: its roots, chain standing, key, sponsors and request.
    /// The vault is not touched.
    /// The roots, the fleet key and the person key are overwritten where they lie (`wipe_key`), and so are the add and departure machines, which keep the roots in themselves (`wipe_slot`): until 2026-11-17 each was only set to None, its bytes left in RAM.
    fn forget_identity(&mut self) {
        // Every fleet session ends with the attest (fgtw BRIDGE.md section 5): dropped, its keys overwritten.
        self.session_lock();
        wipe_slot(&mut self.dep.m);
        self.dep = depart::Departing::new();
        // The bindings made for this identity and any add under way go with it; a be you still held is refused, the waits for be you are kept (facets.rs `facets_forget`).
        self.facets_forget();
        wipe_slot(&mut self.add.m);
        self.add.reset();
        if self.radios_on {
            self.radios(None);
        }
        wipe_key(&mut self.identity_seed);
        wipe_key(&mut self.hp);
        self.bound = false;
        wipe_key(&mut self.fleet_key);
        self.fleet_rev = 0;
        self.members.clear();
        self.chain_held.clear();
        self.lock_check = false;
        self.lock_seen = None;
        self.offered.clear();
        self.select_waiting = None;
        self.selected_by = None;
        self.sponsors.clear();
        self.request_t = 0;
        self.request_frame.clear();
        self.join_confirmed = false;
        self.request = None;
        self.request_posted = 0;
        self.owner_asked = false;
        self.owner_due_us = 0;
        self.registry_asked = false;
        self.verdict = V_NONE;
        // The set published was under this identity's handle proof: the next identity's is its own.
        self.announce = announce::Announce::new();
        // A forget held for the map (op 47) is answered before its state goes: the map's requests wait on it.
        self.space_ahead_end(1);
        self.space = space::SpaceSync::new();
    }

    /// The kernel locked the identity (its bell moved past the epoch the roots were taken at): everything held of it wiped from RAM and this service back to no identity in hand, as at start with nothing kept, the vault untouched (it is sealed now anyway).
    /// The next roots come from the attest screen as at any attest (op 4).
    fn locked_out(&mut self, epoch: u64) {
        let held = self.identity_seed.is_some() || self.hp.is_some() || self.fleet_key.is_some();
        self.lock_epoch = epoch;
        if !held {
            return;
        }
        self.forget_identity();
        // The add flow closes with the lock: it opens again only with a new approve (add.rs `add_page`), never by itself once the roots are back.
        self.add_page(false);
        self.log.put(b"fgtw: the kernel locked the identity: its roots, the fleet key and the person key wiped from RAM; no identity in hand");
        self.log.line();
    }

    /// fgtw's transport for this call, starting from the address resolved last.
    fn seed(&self) -> SeedHttp<'_> {
        SeedHttp { udp: &self.udp, ip: core::cell::Cell::new(self.seed_ip) }
    }

    /// Look the identity up (pairing-v2: peers first, the seed last) and take fgtw's verdict on it (`fgtw::attest::attest_verdict`, the same function Photon's probe runs). A fleet device heard beaconing under our handle already said the fleet exists, so an undecided verdict becomes joining.
    fn lookup(&mut self) {
        let Some(hp) = self.hp else { return };
        if self.bound {
            return;
        }
        // FGTW first: the person's devices are asked (a signed fleet_req to this network and to the fleet peers known), and one that answers settles it (its beacon makes the verdict join, its chain is adopted, `on_beacon`, `on_frame`). fgtw.org, the bootstrap, only once a quarter second has passed with no answer: a device on the same network answers in milliseconds, and silence is the only "no" a broadcast gets, so this one wait is the deadline that makes the question finite.
        if self.fgtw_asked_us == 0 {
            self.ask_fgtw(&hp);
            self.fgtw_asked_us = now_us();
            return;
        }
        if now_us().wrapping_sub(self.fgtw_asked_us) < 1 << 18 {
            return;
        }
        self.fgtw_asked_us = 0;
        let heard = !self.sponsors.is_empty();
        self.log.put(b"fgtw: lookup: no device of this identity answered on FGTW; asking fgtw.org, the bootstrap");
        self.log.line();
        let t0 = now();
        fgtw::set_clock(eagle());
        let t = self.seed();
        let fetched = fgtw::client::fetch(&t, &hp);
        let ip = t.ip.get();
        self.seed_ip = ip;
        if fetched.is_ok() {
            self.seed_heard_us = now_us();
        }
        self.log.put(b"fgtw: lookup: fgtw.org answered in ");
        self.log.dec(ferros_sys::us_since(t0) / 1000);
        self.log.put(match &fetched {
            Ok(Some(_)) => b" ms: a chain".as_slice(),
            Ok(None) => b" ms: not_found",
            Err(_) => b" ms: an error",
        });
        if let Err(e) = &fetched {
            self.log.put(b" (");
            self.log.put(e.as_bytes());
            self.log.put(b")");
        }
        self.log.line();
        let answer = match &fetched {
            Ok(Some(b)) => fgtw::attest::SeedAnswer::Chain(b),
            Ok(None) => fgtw::attest::SeedAnswer::NotFound,
            Err(_) => fgtw::attest::SeedAnswer::Unreachable,
        };
        use fgtw::attest::AttestVerdict as A;
        // The chain held here is weighed with fgtw.org's answer (fgtw `attest_verdict`'s `held`, as Photon's probe passes its own): a bootstrap that holds nothing is no word that the handle is free while this device carries a chain claiming it, so "it may be minted" is never said over a held chain (2026-12-30; the 2026-11-10 fork, fgtw held.rs `ensure_member_held`).
        let held = self.held.borrow().get(&hp).cloned();
        let a = fgtw::attest::attest_verdict(&hp, &self.me, held.as_ref(), &[], answer);
        let member = matches!(a, A::Member);
        let v = match a {
            A::Member => {
                // fgtw.org's chain when it answered with one, else the held chain that made this a member.
                let chain = match &fetched {
                    Ok(Some(b)) => Some(b),
                    _ => held.as_ref(),
                };
                if let Some(bytes) = chain.and_then(|b| b.to_vsf_bytes().ok()) {
                    self.hold_chain(&bytes);
                }
                self.recover_key();
                V_JOIN
            }
            A::JoinOurs => V_JOIN,
            A::WrongFleet => V_WRONG,
            A::Fresh => if heard { V_JOIN } else { V_FRESH },
            A::Unreachable | A::Unverifiable(_) => if heard { V_JOIN } else { V_UNREACHABLE },
        };
        // A device that is no member here: is it another identity's? fgtw.org's registry answers (`device_owner_get`, never whose) before the screen offers to mint or shows join words. Unanswered, the verdict stands: the genesis and the binding request meet the same gate at the seed.
        let owned = if !member && matches!(v, V_FRESH | V_JOIN) {
            self.owner_asked = true;
            let t2 = self.seed();
            let r = fgtw::client::device_owned_elsewhere(&t2, &self.me, &hp);
            self.log.put(match &r {
                Ok(true) => b"fgtw: owner: fgtw.org says another identity holds this device".as_slice(),
                Ok(false) => b"fgtw: owner: fgtw.org says no other identity holds this device",
                Err(_) => b"fgtw: owner: no answer: ",
            });
            if let Err(e) = &r {
                self.log.put(e.as_bytes());
            }
            self.log.line();
            r == Ok(true)
        } else {
            false
        };
        let v = if owned { V_OWNED } else { v };
        // A member is this identity's own: nothing to ask.
        if member {
            self.owner_asked = true;
        }
        if v != self.verdict {
            self.log.put(match v {
                V_JOIN if self.bound => b"fgtw: this device is a member of the identity's fleet".as_slice(),
                V_JOIN if held.is_some() && !matches!(fetched, Ok(Some(_))) => b"fgtw: fgtw.org gave no chain for this handle, and a chain held here claims it: no mint; waiting to be added from one of its devices",
                V_JOIN => b"fgtw: this identity has a fleet: waiting to be added from one of its devices",
                V_FRESH => b"fgtw: fgtw.org holds no chain for this handle and no fleet device is heard: it may be minted",
                V_WRONG => b"fgtw: fgtw.org's chain for this handle claims another slot",
                V_OWNED => b"fgtw: fgtw.org says this device belongs to another identity's fleet: no mint, no words",
                _ => b"fgtw: neither a fleet device nor fgtw.org answers: no verdict (GREY)",
            });
            self.log.line();
        }
        self.verdict = v;
    }

    /// Whether any identity holds this device, asked of fgtw.org's registry before a handle is typed, so the attest screen does not call a wiped device unbound while an identity still holds it (owner, 2026-12-16).
    /// WHY a handle proof of zeros: the registry's question is "held by an identity other than this one" (`device_owner_get`), and a proof is a BLAKE3 output, so zeros are no identity's; the answer is then "held by any".
    /// fgtw.org, not a peer: no device here keeps a copy of the phonebook yet, and only a member of the holding fleet could answer otherwise.
    fn holder_ask(&mut self) {
        self.holder_asked = true;
        fgtw::set_clock(eagle());
        let t = self.seed();
        let r = fgtw::client::device_owned_elsewhere(&t, &self.me, &[0u8; 32]);
        self.log.put(match &r {
            Ok(true) => b"fgtw: held: fgtw.org says an identity holds this device".as_slice(),
            Ok(false) => b"fgtw: held: fgtw.org says no identity holds this device",
            Err(_) => b"fgtw: held: fgtw.org gave no answer: ",
        });
        if let Err(e) = &r {
            self.log.put(e.as_bytes());
        }
        self.log.line();
        self.holder = match r {
            Ok(true) => 2,
            Ok(false) => 1,
            Err(_) => 0,
        };
        self.watch_ring();
    }

    /// Whether another identity holds this device, asked of fgtw.org's registry for a join the lookup did not make (a fleet device of the typed identity beaconed on this network, `on_beacon`, so fgtw.org was never asked).
    /// Owned elsewhere: the verdict is `V_OWNED`, as the lookup's own question makes it, and nothing of a join is offered.
    /// Unanswered: the join stands, and the fleet's own add and fgtw.org's registry refuse it later (`registry_step`).
    fn owner_ask(&mut self) {
        let Some(hp) = self.hp else { return };
        self.owner_asked = true;
        fgtw::set_clock(eagle());
        let t = self.seed();
        let r = fgtw::client::device_owned_elsewhere(&t, &self.me, &hp);
        self.log.put(match &r {
            Ok(true) => b"fgtw: owner: a fleet device of this identity is heard, and fgtw.org says another identity holds this device: no join".as_slice(),
            Ok(false) => b"fgtw: owner: a fleet device of this identity is heard, and fgtw.org says no other identity holds this device",
            Err(_) => b"fgtw: owner: a fleet device of this identity is heard; fgtw.org gave no answer: ",
        });
        if let Err(e) = &r {
            self.log.put(e.as_bytes());
        }
        self.log.line();
        if r == Ok(true) && !self.bound {
            self.request_frame.clear();
            self.request_t = 0;
            self.request = None;
            self.join_confirmed = false;
            self.radios(None);
            self.verdict = V_OWNED;
        }
    }

    /// Whether the chain held for `hp` folds with this device a member in it (fgtw `MembershipBlob::is_member`), folded once for each chain held and not at every pass.
    /// Measured on husky 2026-12-28: the loop's pass folded the held chain three times (here for the Declare and the phonebook, and for be you's readiness), each fold verifying every op's signatures, 37 to 57 ms a fold, at up to four passes a second.
    /// The answer is kept under a hash over every op's own hash (`chain_hash`, which covers the op's content and each signature), so any other chain, a shorter or longer one or one with a single byte changed, is folded anew.
    fn member_held(&self, hp: &[u8; 32]) -> bool {
        let held = self.held.borrow();
        let Some(chain) = held.get(hp) else { return false };
        let mut h = blake3::Hasher::new();
        for op in &chain.ops {
            h.update(&op.chain_hash());
        }
        let all = *h.finalize().as_bytes();
        if let Some((p, me, a, m)) = self.member_memo.get() {
            if p == *hp && me == self.me && a == all {
                return m;
            }
        }
        let m = chain.is_member(&self.me);
        self.member_memo.set(Some((*hp, self.me, all, m)));
        m
    }

    /// The chain held here put back at fgtw.org when fgtw.org holds none for this identity (fgtw held.rs `ensure_member_held`'s rule of 2026-11-10, which Photon follows at each launch): a bootstrap that lost the record, or was emptied, is not the identity's end while a member carries its chain.
    /// Written out here and not made by that call: its last arm founds a genesis, and nothing at an edge may reach one.
    /// A different genesis at fgtw.org is said and left alone: the chain held here is the pin.
    /// The fan-out is not put back: fgtw has no rule for that yet (a member without it meeting an empty bootstrap is the open case).
    /// When: once fgtw.org has answered for the chain as it stands, not again until the chain held changes or the service starts anew; until it answers, one try at each change of INFO's flags while bound with a route, never on a clock.
    fn put_back_step(&mut self, fl: u8) {
        if !self.bound || fl & 3 == 0 || eagle() == 0 {
            return;
        }
        let Some(hp) = self.hp else { return };
        if !self.member_held(&hp) {
            return;
        }
        let Some(chain) = self.held.borrow().get(&hp).cloned() else { return };
        let ops = chain.ops.len();
        let edge = Some((fl & announce::FLAGS, ops));
        if self.put_back_answered == Some(ops) || edge == self.put_back_tried {
            return;
        }
        self.put_back_tried = edge;
        fgtw::set_clock(eagle());
        let (theirs, put, ip) = {
            let s = self.seed();
            let theirs = fgtw::client::fetch(&s, &hp);
            let put = matches!(theirs, Ok(None)).then(|| fgtw::client::publish(&s, &chain));
            (theirs, put, s.ip.get())
        };
        self.seed_ip = ip;
        match (&theirs, &put) {
            (Ok(None), Some(Ok(()))) => {
                self.put_back_answered = Some(ops);
                self.log.put(b"fgtw: fgtw.org held no chain for this identity: the chain held here was put back, ");
                self.log.dec(ops as u64);
                self.log.put(b" op(s), never a new genesis");
                self.log.line();
            }
            (Ok(None), Some(Err(e))) => {
                self.log.put(b"fgtw: fgtw.org holds no chain for this identity and did not take the one held here: ");
                self.log.put(e.as_bytes());
                self.log.line();
            }
            (Ok(Some(c)), _) => {
                self.put_back_answered = Some(ops);
                if c.genesis_hash() != chain.genesis_hash() {
                    self.log.put(b"fgtw: SECURITY: fgtw.org holds a different genesis for this handle than the chain held here: not adopted, nothing written");
                    self.log.line();
                }
            }
            _ => {}
        }
    }

    /// This device's Declare (fgtw `held::declare_device_held`, as Photon declares at each launch, photon fleet.rs `declare_device`): its key bundle and its anchor written to its fleet's chain where the chain does not hold them yet.
    /// The fleet's move to the Spirix lattice scheme rides on it: once fgtw's switch is thrown (`fgtw::pq::LATTICE_MOVE`) the bundle declared is the Spirix one, signed by that bundle itself (join.rs `DeviceKeys::declares`), and adopting the chain that carries it turns the keys over (`note_members`).
    /// With the switch off a device the chain already knows by its Falcon bundle and its anchor has nothing to declare, and nothing is sent.
    /// When: at an edge alone, as `announce_step`: a change of INFO's flags or of the chain held, while bound with a route to fgtw.org. A try that fails is made again at the next edge.
    fn declare_step(&mut self, fl: u8) {
        if !self.bound || fl & 3 == 0 || eagle() == 0 {
            return;
        }
        let Some(hp) = self.hp else { return };
        if !self.member_held(&hp) {
            return;
        }
        let Some(ops) = self.held.borrow().get(&hp).map(|c| c.ops.len()) else { return };
        let edge = Some((fl & announce::FLAGS, ops));
        if edge == self.declare_seen {
            return;
        }
        self.declare_seen = edge;
        let Some(chain) = self.held.borrow().get(&hp).cloned() else { return };
        use fgtw::pq::FleetSigner as _;
        let (plate, kind, want) = {
            let signer = self.keys.declares();
            let (plate, kind) = signer.hardware();
            (plate, kind, signer.bundle().map(|b| b.mask()).unwrap_or(fgtw::fleet::scheme::MASK_BASE))
        };
        // What fgtw's Declare checks before it writes, read here off the held chain so a device with nothing to declare sends nothing.
        let plate_known = (plate.is_none() || chain.declared_plate(&self.me) == plate) && (kind == fgtw::fleet::plate::UNSTATED || chain.declared_plate_kind(&self.me) == kind);
        if fgtw::fleet::scheme::settled(chain.declared_mask(&self.me), want) && plate_known {
            return;
        }
        fgtw::set_clock(eagle());
        // On the X3, as every signature with this device's member key is made (`binding_make`).
        ferros_sys::pin(ferros_sys::CORES_BIG);
        let (r, ip) = {
            let s = self.seed();
            let r = fgtw::held::declare_device_held(&s, &self.held, &self.keys.declares(), &hp, plate, kind);
            (r, s.ip.get())
        };
        ferros_sys::pin(0);
        self.seed_ip = ip;
        match r {
            Ok(()) => {
                self.log.put(b"fgtw: declare: this device's bundle and anchor are on its fleet's chain");
                self.log.line();
                // The chain as it now stands, adopted and kept: the turn of the keys is taken there.
                self.refresh_chain();
            }
            Err(e) => {
                self.log.put(b"fgtw: declare: not written: ");
                self.log.put(e.as_bytes());
                self.log.line();
            }
        }
    }

    /// This device's addresses published to fgtw.org's phonebook as one signed set (fgtw::phonebook `DeviceAddressSet`; docs/FLEET-SESSION.md "What ferros lacks", item 0), so a device of the fleet that is not on this network can find where this one is.
    /// The rule: only a device bound to its identity's fleet, with that identity's roots in hand, publishes. An unbound device, or one with no identity in hand (locked, or no handle typed), publishes nothing, and that is no error: the record names the handle proof, which a locked device does not hold, and the worker holds a member's record to its fleet's floor.
    /// When: at an edge alone, never on a clock. The edges are the device becoming bound with roots, Eagle time becoming known, the fleet's chain coming to hand, and a change of INFO's flags as `ip`'s watch says them (`net_watch`: a route of either family coming or going, the cellular call, the person). A set the same as the one last published is not sent again.
    /// What the watch does not ring for: an address that changes while the flags stay as they were (see the doc). That change is not published until the next edge.
    /// Signed by this device's own keys and no other (`self.keys`, rooted in the ira: Ed25519, with Falcon-512 and SLH-DSA beside it when the fleet's chain says this device declared them, `declared_mask`). The identity's seed and the fleet key sign nothing here.
    /// No timer (owner, 2026-12-16: "drop"): a try that fails, fgtw.org not answering say, is made again at the next edge and not before.
    fn announce_step(&mut self, fl: u8) {
        let ready = self.bound && self.hp.is_some();
        let stamp = eagle();
        let member = self.hp.is_some_and(|hp| self.member_held(&hp));
        self.announce.follow((ready, fl & announce::FLAGS, stamp != 0, member));
        // Nothing owed, no fleet to publish under, or no route to fgtw.org: the edge that changes any of them comes back here.
        if !ready || fl & 3 == 0 || !self.announce.due {
            return;
        }
        let Some(hp) = self.hp else { return };
        // Whatever this try comes to, the next is at the next edge.
        self.announce.due = false;
        // A set stamped zero would be refused as stale by every later one's guard, and a reader could not order it.
        if stamp == 0 {
                self.log.put(b"fgtw: phonebook: no Eagle time yet: this device's address set waits");
                self.log.line();
            return;
        }
        let Some(info) = self.udp.info() else {
                self.log.put(b"fgtw: phonebook: ip gave no addresses: this device's address set waits");
                self.log.line();
            return;
        };
        let entries = announce::entries(&info, join::PORT, stamp);
        if self.announce.published.as_ref().is_some_and(|p| announce::same_set(p, &entries)) {
            self.announce.due = false;
            return;
        }
        // Nothing another device could reach (a CLAT address alone, say): no set is sent, and the one fgtw.org holds stands until the next edge.
        if entries.is_empty() {
            self.announce.due = false;
            self.log.put(b"fgtw: phonebook: this device has no address another device could reach: nothing published");
            self.log.line();
            return;
        }
        // The schemes the fleet's chain knows this device signs with: the worker refuses a member's record signed below its fleet's floor.
        // The chain held for this identity, with this device a member in it (as facets.rs `member_chain` reads it).
        let Some(chain) = self.held.borrow().get(&hp).cloned().filter(|_| member) else {
                self.log.put(b"fgtw: phonebook: the fleet's chain is not held: this device's address set waits");
                self.log.line();
            return;
        };
        let mask = chain.declared_mask(&self.me);
        fgtw::set_clock(stamp);
        // On the X3, as every signature with this device's member key is made (`binding_make`): SLH-DSA-128s takes seconds on a worker.
        ferros_sys::pin(ferros_sys::CORES_BIG);
        let (rec, eggs, set) = fgtw::phonebook::Record::sign_device_address_set(&self.keys, mask, &hp, &entries, stamp);
        ferros_sys::pin(0);
        // The request Photon sends (fgtw::client `pb_put_doc`): a complete VSF document, one section `pb_put`, fields `rec`, `eggs`, `set`.
        use fgtw::client::FgtwTransport as _;
        let (r, ip) = {
            let s = self.seed();
            let r = fgtw::client::pb_put_doc(&rec, &eggs, Some(&set)).and_then(|doc| s.post(doc));
            (r, s.ip.get())
        };
        self.seed_ip = ip;
        // The answer as fgtw reads it (`pb_answer`): the worker's `error` section with its reason and its detail, else stored (the worker's `pb_ok`) when the transport says the exchange went well.
        // WHY the range: the status is the far end's word, and one outside it with no document of the worker's is some other server's answer.
        let r = r.and_then(|a| match fgtw::client::error_frame(&a.body) {
            Some(refusal) => Ok(Some(refusal)),
            None if (200..300).contains(&a.status) => Ok(None),
            None => Err(alloc::format!("fgtw.org answered A#{} with no document of the worker's", a.status)),
        });
        match r {
            Ok(None) => {
                self.log.put(b"fgtw: phonebook: this device's address set published (A#");
                self.log.dec(entries.len() as u64);
                self.log.put(b" addresses)");
                self.log.line();
                self.announce.published = Some(entries);
            }
            // No answer, or one that was not the worker's: tried again at the next edge.
            Err(e) => {
                self.log.put(b"fgtw: phonebook: this device's address set not published: ");
                self.log.put(e.as_bytes());
                self.log.line();
            }
            // The worker's refusal by its reason (`stale`, `bad_signature`, `bad_record`): the same bytes would be refused again, so nothing is tried before the next edge.
            // `stale` says fgtw.org holds a set of this device stamped at or after this one: this device's clock stood behind the one it published by.
            Ok(Some((reason, detail))) => {
                self.log.put(if reason == "stale" { b"fgtw: phonebook: fgtw.org holds a set of this device stamped later than this one: not published: ".as_slice() } else { b"fgtw: phonebook: fgtw.org refused this device's address set: " });
                self.log.put(reason.as_bytes());
                self.log.put(b": ");
                self.log.put(detail.as_bytes());
                self.log.line();
                self.announce.published = None;
                self.announce.due = false;
            }
        }
    }

    /// Mint this identity (the attest screen asks, after the permanence warning and the retype), only on a fresh verdict: fgtw's `ensure_member` (genesis signed by this device and the identity, published, fetched back: the seed's slot settles on one genesis, and only a chain naming this device counts), then the fleet key, founded by this device as the only member (`mint_fleet_key`, from the kernel's entropy). Returns 0 minted, 2 not fresh, 3 the kernel gave no anchor key, 4 another genesis won the handle (it has a fleet now), 5 the seed refused or did not answer.
    fn mint(&mut self) -> u8 {
        let (Some(hp), Some(seed)) = (self.hp, self.identity_seed) else { return 1 };
        if self.verdict != V_FRESH {
            return 2;
        }
        // Never a genesis over a chain held for this handle, whatever the verdict was when it was reached (a sibling's chain can come to hand after it): as not fresh.
        if self.held.borrow().get(&hp).is_some() {
            self.log.put(b"fgtw: NOT minted: a chain is held here for this handle");
            self.log.line();
            return 2;
        }
        fgtw::set_clock(eagle());
        let t = self.seed();
        // The founding device states its anchor (photon docs/identity-anchor.md rule 0: to mint, the founding device must be an anchor): the kernel's key, of the ferros kind.
        // With none (a kernel from before the op) nothing is minted: a genesis with no anchor is the one the root will refuse, and it cannot be taken back.
        let Some(anchor) = ferros_sys::anchor(cap(self.log.grants, S_UNLOCK)) else {
            self.log.put(b"fgtw: NOT minted: the kernel gave no anchor key (a kernel from before the anchor), and an identity is not founded without one");
            self.log.line();
            return 3;
        };
        let member = fgtw::client::ensure_member_plated(&t, &self.keys, &hp, &seed, Some(anchor), fgtw::fleet::plate::FERROS);
        let (chain, key) = match &member {
            Ok(()) => {
                fgtw::set_clock(eagle());
                let chain = fgtw::client::fetch(&t, &hp).ok().flatten().and_then(|b| b.to_vsf_bytes().ok());
                fgtw::set_clock(eagle());
                (chain, fgtw::client::mint_fleet_key(&t, &hp, &self.keys, &[self.me], &seed))
            }
            Err(_) => (None, Err(alloc::string::String::new())),
        };
        self.seed_ip = t.ip.get();
        match member {
            Ok(()) => {
                if let Some(c) = chain {
                    self.hold_chain(&c);
                }
                self.log.put(b"fgtw: MINTED: this device is the identity's first member");
                self.log.line();
                match key {
                    Ok((rev, k)) => {
                        self.fleet_key = Some(k);
                        self.fleet_rev = rev;
                        self.persist_secret(ferros_kept::secret::Kind::FleetKey, b"fleet_key", &k);
                        self.log.put(b"fgtw: the fleet key is founded and ours");
                    }
                    Err(e) => {
                        self.log.put(b"fgtw: the fleet key was not founded: ");
                        self.log.put(e.as_bytes());
                    }
                }
                self.log.line();
                0
            }
            Err(e) if e.contains("not in the fleet") => {
                self.verdict = V_JOIN;
                4
            }
            Err(e) if e.contains("another identity's fleet") => {
                self.log.put(b"fgtw: the genesis was refused: this device belongs to another identity's fleet");
                self.log.line();
                self.verdict = V_OWNED;
                5
            }
            Err(e) => {
                self.log.put(b"fgtw: the genesis did not land: ");
                self.log.put(e.as_bytes());
                self.log.line();
                5
            }
        }
    }

    /// Op 32: the join confirmed by this device's person (`on`), or withdrawn. Nothing of a join leaves the device before the confirmation (owner, 2026-11-22: "Nothing is announced on a typed handle alone"); see `join_confirmed`.
    fn confirm_join(&mut self, on: bool) -> u8 {
        if !on {
            if self.join_confirmed && !self.bound {
                self.join_confirmed = false;
                self.request_frame.clear();
                self.request_t = 0;
                self.request = None;
                self.registry_asked = false;
                self.select_waiting = None;
                self.selected_by = None;
                self.radios(None);
                self.log.put(b"fgtw: the join withdrawn on this device: the binding request dropped");
                self.log.line();
            }
            return 0;
        }
        if self.hp.is_none() || self.bound || self.depart_asking() || self.verdict != V_JOIN {
            return 1;
        }
        if !self.join_confirmed {
            self.join_confirmed = true;
            // The words said on the console at once, as at a fresh request.
            self.last_words_us = 0;
            self.log.put(b"fgtw: the person confirmed the join on this device: the binding request goes out");
            self.log.line();
        }
        0
    }

    /// fgtw.org's registry, the last rung (owner's HARD rule, 2026-11-18: peers first, fgtw.org only when no LAN broadcast is heard and no WAN peer answers): the request in hand posted once its stamp is not yet posted and either the person asked for the words (op 32 [2]) or the wait after the mint is over with no fleet device heard on this network in the last two minutes (as the pings count them). ferros has no WAN peer path yet, so no peer can answer there.
    fn registry_step(&mut self) {
        if self.bound || self.request_t == 0 || self.request_posted == self.request_t {
            return;
        }
        let t = now_us();
        let heard = self.sponsors.iter().any(|s| t - s.heard_us < 120_000_000);
        if !self.registry_asked && (t < self.registry_due_us || heard) {
            return;
        }
        let (Some(req), Some(hp)) = (self.request.clone(), self.hp) else { return };
        self.request_posted = self.request_t;
        self.log.put(if self.registry_asked { b"fgtw: the words asked for: the binding request to fgtw.org too" } else { b"fgtw: no fleet device heard on this network: the binding request to fgtw.org, the last rung" });
        self.log.line();
        match self.post_request(&req, &hp) {
            Ok(()) => self.log.put(b"fgtw: binding request posted to fgtw.org"),
            // fgtw.org's registry has this device's key in another identity's fleet (its device → owner index): a final answer, not a failed post (owner, 2026-11-09, "Ira is bound": a released 8a showed join words for a second handle). The request is dropped, so no words, no LAN copy and no tap; the device stays its owner's until that fleet lets it go (a departure to a new owner releases the claim).
            Err(e) if e.starts_with("device_owned") => {
                self.log.put(b"fgtw: binding request refused by fgtw.org: this device belongs to another identity's fleet");
                self.request_frame.clear();
                self.request_t = 0;
                self.request = None;
                self.radios(None);
                self.verdict = V_OWNED;
            }
            Err(e) => {
                self.log.put(b"fgtw: binding request not posted to fgtw.org: ");
                self.log.put(e.as_bytes());
            }
        }
        self.log.line();
    }

    /// Op 32 [2]: the person on this device asked for the words ("Not in range? Show words to copy/paste or dictate"), the explicit edge on which fgtw.org's registry gets the request at once (`registry_step`), for a fleet device not in range to find it by them. [0] taken, [1] no confirmed join here.
    fn registry_ask(&mut self) -> u8 {
        if !self.join_confirmed || self.bound {
            return 1;
        }
        self.registry_asked = true;
        0
    }

    /// Mint (or re-mint) this device's binding request.
    fn mint_request(&mut self) {
        let (Some(seed), Some(hp)) = (self.identity_seed, self.hp) else { return };
        let t = eagle();
        let t0 = now();
        self.log.put(b"fgtw: minting the binding request");
        self.log.line();
        // The tap's secret: 32 fresh bytes per request, committed to in the request (`nh`, fgtw::pair::nfc_secret_hash over this device and stamp) so a sponsor that reads S off the tap knows which candidate it touched. Outside the consent bytes: the signature over the frame covers it.
        // On the X3, as the attest screen makes the handle proof: two SLH-DSA-128s signatures (the request's consent and its envelope, fgtw::protocol) took 15.3 s on the A715 workers (2026-11-04), while the person waited for the words. Pinned for the signing only.
        ferros_sys::pin(ferros_sys::CORES_BIG);
        ferros_sys::sleep_until(now() + ferros_sys::freq() / 1000);
        let mut s = [0u8; 32];
        kernel_entropy(&mut s);
        // The request states this device's anchor under both signatures (photon docs/identity-anchor.md): the kernel's key, of the ferros kind. A kernel from before the op states none, as every request did until now; any device may join, anchor or not.
        let req = match ferros_sys::anchor(cap(self.log.grants, S_UNLOCK)) {
            Some(anchor) => fgtw::protocol::bind_request_plated(&self.keys, &seed, &hp, t, &s, Some(anchor), fgtw::fleet::plate::FERROS),
            None => join::bind_request(&self.keys, &seed, &hp, t, &s),
        };
        let framed = join::bind_req(&req, &hp, &self.keys, t);
        ferros_sys::pin(0);
        let ms = ferros_sys::us_since(t0) / 1000;
        match framed {
            Ok(f) => {
                self.request_t = t;
                self.request_frame = f;
                self.radios(Some((&s, &fgtw::pair::beacon_id(&hp, &self.me, t))));
                self.log.put(b"fgtw: binding request minted (");
                self.log.dec(self.request_frame.len() as u64);
                self.log.put(b" B) in ");
                self.log.dec(ms);
                self.log.put(b" ms; stack used ");
                self.log.dec(stack_used() as u64 / 1024);
                self.log.put(b" KiB of ");
                self.log.dec(STACK_BYTES as u64 / 1024);
                self.log.line();
                // fgtw.org's registry is the last rung (owner's HARD rule: peers first): not posted here. The request goes to the fleet's devices on this network (each heard beaconing is handed it, `on_beacon`) and out over NFC and BLE; `registry_step` posts it only when no fleet device has been heard here by `registry_due_us`, or when the person asks for the words.
                // Until 2026-11-22 every request was posted at once, so a sponsor this device could not hear on the LAN could still match it by BLE or words (2026-11-04, owner: "does not register"); a BLE-only add now needs the request carried over BLE or NFC itself, not built yet.
                self.request = Some(req);
                self.registry_due_us = now_us() + REGISTRY_WAIT_US;
            }
            Err(e) => {
                self.log.put(b"fgtw: binding request failed: ");
                self.log.put(e.as_bytes());
                self.log.line();
            }
        }
    }

    /// Post an already-built binding request to fgtw.org's registry: the `bindreq_put` body field for field, as the app's `bindreq_post` builds it (photon src/network/fgtw/fleet.rs), so the registry copy and the LAN copy are one request with one stamp (the BLE beacon's too). `device_owned` is the registry's one-owner verdict; any other error is the seed not answering, and the LAN copy still goes.
    fn post_request(&self, req: &fgtw::fleet::BindRequest, hp: &[u8; 32]) -> Result<(), alloc::string::String> {
        use alloc::string::ToString;
        let mut section = vsf::VsfSection::new("bindreq_put");
        section.add_field("hp", vsf::VsfType::hP(hp.to_vec()));
        section.add_field("dk", vsf::VsfType::ke(req.device_pubkey.to_vec()));
        section.add_field("t", vsf::VsfType::e(vsf::types::EtType::e6(req.t)));
        section.add_field("ds", vsf::VsfType::ge(fgtw::pq::eggs_to_bytes(&req.device_sig)));
        section.add_field("is", vsf::VsfType::ge(req.identity_sig.clone()));
        if let Some(b) = &req.bundle {
            section.add_field("kb", vsf::VsfType::ge(b.to_bytes()));
        }
        if let Some(p) = &req.plate {
            // A ferros anchor is a key and rides as one; a plate is a hash (fgtw protocol.rs `bind_req`, client.rs: the marker must agree with the kind or the request is malformed).
            section.add_field("pl", if req.plate_kind == fgtw::fleet::plate::FERROS { vsf::VsfType::ke(p.to_vec()) } else { vsf::VsfType::hb(p.to_vec()) });
        }
        if req.plate_kind != fgtw::fleet::plate::UNSTATED {
            section.add_field("pk", vsf::VsfType::u(req.plate_kind as usize, false));
        }
        section.add_field("nh", vsf::VsfType::hb(req.nfc_hash.to_vec()));
        let body = vsf::VsfBuilder::new().creation_time_oscillations(eagle()).add_section_direct(section).build().map_err(|e| alloc::format!("bindreq_put build: {e}"))?;
        let resp = fgtw::client::FgtwTransport::post(&self.seed(), body)?;
        if fgtw::client::is_error(&resp.body, "device_owned") {
            return Err("device_owned: this device is still in another identity's fleet".to_string());
        }
        if let Some((reason, detail)) = fgtw::client::error_frame(&resp.body) {
            return Err(alloc::format!("{reason}: {detail}"));
        }
        if !(200..300).contains(&resp.status) {
            return Err(alloc::format!("HTTP {}", resp.status));
        }
        Ok(())
    }

    /// A frame on 4383 after PT: presence first (wire), then the envelope frames (join).
    fn on_frame(&mut self, from: Addr, bytes: &[u8], via_transfer: bool) {
        let t = now_us();
        match wire::parse(bytes) {
            Some(Frame::Ping { key, ask, .. }) => {
                // Answer every ping with a tail-less pong echoing what it asked with: a device that knows us takes it as presence, one that does not drops it.
                let pong = wire::pong(self.keys.keypair(), eagle(), &ask, None);
                self.udp.send(&from, join::PORT, &pong);
                if let Some(s) = self.sponsors.iter_mut().find(|s| s.key == key) {
                    s.addr = from;
                    s.heard_us = t;
                    // A fleet device pinging us is reachable: handed whatever departure frame or fan-out it has not taken.
                    self.reachable(key);
                }
                return;
            }
            Some(Frame::Pong { key, ask, .. }) => {
                // A pong answers a ping of ours only by echoing what that ping asked with (this round's or the one before): a member's older pong said again is no presence.
                if !self.asked.contains(&ask) {
                    return;
                }
                if let Some(i) = self.sponsors.iter().position(|s| s.key == key) {
                    let s = &mut self.sponsors[i];
                    s.heard_us = t;
                    if !s.online {
                        s.online = true;
                        self.log.put(b"fgtw: fleet device ");
                        self.log.fp(&key);
                        self.log.put(b" answers our pings");
                        self.log.line();
                        self.space_wake(b"a fleet device answers our pings");
                    }
                    // A departure frame or fan-out it has not taken yet (its hand-off given up on, or never made): handed now that it answers.
                    self.reachable(key);
                }
                return;
            }
            Some(Frame::PtAck { .. }) => return,
            // A beacon on the frame port (the app broadcasts its pt_disc there too).
            Some(Frame::Other(ref name)) if name == "pt_disc" => {
                self.on_beacon(from, bytes);
                return;
            }
            Some(Frame::Other(ref name)) if name == "msg" || name == "ack" => {
                self.log.put(b"fgtw: a photon arrived - not read here (messages are the Photon app's)");
                self.log.line();
                return;
            }
            // A document of the fleet session (session.rs): the transport's acknowledgement as for every reliable frame, then the session's own step.
            Some(Frame::Other(ref name)) if ferros_session::wire::kind_of(name).is_some() => {
                if !via_transfer {
                    let ack = pt::packet_ack(eagle(), bytes);
                    self.udp.send(&from, join::PORT, &ack);
                }
                self.session_frame(from, bytes);
                return;
            }
            Some(Frame::Other(_)) | None => {}
        }
        // An envelope frame: acknowledged at the transport like every reliable frame the app takes in (not when it came as a transfer, whose DONE already said so).
        let parsed = join::parse_frame(bytes);
        if !via_transfer {
            let ack = pt::packet_ack(eagle(), bytes);
            self.udp.send(&from, join::PORT, &ack);
        }
        // A frame signed by a member of our fleet: its address learnt, and it is reachable (handed whatever departure frame or fan-out it has not taken).
        if let Ok((_, signer)) = &parsed {
            if self.bound && *signer != self.me && self.members.contains(signer) {
                self.learn(*signer, from);
                self.reachable(*signer);
            }
        }
        match parsed {
            Ok((Inbound::FleetResp { hp, chain }, signer)) => {
                let (Some(our_hp), Some(seed)) = (self.hp, self.identity_seed) else { return };
                if hp != our_hp {
                    return;
                }
                match join::adopt_chain(&hp, &seed, &self.me, &chain) {
                    Ok((blob, bound)) => {
                        self.log.put(b"fgtw: our fleet's chain from ");
                        self.log.fp(&signer);
                        self.log.put(b" - ");
                        self.log.dec(blob.ops.len() as u64);
                        self.log.put(if bound { b" op(s), THIS DEVICE IS BOUND" } else { b" op(s), not bound yet" });
                        self.log.line();
                        self.keep_chain(&chain);
                        if bound && !self.bound {
                            self.became_bound();
                        }
                        // Not bound yet: the members a sponsor's select is checked against, and a select that came first checked now.
                        if !bound {
                            if let Ok(m) = blob.fold() {
                                self.offered = m;
                            }
                            if let Some(s) = self.select_waiting.take() {
                                self.select_from(s);
                            }
                        }
                        // A chain for our handle from a device of FGTW: the identity has a fleet, whatever fgtw.org would say.
                        if !bound && matches!(self.verdict, V_LOOKING | V_FRESH | V_UNREACHABLE) {
                            self.hold_chain(&chain);
                            self.verdict = V_JOIN;
                        }
                        // The departure machine's fold: a member's request settled, or ours complete once this device is not in it. The add machine's too.
                        self.depart_fold(&blob);
                        self.add_fold(&blob);
                    }
                    Err(e) => {
                        self.log.put(b"fgtw: a chain from ");
                        self.log.fp(&signer);
                        self.log.put(b" was refused: ");
                        self.log.put(e.as_bytes());
                        self.log.line();
                    }
                }
            }
            Ok((Inbound::FanoutResp { hp, blob }, signer)) => {
                let (Some(our_hp), Some(seed)) = (self.hp, self.identity_seed) else { return };
                if hp != our_hp {
                    return;
                }
                match join::open_fanout(&hp, &blob, &self.keys, &seed) {
                    Ok(Some((revision, mut key))) => {
                        let new = self.fleet_key != Some(key);
                        // A new key is taken only from a member of the chain held here, and only newer than the key held: a device locked out still has the identity seed, so it could wrap a key of its own to this device and hand it over, or hand back the fan-out from before the lock (the shrink of 2026-11-22). A device joining holds no chain yet and takes its sponsor's.
                        let refused: Option<&[u8]> = if !new {
                            None
                        } else if self.bound && (!self.fleet_members().contains(&signer) || self.fleet_locked().contains(&signer)) {
                            Some(b" - REFUSED: its sender is not a live member of the chain held here")
                        } else if self.fleet_key.is_some() && revision <= self.key_floor(&hp) {
                            Some(b" - REFUSED: not newer than the key held here (never back to an older fan-out)")
                        } else if self.fleet_key.is_some() && self.key_floor(&hp) == 0 && self.space.held != Some(fgtw::fanout::fleet_key_fingerprint(&key)) {
                            // No floor known (a key kept on disk, loaded at start, no fan-out seen since): a new key only when it is the one a copy of the space that did not open here is sealed under, as fgtw.org's path takes it (`fanout_check`), so a sibling's older fan-out is never taken back.
                            Some(b" - REFUSED: the revision held here is unknown and no copy here is sealed under this key")
                        } else {
                            None
                        };
                        self.log.put(b"fgtw: fan-out revision ");
                        self.log.dec(revision);
                        self.log.put(b" from ");
                        self.log.fp(&signer);
                        self.log.put(b", key fingerprint ");
                        self.log.fp(&fgtw::fanout::fleet_key_fingerprint(&key));
                        self.log.put(match refused {
                            Some(why) => why,
                            None if new => b" - THE FLEET KEY IS OURS",
                            None => b" - the key we hold",
                        });
                        self.log.line();
                        if !new && revision > self.fleet_rev {
                            self.fleet_rev = revision;
                        }
                        // The fan-out of the key held, kept to answer a sibling's `fanout_req` (`on_fanout_req`); `hold` keeps only a revision at least the held one's.
                        if !new || refused.is_none() {
                            self.held_fan.borrow_mut().hold(&hp, revision, &blob);
                        }
                        if new && refused.is_none() {
                            self.fleet_key = Some(key);
                            self.fleet_rev = revision;
                            self.persist_secret(ferros_kept::secret::Kind::FleetKey, b"fleet_key", &key);
                            // A key that arrives while the Fleet page shows opens the add flow there.
                            self.add_key();
                            // A copy of the space that did not open is asked for again now (the fan-out a sibling answered our `fanout_req` with, or one it handed on its own).
                            self.space_key_moved();
                        }
                        wipe(&mut key);
                    }
                    Ok(None) => {
                        self.log.put(b"fgtw: a fan-out from ");
                        self.log.fp(&signer);
                        self.log.put(b" holds no wrap for us yet");
                        self.log.line();
                    }
                    Err(e) => {
                        self.log.put(b"fgtw: a fan-out was refused: ");
                        self.log.put(e.as_bytes());
                        self.log.line();
                    }
                }
            }
            // A member picked this device (its Fleet page's button or an NFC tap): green, nothing bound. Only for the handle this device is joining and for its own key; anything else is dropped without a word.
            Ok((Inbound::BindSelect { hp, joiner }, signer)) => {
                if self.bound || self.hp != Some(hp) || joiner != self.me {
                    return;
                }
                self.select_from(signer);
            }
            // A newcomer asking this device to add it, and a sibling asking to leave: the sponsor's and the approver's frames (fgtw::sponsor).
            // A newcomer's request reaches the add machine only on a bound device (add.rs): one not in a fleet has nobody to add it to.
            Ok((Inbound::Other(name), _)) if name == "bind_req" => {
                if self.bound {
                    self.add_frame(from, bytes);
                }
            }
            Ok((Inbound::Other(name), _)) if name == "depart_req" || name == "depart_deny" => self.depart_frame(Some(from), bytes),
            // The person's identity space from a sibling (space.rs).
            Ok((Inbound::Other(name), _)) if name == "space_push" => self.on_space_push(from, bytes),
            Ok((Inbound::Other(name), _)) if name == "space_want" => self.on_space_want(from, bytes),
            // The fleet's capsule source (capsule.rs): a sibling asking for a kist's capsule, and the answers to this device's asks.
            Ok((Inbound::Other(name), _)) if name == "capsule_want" => self.on_capsule_want(from, bytes),
            Ok((Inbound::Other(name), _)) if name == "capsule_piece" => self.on_capsule_piece(bytes),
            Ok((Inbound::Other(name), _)) if name == "capsule_none" => self.on_capsule_none(bytes),
            // A sibling asking for our fan-out (fgtw 7785592).
            Ok((Inbound::Other(name), _)) if name == "fanout_req" => self.on_fanout_req(from, bytes),
            // A frame of the Photon app's own (history pages, avatars, the chain sync...): ip hands every datagram on 4383 to both readers, fgtw and Photon, so this service sees a copy of Photon's traffic and Photon answers it. Said once a name a run, not once a frame (2026-11-22: the Pro's console filled with "frame hist_page from 469e79b8 (not handled)", six a second while the desktop paged history to the Photon kist).
            Ok((Inbound::Other(name), signer)) => {
                if !self.unhandled_said.iter().any(|n| *n == name) {
                    // WHY the bound: the names are a peer's, and a peer could send any number of them; past 2^4 a name is said again rather than remembered.
                    if self.unhandled_said.len() < 1 << 4 {
                        self.unhandled_said.push(name.clone());
                    }
                    self.log.put(b"fgtw: frame ");
                    self.log.put(name.as_bytes());
                    self.log.put(b" from ");
                    self.log.fp(&signer);
                    self.log.put(b" (not handled here: the Photon app's, which reads the same port; said once)");
                    self.log.line();
                }
            }
            Err(_) => {}
        }
    }

    /// A select's sender checked: a current member of the chain offered for our handle (its genesis this identity's, folded, so a device locked out or removed is not in it), or of the chain this device holds. Until a chain naming it arrives the select waits (the sponsor pushes the chain first, but the frames may cross).
    fn select_from(&mut self, sender: [u8; 32]) {
        // A select before this device's person confirmed the join is not taken: nothing of this join was sent, so it answers a request from before (one still in fgtw.org's registry from an earlier boot), and the screen must not turn green on it.
        if self.bound || !self.join_confirmed {
            return;
        }
        if !self.offered.contains(&sender) && !self.members.contains(&sender) {
            self.select_waiting = Some(sender);
            return;
        }
        if self.selected_by != Some(sender) {
            self.selected_by = Some(sender);
            self.log.put(b"fgtw: selected by ");
            self.log.fp(&sender);
            self.log.put(b": green, waiting for the new chain and the fleet key");
            self.log.line();
        }
    }

    fn keys_ed(&self) -> ed25519_dalek::SigningKey {
        self.keys.signing_key()
    }

    fn pings(&mut self) {
        let t = now_us();
        let stamp = eagle();
        let ask = wire::ping_ask(&self.me, stamp);
        self.asked = [ask, self.asked[0]];
        let ping = wire::ping(self.keys.keypair(), stamp, &ask);
        let targets: Vec<Addr> = self.sponsors.iter().filter(|s| t.saturating_sub(s.heard_us) < 120_000_000).map(|s| s.addr).collect();
        for a in targets {
            self.udp.send(&a, join::PORT, &ping);
        }
    }

    fn run(&mut self) -> ! {
        let mut buf = alloc::vec![0u8; 2048];
        let mut req_buf = alloc::vec![0u8; CAPSULE_PIECE + (1 << 6)];
        // Open both ports before anything can arrive, and join the app's beacon groups.
        for p in [join::PORT, join::BEACON_PORT] {
            let mut out = [0u8; 32];
            let _ = self.udp.call(&[2, (p >> 8) as u8, p as u8], &mut out);
        }
        let mut v4 = [0u8; 16];
        v4[..4].copy_from_slice(&join::BEACON_V4);
        self.udp.join(4, v4);
        self.udp.join(6, join::BEACON_V6);
        // The identity's lock bell before anything of the identity is read (`load` takes the epoch it belongs to): the kernel writes the epoch now and at every lock.
        if ferros_sys::bell(ferros_sys::BELL_IDENTITY, &ID_BELL) {
            // SAFETY: the watcher's stack, given to it alone, once.
            ferros_sys::thread_spawn(id_watch, unsafe { &mut *ID_STACK.0.get() }, 0);
        } else {
            self.log.put(b"fgtw: no identity lock bell (a kernel from before 2026-11-17): a lock leaves the roots, the fleet key and the person key here until this service ends");
            self.log.line();
        }
        self.read_persist();
        if !self.persist {
            self.forget_disk();
        }
        self.load();
        if self.hp.is_some() {
            self.verdict = V_LOOKING;
        }
        self.show_words();
        // The network watcher (`net_watch`): the ports and the flags rung on `NET_BELL`, not asked every pass.
        // SAFETY: the watcher's stack, given to it alone, once.
        ferros_sys::thread_spawn(net_watch, unsafe { &mut *WATCH_STACK.0.get() }, self.log.grants);
        // The fleet session's kernel gate: its bell and watcher.
        self.session_start();
        loop {
            let t = now_us();
            let mut lap = Lap::new();
            let mut busy = false;
            // The bell's count before this pass looks: a ring while it runs ends the idle wait at once.
            let bell_seen = NET_BELL.load(Ordering::Acquire);
            // The identity locked since the roots in hand were taken: nothing of it is held past this point (`locked_out`).
            // First in the pass, so no step below uses what the lock took away.
            let epoch = ID_BELL.load(Ordering::Acquire);
            if epoch != self.lock_epoch {
                self.locked_out(epoch);
            }
            // Unlock at boot switched since the last pass (the retype gate turns it on in the kernel; the Security page turns it off): the disk follows at once.
            // A changed preference wakes every word wait in the system (kernel `write_pref_all`), the idle wait at the end of this loop among them, so the pass comes with the change.
            self.follow_persist();
            let watch = NET_FLAGS.load(Ordering::Acquire);
            // The ports to read: those the watch named since the last pass, or both every pass without a watch.
            let news = if watch == NO_WATCH { 3 } else { NET_PORTS.swap(0, Ordering::AcqRel) };
            while let Some((from, n)) = if news & 1 != 0 { self.udp.recv(join::PORT, &mut buf) } else { None } {
                busy = true;
                let datagram = buf[..n].to_vec();
                let out = self.pt.receive(from, &datagram, t, eagle());
                self.send_all(out);
                for e in self.pt.take_events() {
                    match e {
                        Event::Frame { from, bytes, signer } => {
                            // A large frame by transfer, said with its size, its sender and the heap after it arrived: what a heap that ran short was holding (2026-11-22, b1136).
                            if let (Some(k), true) = (signer, bytes.len() >= 1 << 16) {
                                self.log.put(b"fgtw: a frame of A#");
                                self.log.dec(bytes.len() as u64);
                                self.log.put(b" bytes by transfer from ");
                                self.log.fp(&k);
                                self.heap_said();
                                self.log.line();
                            }
                            self.on_frame(from, &bytes, signer.is_some())
                        }
                        Event::Refused { from, signer, total, held } => {
                            self.log.put(b"fgtw: a transfer of A#");
                            self.log.dec(total as u64);
                            self.log.put(b" bytes from ");
                            self.log.fp(&signer);
                            self.log.put(b" at ");
                            self.log.addr(&from);
                            self.log.put(b" refused, A#");
                            self.log.dec(held as u64);
                            self.log.put(b" bytes of transfers in flight (A#");
                            self.log.dec(IN_MOST as u64);
                            self.log.put(b" for one, A#");
                            self.log.dec(IN_BUDGET as u64);
                            self.log.put(b" for all)");
                            self.heap_said();
                            self.log.line();
                        }
                        Event::Sent { to, hash, ok } => {
                            if !ok {
                                self.log.put(b"fgtw: a frame to ");
                                self.log.addr(&to);
                                self.log.put(b" was given up on");
                                self.log.line();
                            }
                            // A departure frame given up on is handed again when its device is next heard (the desktop restarted 14 s before one arrived, and with no retry it never saw it, 2026-11-10); one that arrived is not.
                            self.depart_sent(&to, &hash, ok);
                            // The fleet session: its next queued document, and a restart once its answer was taken or given up on.
                            self.session_sent(&hash, ok);
                            // The add machine's sends the same way (a select, the grown fan-out).
                            self.add_sent(&to, &hash, ok);
                            // A `fanout_req` given up on: fgtw.org at once when every one was.
                            self.space_ask_sent(&hash, ok);
                            // A forget or a disconnect of the network joined now, on its way out before the link drops: the map's held call is answered when its last frame has ended.
                            self.space_ahead_sent(&hash, ok);
                            // A `capsule_want` given up on: that device out of the ask, NOBODY at once when every one is.
                            let ended = self.capsules.sent(&to, &hash, ok);
                            self.capsule_nobody(ended);
                        }
                    }
                }
            }
            while let Some((from, n)) = if news & 2 != 0 { self.udp.recv(join::BEACON_PORT, &mut buf) } else { None } {
                busy = true;
                let datagram = buf[..n].to_vec();
                self.on_beacon(from, &datagram);
            }
            let out = self.pt.tick(t, eagle());
            self.send_all(out);
            lap.mark(b"the network");
            // The fleet session: the cable's documents and a device log the kernel built (session.rs).
            busy |= self.session_pass();
            // The facets first (a kist's wait for be you, its be you, its people): answered before anything slow in this pass, and again between the slow steps below (`facets_now`), never held behind them.
            busy |= self.facets_now(&mut lap);
            // The attest screen: the state, or its roots (op 4, 65 bytes).
            // In the arc (the heap is), allocated once before the loop: op 40 carries a capsule's piece (`CAPSULE_PIECE` and its header); 512 bytes held every other call (the longest words entry, 23 voca words of at most 18 letters with spaces).
            let req = &mut req_buf[..];
            let mut tok = [0u8; 32];
            let n = ferros_sys::recv(cap(self.log.grants, S_SERVE), req, &mut tok, true);
            if n != ERR && n != ferros_sys::NOTHING {
                busy = true;
                // WHY the min: `n` is what the caller sent, which may be more than the buffer took.
                let got = (n as usize).min(req.len());
                // The sponsor's and the approver's ops (the Fleet page's add flow and approvals, on fgtw's machines, add.rs and depart.rs): each answers alone, nothing of the state after it. 8 [what] what of the Fleet page is on the glass (0 nothing, 1 the add flow, 2 a departure asked about here alone; `fleet_page`), and [8][1] on a selected device is No → [0]; 9 → the add flow (`add_reply`, addview.rs); 10 [key 8] a row touched → [result]; 11 [words] the words typed so far → the match (`add_words`); 12 Yes on a selected device → [result]; 13 → a departure waiting (`depart_ask_reply`); 14 [1 Approve, 0 Deny] → [result] (depart.rs); 15 [kind] words wanted from the person (0 none, 1 a newcomer's, which also reads fgtw.org's registry once) → [0]; 16 → the words wanted now [kind] (the keyboard's host asks).
                // The identity space (space.rs): 17 → its state for the map (`space_reply`: the generation the map reloads its circles on, this device's deck sync, the first pull done, the facts); 18 [on] this device's deck follows the fleet's or keeps its own → [0 done, 1 not yet: before the first pull].
                // 34: the device's copy of the space changed (the map wrote the deck, the view or the person's list; the stower wrote the list) → [0]. The copy is joined to the space at once, and only then: the doorbell that replaced the join every 4 s (owner, 2026-11-10: "No polling!").
                if n >= 1 && req[0] == 34 {
                    self.space.copy_rang = true;
                    let r = [0u8];
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // The fleet's capsule source (capsule.rs; docs/IDENTITY-SPACE.md "Capsules", source 2), the stower's three calls (36 and 37 are the People page's, facets.rs):
                // 38 [capsule 32][offset u64 LE]: a piece of a kist's capsule from the person's devices heard. Held until one answers → [0][the whole length u64 LE][the bytes], or → [1] when none is heard, every one said none or was given up on, or their time ran out (`capsule::ASK_US`).
                // 39: held until a member asks this device for a capsule → [id u32 LE][capsule 32][offset u64 LE]; a held call answered empty when another takes its place.
                // 40 [id u32 LE][0][the whole length u64 LE][the bytes] the piece for want `id`, or [id u32 LE][1] this device has no such capsule → [0] sent, [1] no such want, [2] not sent (no handle proof, or the frame did not build).
                // WHY the lengths: another process's message, sliced below by fixed offsets.
                if got >= 41 && req[0] == 38 {
                    let mut capsule = [0u8; 32];
                    capsule.copy_from_slice(&req[1..33]);
                    let offset = u64::from_le_bytes(req[33..41].try_into().unwrap());
                    self.capsule_ask(tok, capsule, offset);
                    continue;
                }
                if got >= 1 && req[0] == 39 {
                    let (now, old) = self.capsules.hold(tok);
                    if let Some(r) = now {
                        self.reply(&tok, &r);
                    }
                    if let Some(old) = old {
                        // Empty, from a buffer in the arc (an empty literal's pointer is no address in it).
                        let e = [0u8; 1];
                        self.reply(&old, &e[..0]);
                    }
                    continue;
                }
                if got >= 6 && req[0] == 40 {
                    let id = u32::from_le_bytes(req[1..5].try_into().unwrap());
                    let piece = if req[5] == 0 && got >= 14 { Some((u64::from_le_bytes(req[6..14].try_into().unwrap()), &req[14..got])) } else { None };
                    let r = [self.capsule_answer(id, piece)];
                    self.reply(&tok, &r);
                    continue;
                }
                if n >= 1 && req[0] == 17 {
                    let r = self.space_reply();
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // 49: where a service answers (service.rs `OP`): the newest verified address set of a key's label, read from fgtw.org when none is kept or the asker's addresses all failed.
                if got >= 1 && req[0] == service::OP {
                    let r = self.service_ask(&req[..got]);
                    self.reply(&tok, &r);
                    continue;
                }
                // 48: whether any identity holds this device, as the network answered before a handle was typed (`holder`) → [0 not known, 1 none, 2 one does]. The attest screen's first line.
                if n >= 1 && req[0] == 48 {
                    let r = [self.holder];
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // 21 [count u32 LE]: the doorbell. Answered [count u32 LE] at once when what the Fleet page and the map read (`watch_digest`) has changed since the caller's count, else held and answered the moment it does (`watch_ring`), so no client asks on a timer. At most 8 held: a ninth caller is answered at once with the count it has.
                if n >= 5 && req[0] == 21 {
                    self.watch_count();
                    let theirs = u32::from_le_bytes([req[1], req[2], req[3], req[4]]);
                    if theirs != self.watch_gen || self.watchers.len() >= 8 {
                        let r = self.watch_gen.to_le_bytes();
                        svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    } else {
                        self.watchers.push(tok);
                    }
                    continue;
                }
                // 19: this device's two-word name in the identity's fleet (`device_name_default` of its key under the identity seed), the one the approving device shows for its request; empty before the roots are in (owner, 2026-11-09: "would be nice to know what I'm adding").
                // 20: this device's departure given up (the Fleet page's back, owner 2026-11-09: "pressing back ... should stop me trying to leave"): forgotten here, in the vault and in the space, so no member is asked to approve it. [0] given up, [1] none under way. A member that countersigned it already has published the Remove; nothing here undoes that.
                if n >= 1 && req[0] == 20 {
                    let r = [self.give_up_depart()];
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // 32 [1]: the person on this device confirmed the join (the attest screen's "Yes, I really would like to add this device and this is my identity and not a typo"; owner, 2026-11-22) → [0 taken, 1 nothing to confirm: no roots, bound, leaving, or the identity not found to have a fleet]. The binding request is minted in this same pass of the loop, and with it the join goes out (`join_confirmed`).
                // 32 [0]: the join withdrawn (the attest screen's back) → [0]: the request dropped, the tap secret and the BLE beacon stopped, the beacon under the handle silent again. A copy already handed to a fleet device or posted to fgtw.org lapses there on its own (the registry's five minutes).
                // 32 [2]: the person asked for the words ("Not in range?") → [0 taken, 1 no confirmed join]: the explicit edge on which fgtw.org's registry gets the request at once (`registry_ask`, `registry_step`).
                if n >= 2 && req[0] == 32 {
                    let r = [if req[1] == 2 { self.registry_ask() } else { self.confirm_join(req[1] != 0) }];
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // 33: remove this device (remove.rs; owner, 2026-11-22: press remove, type the handle, unbind), [33][0][the typed handle's seed 32][its memory-hard proof 32] from the attest screen, once the person approved the removal there (owner, 2026-11-24; the kernel erases only with that approve held) → [0 started, 1 not a member of a fleet, 4 the identity's last device, 6 not this identity's handle, 7 the kernel cannot remove (nothing told), else the departure's refusal]; the seed wiped from the message here. [33][1] the dry run (no handle): every check and what each step would take, on the console, nothing changed → [0 said, 1 no identity in hand].
                // [33][2][the typed handle's seed 32]: shred, approved on the attest screen (security.rs; ahau_core::approve::SHRED) → [0 erasing then the restart, 6 not this identity's handle, 7 the kernel refused, 8 a removal under way]; the seed wiped from the message here.
                if got >= 34 && req[0] == 33 && req[1] == 2 {
                    let mut seed = [0u8; 32];
                    seed.copy_from_slice(&req[2..34]);
                    wipe(&mut req[2..34]);
                    let r = [self.shred_start(&mut seed)];
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // 41: the Security page's line (security.rs) → [phase: 0 none, 2 running, 3 done, 4 failed][ahau_core::approve kind][the device's first 8 bytes].
                if n >= 1 && req[0] == 41 {
                    let r = self.security_reply();
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                if n >= 2 && req[0] == 33 {
                    let r = if req[1] & 1 == 1 {
                        self.remove_dry()
                    } else if got >= 66 {
                        let (mut seed, mut proof) = ([0u8; 32], [0u8; 32]);
                        seed.copy_from_slice(&req[2..34]);
                        proof.copy_from_slice(&req[34..66]);
                        wipe(&mut req[2..66]);
                        let r = self.remove_start(&mut seed, &proof);
                        wipe(&mut proof);
                        r
                    } else {
                        2
                    };
                    let r = [r];
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                if n >= 1 && req[0] == 19 {
                    let r = self.identity_seed.map(|seed| fgtw::pair::device_name_default(&self.me, &seed).into_bytes()).unwrap_or_default();
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                if n >= 2 && req[0] == 18 {
                    let r = [self.space_switch(req[1] != 0)];
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // 22 [automatic][the IANA id by hand]: the person's zone chosen on this device's clock page while it follows them (space.rs `space_zone`) → [0 done, 1 before the first pull, 2 not an id]. The kernel holds what the page shows (SYS_ZONE op 5).
                if n >= 2 && req[0] == 22 {
                    let r = [self.space_zone(req[1] != 0, &req[2..got])];
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // 23 [the ISO 639-3 code]: the person's language chosen on this device's language page while it follows them (space.rs `space_lang`) → [0 done, 1 before the first pull, 2 not a code]. The kernel holds what the page shows (the preferences block).
                if n >= 1 && req[0] == 23 {
                    let r = [self.space_lang(&req[1..got])];
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // 35 [tatau's code]: the person's number base chosen on this device's settings page while it follows them (space.rs `space_base`) → [0 done, 1 before the first pull, 2 not a base]. The kernel holds what the page shows (SYS_BASE op 3, preference 0).
                if n >= 2 && req[0] == 35 {
                    let r = [self.space_base(req[1])];
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // 45 [the setting's number][its value u64 LE]: a setting that follows the person chosen on one of this device's settings pages while it follows them (space.rs `space_follow`; ahau_core::follow) → [0 done, 1 before the first pull, 2 no such setting or value]. The kernel holds what the page shows.
                // WHY the length: another process's message, sliced below by fixed offsets.
                if got >= 10 && req[0] == 45 {
                    let r = [self.space_follow(req[1], u64::from_le_bytes(req[2..10].try_into().unwrap()))];
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // 47 [0 forget, 1 disconnect][name length][name]: the person is about to forget the network joined now, or to disconnect from it (space.rs `space_wifi_ahead`). Held until the change has gone to the fleet and fgtw.org, or been given up on → [0]; → [1] at once when there is nothing to send first. The map tells the driver on either.
                // WHY the lengths: another process's message, sliced below by the length it carries.
                if got >= 3 && req[0] == 47 && 3 + req[2] as usize <= got {
                    let name = req[3..3 + req[2] as usize].to_vec();
                    self.space_wifi_ahead(tok, req[1] == 0, &name);
                    continue;
                }
                // 46 [the kist's thing 32][level][muted]: a kist's sound level or mute set on this device's Sound page while it follows them (space.rs `space_kist_sound`) → [0 done, 1 before the first pull].
                // WHY the length: as op 45's.
                if got >= 35 && req[0] == 46 {
                    let thing: [u8; 32] = req[1..33].try_into().unwrap();
                    let r = [self.space_kist_sound(&thing, req[33], req[34] != 0)];
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // 24 [on]: the person's do not disturb switched on this device's quick row (space.rs `space_dnd`) → [0 done, 1 before the first pull]. The kernel holds what the row shows (preference 40).
                if n >= 2 && req[0] == 24 {
                    let r = [self.space_dnd(req[1] != 0)];
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // The person's kept tags (space.rs; docs/AUTH.md "A tag is the person's"): 42 [the UID] a tag kept on the NFC page → [0 kept, 1 kept here and into the list after the first pull, 2 kept already, 3 not kept]; 43 [skip u32 LE] → the page's rows (`space_tag_rows`); 44 [kind][name 8] a tag forgotten → [0 forgotten, 1 before the first pull, 2 no such tag, 3 the kernel refused].
                // WHY the lengths: another process's message, sliced below by fixed offsets.
                if got >= 2 && req[0] == 42 {
                    let r = [self.space_tag_keep(&req[1..got])];
                    req[1..got].fill(0);
                    self.reply(&tok, &r);
                    continue;
                }
                if got >= 5 && req[0] == 43 {
                    let skip = u32::from_le_bytes([req[1], req[2], req[3], req[4]]) as usize;
                    let r = self.space_tag_rows(skip);
                    self.reply(&tok, &r);
                    continue;
                }
                if got >= 10 && req[0] == 44 {
                    let mut name = [0u8; ferros_sys::TAG_SHOWN];
                    name.copy_from_slice(&req[2..10]);
                    let r = [self.space_tag_forget(req[1], &name)];
                    self.reply(&tok, &r);
                    continue;
                }
                // The person's people a page at a time (facets.rs `people_page`, docs/NO-CEILINGS.md step 7): 36 [skip u32 LE] → the People page's, 37 [developer][option][skip u32 LE] → a kist's card's; every person in as many calls as it takes.
                if got >= 5 && req[0] == 36 {
                    let skip = u32::from_le_bytes([req[1], req[2], req[3], req[4]]) as usize;
                    let r = self.people_page(skip);
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                if got >= 69 && req[0] == 37 {
                    let (mut d, mut o) = ([0u8; 32], [0u8; 32]);
                    d.copy_from_slice(&req[1..33]);
                    o.copy_from_slice(&req[33..65]);
                    let skip = u32::from_le_bytes([req[65], req[66], req[67], req[68]]) as usize;
                    let r = self.kist_people_page(&d, &o, skip);
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // The person's people (facets.rs; docs/FACETS.md "People"): 25 → the People page; 26 [hp] remove; 27 [developer][option] → a kist's card's people; 28 [developer][option][all] all or chosen; 29 [developer][option][hp][on] pick; 30 [seed][proof] the handle typed on the keyboard (kind 2), the seed wiped here; 31 [name] the name typed (kind 3).
                if n >= 1 && (25..=31).contains(&req[0]) {
                    let k32 = |at: usize| -> [u8; 32] {
                        let mut o = [0u8; 32];
                        o.copy_from_slice(&req[at..at + 32]);
                        o
                    };
                    // WHY the lengths: another process's message, sliced below by fixed offsets.
                    let r: Vec<u8> = match req[0] {
                        25 => self.people_reply(),
                        26 if got >= 33 => alloc::vec![self.person_remove(&k32(1))],
                        27 if got >= 65 => self.kist_people_reply(&k32(1), &k32(33)),
                        28 if got >= 66 => alloc::vec![self.kist_people_set(&k32(1), &k32(33), Some(req[65] != 0), None)],
                        29 if got >= 98 => alloc::vec![self.kist_people_set(&k32(1), &k32(33), None, Some((k32(65), req[97] != 0)))],
                        30 if got >= 65 => {
                            let (mut seed, hp) = (k32(1), k32(33));
                            let r = self.person_roots(&mut seed, &hp);
                            req[1..33].fill(0);
                            alloc::vec![r]
                        }
                        31 => alloc::vec![self.person_name(&req[1..got])],
                        _ => alloc::vec![ERR as u8],
                    };
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                if n >= 1 && (8..=16).contains(&req[0]) {
                    let text = core::str::from_utf8(&req[1..got]).unwrap_or("");
                    let r: Vec<u8> = match req[0] {
                        8 if n >= 2 => alloc::vec![self.fleet_page(req[1])],
                        9 => self.add_reply(),
                        10 if n >= 9 => alloc::vec![self.add_pick(&req[1..9])],
                        11 => self.add_words(text),
                        12 => alloc::vec![self.add_yes()],
                        13 => self.depart_ask_reply(),
                        14 if n >= 2 => alloc::vec![self.answer_depart(req[1] != 0)],
                        // 2: a person's handle (the People page's add, facets.rs); 0 while their name is asked (3) ends it, the person added with no name.
                        15 if n >= 2 && req[1] == 2 => {
                            self.entry = 2;
                            alloc::vec![0]
                        }
                        15 if n >= 2 && req[1] == 0 && self.entry == 3 => {
                            self.entry = 0;
                            self.person_no_name();
                            alloc::vec![0]
                        }
                        15 if n >= 2 && req[1] <= 1 => {
                            self.entry = req[1];
                            // "Type its words": the person's edge that reads fgtw.org's registry (owner, 2026-11-10: never on a timer).
                            if req[1] == 1 {
                                self.add_look();
                            }
                            alloc::vec![0]
                        }
                        // The words wanted.
                        16 => alloc::vec![self.entry_wanted()],
                        _ => alloc::vec![ERR as u8],
                    };
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                let mut reply = Vec::with_capacity(400);
                // Op 6: the fleet's members, for the Fleet page (`members_reply`): its own reply, nothing of the state after it.
                // Op 7: how this device reaches its fleet, for the Fleet page: [the network up (either family) u8][seconds since fgtw.org last answered, u32 LE, all ones for never][fleet devices heard on this network u8].
                if n >= 1 && req[0] == 7 {
                    let mut r = [0u8; 6];
                    r[0] = self.net_up as u8;
                    let age = if self.seed_heard_us == 0 { u32::MAX } else { ((now_us() - self.seed_heard_us) / 1_000_000) as u32 };
                    r[1..5].copy_from_slice(&age.to_le_bytes());
                    // WHY the cap: a byte on the wire; past 255 devices heard the page has nothing different to say.
                    r[5] = self.sponsors.iter().filter(|s| s.online).count().min(255) as u8;
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                if n >= 1 && req[0] == 6 {
                    let r = self.members_reply();
                    svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
                    continue;
                }
                // Op 2: mint (the attest screen, after the permanence warning and the retype), `[2][the retyped handle's seed 32]` → [result: 0 minted, 6 the retyped handle is not the one handed over (nothing minted), else why not], then the state as op 1 gives it.
                // The attest screen keeps no seed of its own past the hand-over (2026-11-17), so the two are compared here, in time that does not depend on where they differ, and the retyped seed is wiped from the message.
                if n >= 1 && req[0] == 2 {
                    // WHY the length: another process's message; the seed is sliced out of it at fixed offsets.
                    let same = got >= 33 && self.identity_seed.as_ref().is_some_and(|s| s.iter().zip(&req[1..33]).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0);
                    wipe(&mut req[1..33]);
                    let r = match (self.identity_seed.is_some(), same) {
                        (false, _) => 1,
                        (true, true) => self.mint(),
                        (true, false) => 6,
                    };
                    reply.push(r);
                }
                // Op 3: the attest screen replaced the roots on disk (a new handle on a device that was not yet bound): forget the old identity and look the new one up from the vault.
                if n >= 1 && req[0] == 3 {
                    self.forget_identity();
                    self.read_persist();
                    self.load_saying(true);
                    if self.hp.is_some() {
                        self.verdict = V_LOOKING;
                        self.last_lookup_us = 0;
                        self.fgtw_asked_us = 0;
                    }
                }
                // Op 4: the attest screen hands the roots in RAM (`[4][seed 32][proof 32]`), the default — nothing of the identity written unless unlock-at-boot is on. Forget the old, take these, persist or wipe per the setting, look up.
                // WHY the length check: another process's message, and the seed and proof are sliced out of it below (req[1..65]); a shorter one would read past what was sent. It said 69 from 2026-10-28 to 2026-11-04 while the attest screen sent 65, so the roots never arrived and the screen stayed on "Finding this identity.".
                if n >= 65 && req[0] == 4 {
                    let mut seed = [0u8; 32];
                    let mut hp = [0u8; 32];
                    seed.copy_from_slice(&req[1..33]);
                    hp.copy_from_slice(&req[33..65]);
                    // The message's copy wiped at once; the locals once they are in `self`.
                    wipe(&mut req[1..65]);
                    self.forget_identity();
                    self.read_persist();
                    if !self.persist {
                        self.forget_disk();
                    }
                    // Whether the vault took both (`persist_set` says true with the setting off, where nothing is to be kept): said below, so the log never claims a keep the vault refused.
                    let kept = self.persist_secret(ferros_kept::secret::Kind::IdentitySeed, b"identity_seed", &seed) & self.persist_secret(ferros_kept::secret::Kind::HandleProof, b"handle_proof", &hp);
                    self.identity_seed = Some(seed);
                    self.hp = Some(hp);
                    wipe(&mut seed);
                    wipe(&mut hp);
                    // The epoch these roots belong to: the attest screen unlocked (which moved the epoch and wrote it here) before it handed them over, so a bell read now is past any lock that came before them.
                    self.lock_epoch = ID_BELL.load(Ordering::Acquire);
                    self.verdict = V_LOOKING;
                    self.last_lookup_us = 0;
                    self.fgtw_asked_us = 0;
                    self.log.put(match (self.persist, kept) {
                        (true, true) => b"fgtw: roots set in RAM and kept on disk (unlock at boot on)",
                        (true, false) => b"fgtw: roots set in RAM; unlock at boot is on, but the vault did not take them (a boot that unlocks shows the attest screen for the handle)",
                        (false, _) => b"fgtw: roots set in RAM only (nothing of the identity on disk)",
                    });
                    self.log.line();
                    // The departure and add machines, made with these roots: a departure or an add kept from before a restart is taken up now (with unlock-at-boot off, nothing of the identity is on disk at `load`).
                    self.depart_start();
                    self.add_start();
                    // An approved revoke or reinstatement hands the roots in again (the attest screen, ahau_core::approve `hands_roots`; until 2026-12-08 every approve did, after its lock): the one the kernel holds is looked for once, when this device holds the fleet key (security.rs).
                    self.sec_check = true;
                }
                // Op 5: leave the fleet, `[5][intent]` (1 to a new owner, 2 to the desk) → [result: 0 started, 4 the identity's last device, else why not (depart.rs `leave`)], then the state (8 leaving).
                if n >= 2 && req[0] == 5 {
                    let r = self.leave(req[1]);
                    reply.push(r);
                }
                let state: u8 = match (self.hp.is_some(), self.bound, self.fleet_key.is_some()) {
                    (false, _, _) => V_NONE,
                    (true, false, _) => self.verdict,
                    (true, true, false) => 2,
                    (true, true, true) => 3,
                };
                let leaving = self.depart_asking();
                let state = if leaving { V_LEAVING } else { state };
                // Selected by a member and not bound yet: the green screen, the selecting device's name after the state.
                let state = if !self.bound && !leaving && self.selected_by.is_some() { V_SELECTED } else { state };
                // Joining with fgtw.org not yet asked whose this device is (`owner_ask`): still looking, so the screen offers no join before the answer.
                let state = if state == V_JOIN && !self.bound && !self.owner_asked { V_LOOKING } else { state };
                // Joining and not yet confirmed by this device's person: the attest screen tells this service to go on (op 32), and nothing of the join has gone out.
                let state = if state == V_JOIN && !self.join_confirmed { V_CONFIRM } else { state };
                reply.push(state);
                reply.push(self.sponsors.len().min(255) as u8);
                if let (Some(seed), V_SELECTED, Some(by)) = (self.identity_seed, state, self.selected_by) {
                    reply.extend_from_slice(fgtw::pair::device_name_default(&by, &seed).as_bytes());
                }
                // Joining's pairing words follow the state once the join is confirmed (state 1), the last resort when NFC and BLE fail: the attest screen keeps them hidden until its person asks ("Not in range?"; owner, 2026-11-22, shoulder surfing). A departure shows none (owner, 2026-11-10), even one resumed before the chain is adopted again; nor does a join not yet confirmed (state 11).
                if let (Some(seed), V_JOIN) = (self.identity_seed, state) {
                    reply.extend_from_slice(join::pair_words(&self.me, &seed).as_bytes());
                }
                svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, reply.as_ptr() as u64 - self.udp.base, reply.len() as u64, 0, 0);
            }
            lap.mark(b"the attest screen");
            // Joining: the seed's copy of the chain every 16 s, for the sponsor's Add. A sponsor hands the chain and the fan-out to a newcomer at the address its request came from on the LAN; one it knows only from the registry or the tap has no address, and the newcomer has to look (2026-11-04: Brittany's phone bound this device by the tap and the words stayed up). The clock only moves forward, so `t` is never behind the last check.
            if !self.bound && !self.depart_asking() && self.verdict == V_JOIN && t - self.join_checked_us >= 16_000_000 {
                self.join_checked_us = t;
                self.join_check();
            }
            lap.mark(b"join_check");
            // Leaving: the seed's copy of the chain every 16 s, its fold to the departure machine (depart.rs).
            self.depart_seed_check(t);
            lap.mark(b"depart_seed_check");
            busy |= self.facets_now(&mut lap);
            // The departure machine's slow work: signing a request or a deny, an approval's publish, a chain read (depart.rs), here in the loop and never inside a call another process waits on.
            self.depart_work();
            // A removal under way (remove.rs): told, then the erase.
            self.remove_step(t);
            // An approved revoke or reinstatement (security.rs), looked for once after the roots came back.
            self.security_step();
            self.lockout_step();
            lap.mark(b"depart_work");
            busy |= self.facets_now(&mut lap);
            // Sponsoring (add.rs): the radios listening for newcomers and for a departure's tap, the add machine's deadline, and its slow work (signing, the registry's read, the bind, the grow), here in the loop and never inside a call another process waits on.
            self.sponsor_step();
            lap.mark(b"sponsor_step");
            busy |= self.facets_now(&mut lap);
            // The person's identity space: the first pull, then this device's copy joined to it and handed on (space.rs).
            PUSH_SIGN_TICKS.store(0, Ordering::Release);
            self.space_step(t);
            // The fleet's capsule asks whose devices' time is out.
            let ended = self.capsules.step(t);
            self.capsule_nobody(ended);
            // The push's signature (SLH-DSA beside Ed25519, on this thread) apart from the step's exchanges with fgtw.org: the step's mark set back by the signature's time, the signature's own after it.
            // The signature ran inside this step, since the last mark, so its time is no longer than the step's and the mark set back is not before the one ahead of it.
            lap.mark_before(b"space_step", PUSH_SIGN_TICKS.load(Ordering::Acquire));
            lap.mark(b"the push's signature");
            // The facets (facets.rs): calls on `facets` taken in, one held binding signed, an add's chain looked up.
            busy |= self.facets_now(&mut lap);
            self.person_step();
            lap.mark(b"person_step");
            // The verdict: looked up once the network is up, and again every 30 s while GREY or while a fresh handle waits (someone else may mint it meanwhile).
            // The client serves from the start, network or not (the attest screen waits on it); the network coming up is a reason to look up at once, not 30 s later.
            // Either family will do (INFO bit 0 an IPv4 route, bit 1 an IPv6 one): fgtw.org answers on both, and the resolver picks the family the route will use. Until 2026-11-13 only IPv4 counted, and the 8a with no DHCPv4 lease but a working IPv6 stayed grey.
            // The flags as the watch last said them (0 until it has), or INFO every pass without a watch.
            let fl = if watch == NO_WATCH { self.udp.flags().unwrap_or(0) } else { watch as u8 };
            let up = fl & 3 != 0;
            if up && !self.net_up {
                self.net_up = true;
                self.last_lookup_us = 0;
                self.fgtw_asked_us = 0;
                self.log.put(match fl & 3 {
                    1 => b"fgtw: the network is up (IPv4)".as_slice(),
                    2 => b"fgtw: the network is up (IPv6)",
                    _ => b"fgtw: the network is up (IPv4 and IPv6)",
                });
                self.log.line();
                // A departure frame or a fan-out given up on is handed again on the new network, and a space pull waiting asks again.
                self.space_wake(b"the network is up");
                // And the question the attest screen's first line waits on, asked again where it went unanswered.
                if self.holder == 0 {
                    self.holder_asked = false;
                }
                // And a join of this device's copy: a WiFi network that just keyed has its time in the person's list now, and is theirs from here (space.rs `space_wifi`).
                self.space.copy_rang = true;
                self.depart_event(fgtw::flow::Event::LinkUp);
                self.add_event(fgtw::flow::Event::LinkUp);
            }
            // This device's addresses to fgtw.org's phonebook, when being bound or the network's flags changed (`announce_step`).
            self.put_back_step(fl);
            self.declare_step(fl);
            self.announce_step(fl);
            lap.mark(b"announce");
            // Also the moment FGTW's answer window closes (`lookup`), so fgtw.org follows a silent network a quarter second later, not at the next 2 s.
            let window_closed = self.fgtw_asked_us != 0 && t.wrapping_sub(self.fgtw_asked_us) >= 1 << 18;
            if self.hp.is_some() && !self.bound && matches!(self.verdict, V_LOOKING | V_UNREACHABLE | V_FRESH) && (window_closed || t.saturating_sub(self.last_lookup_us) >= if self.verdict == V_LOOKING { 2_000_000 } else { 30_000_000 }) {
                self.last_lookup_us = t;
                if up {
                    self.offline_looks = 0;
                    self.lookup();
                } else if self.verdict == V_LOOKING && self.sponsors.is_empty() {
                    // No network to ask and no fleet device heard: after 16 s of that the honest answer is GREY (no verdict), which lets the person go on; the look-ups carry on at the grey cadence and from the moment the network is up.
                    self.offline_looks += 1;
                    if self.offline_looks >= 8 {
                        self.offline_looks = 0;
                        self.verdict = V_UNREACHABLE;
                        self.log.put(b"fgtw: no network and no fleet device heard: no verdict (GREY)");
                        self.log.line();
                    }
                }
            }
            // A join the lookup did not make (a fleet device's beacon did): the same question before anything of it is offered.
            // WHY the quarter second: a member of this fleet is bound by the chain its own device answers with (`on_frame`), within the window the lookup gives FGTW (`lookup`, 2^18 us), and is never asked about at fgtw.org; only a device still unbound after it is.
            if !self.bound && self.hp.is_some() && self.verdict == V_JOIN && !self.owner_asked {
                if self.owner_due_us == 0 {
                    self.owner_due_us = t;
                } else if t.wrapping_sub(self.owner_due_us) >= 1 << 18 {
                    self.owner_due_us = 0;
                    self.owner_ask();
                }
            }
            // No handle typed yet on a device that keeps no identity: whether one holds it, once, for the attest screen's first line.
            if up && !self.bound && self.hp.is_none() && !self.holder_asked {
                self.holder_ask();
            }
            lap.mark(b"lookup");
            busy |= self.facets_now(&mut lap);
            // The binding request only once there is a fleet to ask (the verdict says joining) and the person on this device has confirmed the join (op 32, owner 2026-11-22: nothing reaches their devices on a typed handle alone): minting it signs in three families, SLH-DSA-128s among them, which takes seconds; it is done here in the loop, never inside a call another process waits on.
            if !self.bound && !self.depart_asking() && self.hp.is_some() && self.verdict == V_JOIN && self.join_confirmed && self.request_frame.is_empty() {
                self.mint_request();
            }
            // fgtw.org's registry, the last rung: only once no fleet device has been heard here since the mint, or the person asked for the words.
            self.registry_step();
            lap.mark(b"mint_request");
            // Bound: nothing left to prove proximity for.
            if self.bound && self.radios_on {
                self.radios(None);
            }
            // A driver that missed the handover (down, or still coming up): tried again every 16 s while unbound.
            if !self.bound && self.radios_missed && now().wrapping_sub(self.radios_at) > ferros_sys::freq() * 16 {
                if let Some((s, id)) = self.radios_last {
                    self.radios(Some((&s, &id)));
                }
            }
            lap.mark(b"radios");
            // The beacon under the handle: a member's, and a joining device's once its person has confirmed (`join_confirmed`); a device not yet in the fleet beacons nothing before then, so a handle typed alone announces nothing to the person's devices on this network.
            if self.hp.is_some() && (self.bound || self.join_confirmed) && t.saturating_sub(self.last_beacon_us) >= 3_000_000 {
                self.last_beacon_us = t;
                self.beacon();
            }
            lap.mark(b"beacon");
            if self.bound && t.saturating_sub(self.last_ping_us) >= 10_000_000 {
                self.last_ping_us = t;
                self.pings();
            }
            lap.mark(b"pings");
            if !self.bound && self.hp.is_some() {
                if t.saturating_sub(self.last_words_us) >= 60_000_000 {
                    self.last_words_us = t;
                    self.show_words();
                }
                // The app re-posts its request before the registry's 5-minute freshness lapses; the same stamp discipline here, so a sponsor's candidate stays fresh.
                if self.verdict == V_JOIN && self.request_t != 0 && (eagle() - self.request_t) > 210 * vsf::OSCILLATIONS_PER_SECOND as i64 {
                    self.mint_request();
                    for s in self.sponsors.iter_mut() {
                        s.asked_t = 0;
                    }
                }
            }
            // The doorbell: whoever waits is told of a change made by this pass.
            if !self.watchers.is_empty() {
                self.watch_ring();
            }
            // And the kists waiting for be you (facets op 2), of a change in its readiness made by this pass.
            self.facets_ring();
            lap.mark(b"words and rings");
            lap.said(&mut self.log);
            // Work in hand, or PT moving a frame (its acks and resends are paced by its own clock): the next pass a millisecond on, as before.
            // The person at the Fleet page (the add machine open, the radios listening for a tap or a beacon, a departure under way): every 20 ms as before, since the radios are asked for what they heard (sponsor_hear) and the machines' deadlines are theirs.
            // Otherwise nothing is asked on a clock: the wait ends when the network watch rings (`NET_BELL`), when a call comes on an endpoint this thread polls (`fgtw`, `facets`), or at the loop's next deadline (`idle_until`). Without a watch (an ip from before op 11), every 20 ms as before.
            let f = ferros_sys::freq();
            let until = if busy || self.pt.busy() {
                now() + f / 1000
            } else if watch == NO_WATCH || self.attending() {
                now() + f / 50
            } else {
                self.idle_until(t)
            };
            ferros_sys::wait_world_or_call(&NET_BELL, bell_seen, until);
        }
    }

    /// The person at work with the fleet: the add machine open (the Fleet page), the radios listening for a tap or a beacon (they are asked each pass for what they heard, `sponsor_hear`), or a departure under way. The loop keeps its 20 ms cadence then.
    fn attending(&self) -> bool {
        self.listening != (false, false) || self.add_phase() != fgtw::flow::add::Phase::Closed || self.depart_asking() || self.depart_asked().is_some()
    }

    /// When the loop's idle wait ends at the latest (counter ticks, 0 for none), from the pass's time `t` (microseconds): the earliest of the timers its steps keep. Each is the step's own rule, read here as it reads it: the beacon every 3 s and the pings every 10 s, the look-up (2 s while looking, 30 s while grey or fresh, FGTW's quarter-second answer window), joining's chain read every 16 s and the request re-minted at 210 s, the words every 60 s, a radio handover tried again at 16 s, a departure's seed read every 16 s, the space's join and seed (`space_due`), the add machine's deadline. Work in hand (a binding to sign, an add's look-up) is at once. None of them: no deadline, the wait ends at a ring or a call.
    fn idle_until(&self, t: u64) -> u64 {
        let mut due = u64::MAX;
        // WHY the mins: the earliest of the deadlines, not a bound on anyone's value.
        let mut at = |d: u64| due = due.min(d);
        if self.facets_pending() {
            at(t);
        }
        if self.hp.is_some() && (self.bound || self.join_confirmed) {
            at(self.last_beacon_us + 3_000_000);
        }
        if self.bound {
            at(self.last_ping_us + 10_000_000);
        }
        if !self.bound && !self.depart_asking() && self.verdict == V_JOIN {
            at(self.join_checked_us + 16_000_000);
        }
        if self.depart_asking() {
            at(self.dep.checked_us + 16_000_000);
        }
        if self.hp.is_some() && !self.bound && matches!(self.verdict, V_LOOKING | V_UNREACHABLE | V_FRESH) {
            if self.fgtw_asked_us != 0 {
                at(self.fgtw_asked_us + (1 << 18));
            }
            at(self.last_lookup_us + if self.verdict == V_LOOKING { 2_000_000 } else { 30_000_000 });
        }
        if !self.bound && self.hp.is_some() && self.join_confirmed {
            at(self.last_words_us + 60_000_000);
        }
        if let Some(d) = self.space_due() {
            at(d);
        }
        if let Some(d) = self.capsules.due() {
            at(d);
        }
        // The Eagle-time deadlines (the add machine's, the request's 210 s), as microseconds from now.
        let osc = vsf::OSCILLATIONS_PER_SECOND as i128;
        let e = eagle() as i128;
        let mut eagle_at = |when: i64| {
            let us = (when as i128 - e) * 1_000_000 / osc;
            at(if us <= 0 { t } else { t + us as u64 });
        };
        if let Some(w) = self.add_wake_at() {
            eagle_at(w);
        }
        if !self.bound && self.hp.is_some() && self.verdict == V_JOIN && self.request_t != 0 {
            eagle_at(self.request_t + 210 * vsf::OSCILLATIONS_PER_SECOND as i64 + 1);
        }
        // The registry's last-rung check, while a request waits unposted.
        if !self.bound && self.request_t != 0 && self.request_posted != self.request_t {
            at(self.registry_due_us);
        }
        let f = ferros_sys::freq();
        let mut ticks = if due == u64::MAX { 0 } else { due * (f / 1_000_000).max(1) };
        // The radio handover's retry is on the counter already.
        if !self.bound && self.radios_missed {
            let r = self.radios_at + 16 * f + 1;
            ticks = if ticks == 0 { r } else { ticks.min(r) };
        }
        // A deadline already past ends the wait at once (0 would mean none).
        if ticks == 0 && due != u64::MAX { 1 } else { ticks }
    }

    /// What the Fleet page and the map read, in one piece: the state (op 1's), the members (op 6), a departure waiting (op 13), the add flow (op 9), this device's own departure denied, and the space (op 17).
    fn watch_state(&mut self) -> Vec<u8> {
        let mut v = alloc::vec![self.hp.is_some() as u8, self.join_confirmed as u8, self.bound as u8, self.fleet_key.is_some() as u8, self.depart_asking() as u8, self.verdict, self.sponsors.len() as u8, self.holder];
        // The select too: the attest screen turns green on it.
        v.extend_from_slice(self.selected_by.as_ref().map_or(&[0u8; 32][..], |s| &s[..]));
        v.extend_from_slice(&self.members_reply());
        v.extend_from_slice(&self.depart_ask_reply());
        v.extend_from_slice(&self.add_reply());
        v.extend_from_slice(self.dep.denied_by.as_ref().map_or(&[0u8; 32][..], |d| &d[..]));
        v.extend_from_slice(&self.space_reply());
        v.extend_from_slice(&self.security_reply());
        // The People page: an add's outcome and every person (a change made here, or merged from another device), all of them however many (op 25's reply stops at 255).
        let people = self.people_here();
        v.push(self.facets.state);
        for p in &people {
            v.extend_from_slice(&p.handle_proof);
            v.extend_from_slice(p.name.as_bytes());
        }
        v
    }

    /// The change count moved on when what is watched differs from what was last counted.
    fn watch_count(&mut self) {
        let d = self.watch_state();
        if d != self.watch_seen {
            self.watch_seen = d;
            self.watch_gen = self.watch_gen.wrapping_add(1);
        }
    }

    /// Every held doorbell answered with the new count, once there is a change.
    fn watch_ring(&mut self) {
        let was = self.watch_gen;
        self.watch_count();
        if self.watch_gen == was {
            return;
        }
        let r = self.watch_gen.to_le_bytes();
        for tok in core::mem::take(&mut self.watchers) {
            svc(ferros_sys::nr::REPLY, tok.as_ptr() as u64 - self.udp.base, r.as_ptr() as u64 - self.udp.base, r.len() as u64, 0, 0);
        }
    }
}


/// The sponsor's and the approver's radios and the add machine's turn in the loop (add.rs carries the machine's actions out). Everything that signs or reaches the seed runs in the loop (`sponsor_step`), never inside a call another process waits on; the Fleet page's ops only tell the machine what the person did.
impl Client {
    /// Op 16: the words wanted from the person now, dropped once nothing is left to type them for (the add flow past picking). A departure takes no words (op 15 sets 0 or 1 only).
    fn entry_wanted(&mut self) -> u8 {
        if self.entry == 1 && self.add_phase() != fgtw::flow::add::Phase::Open {
            self.entry = 0;
        }
        self.entry
    }

    /// The radios listening: the NFC driver reading a tapped device's tag (op 4 on, op 5 off) while the add machine wants it or a fleet device's departure waits here with its question on the glass, the Bluetooth driver scanning for pairing beacons (op 3 on, op 4 off) while the add machine wants it. CALL_LIVE: a driver that is down fails at once.
    fn sponsor_radios(&mut self, on: (bool, bool)) {
        let (nfc, bt) = (cap(unsafe { GRANTS }, S_NFC), cap(unsafe { GRANTS }, S_BT));
        let (mut ra, mut rb) = ([0u8; 4], [0u8; 4]);
        let a = ferros_sys::call_live(nfc, &[if on.0 { 4 } else { 5 }], &mut ra);
        let b = ferros_sys::call_live(bt, &[if on.1 { 3 } else { 4 }], &mut rb);
        let changed = on != self.listening;
        self.listening = on;
        self.listen_pass = 0;
        let code = |n: u64, r: &[u8; 4]| -> u8 { if n == ERR { 2 } else if n >= 1 && r[0] != 0 { 1 } else { 0 } };
        let now_said = (code(a, &ra), code(b, &rb));
        if !changed && now_said == self.listen_said {
            return;
        }
        self.listen_said = now_said;
        let said = |n: u64, r: &[u8; 4]| -> &'static [u8] { if n == ERR { b"not running" } else if n >= 1 && r[0] != 0 { b"refused" } else { b"ok" } };
        self.log.put(match on {
            (true, true) => b"fgtw: listening for newcomers: nfc reader ".as_slice(),
            (true, false) => b"fgtw: listening for a departure's tap: nfc reader ",
            _ => b"fgtw: no longer listening: nfc reader ",
        });
        self.log.put(said(a, &ra));
        self.log.put(b", bt scan ");
        self.log.put(said(b, &rb));
        self.log.line();
    }


    /// What the radios heard: the Bluetooth driver's pairing beacons (op 5: [count][count × 16 bytes], every id heard in its last 30 s) and the NFC driver's last tag read (op 6: [32 bytes] once, then nothing). `on` is what listens: (the NFC reader, the BLE scan).
    /// A tag whose secret is the salt of the departure asked about here approves it (the departure machine's `NfcRead`); any other tag read while the add machine listens goes to it, which adds the device whose request it opens.
    fn sponsor_hear(&mut self, on: (bool, bool)) {
        let (nfc, bt) = (cap(unsafe { GRANTS }, S_NFC), cap(unsafe { GRANTS }, S_BT));
        let mut r = [0u8; 1 + 16 * fgtw::pair::BEACON_UUID_LEN];
        let n = if on.1 { ferros_sys::call_live(bt, &[5], &mut r) } else { ERR };
        if n != ERR && n >= 1 {
            // WHY: the count is the driver's word, and the reply's length may run past this buffer (it says what was sent): only the ids both hold are read.
            let k = (r[0] as usize).min((n as usize - 1) / fgtw::pair::BEACON_UUID_LEN).min(16);
            let mut ids = Vec::with_capacity(k);
            for i in 0..k {
                let mut u = [0u8; fgtw::pair::BEACON_UUID_LEN];
                u.copy_from_slice(&r[1 + i * fgtw::pair::BEACON_UUID_LEN..1 + (i + 1) * fgtw::pair::BEACON_UUID_LEN]);
                ids.push(u);
            }
            self.add_ble(ids);
        }
        let mut s = [0u8; 32];
        if on.0 && ferros_sys::call_live(nfc, &[6], &mut s) == 32 {
            // The leaving device's tag: its salt names the request asked about here.
            if self.depart_asked().is_some_and(|(_, _, salt)| salt == s) {
                self.log.put(b"fgtw: a tapped device's tag is the departure asked about here: approving it");
                self.log.line();
                self.depart_event(fgtw::flow::Event::NfcRead { secret: s });
            } else if self.add.radios.0 {
                self.add_nfc(s);
            }
        }
    }

    /// The sponsor's turn, once a pass of the loop: the radios as the add machine and a departure asked about here want them, what they heard, the add machine's deadline, and its slow work.
    fn sponsor_step(&mut self) {
        // The NFC reader also while a departure is asked about here and the Fleet page shows it (op 8 [2]), so a tap of the leaving device (its tag serves the request's salt) approves it; never with the page away, the screen off or an app in front.
        let asked = self.bound && self.depart_shown && self.depart_asked().is_some();
        let on = (self.add.radios.0 || asked, self.add.radios.1);
        self.listen_pass += 1;
        if on != self.listening || (on != (false, false) && self.listen_pass >= 64) {
            self.sponsor_radios(on);
        }
        if on != (false, false) {
            self.sponsor_hear(on);
        }
        self.add_wake_check();
        self.add_work();
    }
}

static mut GRANTS: u64 = 0;

/// The fgtw crate's own account of what it did (a seed mirror that failed, a refused add), on the console as this process's lines are.
fn crate_log(s: &str) {
    let mut b = Vec::with_capacity(s.len() + 14);
    b.extend_from_slice(b"fgtw: crate: ");
    b.extend_from_slice(s.as_bytes());
    b.push(b'\n');
    let mut r = [0u8; 16];
    ferros_sys::call(cap(unsafe { GRANTS }, 0), &b, &mut r);
}

extern "C" fn work(_: u64) -> ! {
    let grants = unsafe { GRANTS };
    let base = ferros_sys::arc_base();
    let mut log = Log { grants, buf: Vec::new() };
    let udp = Udp { grants, base };
    // No wait for the network here: the `fgtw` endpoint is served from the start, so the attest screen always gets an answer (until 2026-10-31 this thread waited for an IPv4 lease first, and with no network attest froze on the roots hand-over). The UDP ports and beacon groups are taken now; the IP process keeps the groups and reports them once the link is up; look-ups wait in the loop for an address of either family.
    // The device key, rooted in the ira.
    let Some(fingerprint) = ferros_sys::ira_key(cap(grants, S_IRA), "fgtw device") else {
        log.put(b"fgtw: no ira-derived key (no Ira grant, or the kernel has no ira this boot)");
        log.line();
        ferros_sys::exit(1)
    };
    // On the X3 too (673 ms on the workers, 2026-11-04): the three families' keygen, once per start.
    ferros_sys::pin(ferros_sys::CORES_BIG);
    ferros_sys::sleep_until(now() + ferros_sys::freq() / 1000);
    let t0 = now();
    // Its anchor with it, the kernel's key for this die: what its chain ops state of the hardware they were signed on.
    let keys = DeviceKeys::derive(&fingerprint).stated_on(ferros_sys::anchor(cap(grants, S_UNLOCK)));
    ferros_sys::pin(0);
    log.put(b"fgtw: device keys derived in ");
    log.dec(ferros_sys::us_since(t0) / 1000);
    log.put(b" ms");
    log.line();
    let me = keys.device_pubkey();
    let mut pt = Pt::new(keys.signing_key());
    // What peers' transfers may hold here (photon_core `bound_inbound`): a SPEC asks up to 4 MiB and its buffer is made whole at once, a sender has 26 letters, and this heap is 8 MiB. The largest frame this service takes is a fleet chain (A#225840 bytes at 30 ops on the Pro, 2026-11-22, about 7.5 KB an op), so 2 MiB for one leaves room for about 270 ops, and half the heap for all in flight together.
    pt.bound_inbound(IN_MOST, IN_BUDGET);
    let given = unsafe { GIVEN };
    let mut c = Client { log, udp, keys, me, asked: [[0; 32]; 2], identity_seed: None, hp: None, bound: false, fleet_key: None, fleet_rev: 0, unhandled_said: Vec::new(), lock_epoch: 0, members: Vec::new(), chain_seen: 0, pt, sponsors: Vec::new(), request_t: 0, request_frame: Vec::new(), join_confirmed: false, owner_asked: false, owner_due_us: 0, holder: 0, holder_asked: false, request: None, request_posted: 0, registry_asked: false, registry_due_us: 0, radios_on: false, radios_last: None, radios_missed: false, radios_at: 0, dep: depart::Departing::new(), removing: None, sec: None, sec_check: false, lock_check: false, lock_seen: None, net_up: false, offline_looks: 0, last_beacon_us: 0, last_ping_us: 0, last_words_us: 0, persist: false, chain_held: Vec::new(), verdict: V_NONE, last_lookup_us: 0, seed_heard_us: 0, join_checked_us: 0, seed_ip: None, given, given_asked_t: 0, held: core::cell::RefCell::new(fgtw::held::HeldChains::new()), member_memo: core::cell::Cell::new(None), held_fan: core::cell::RefCell::new(fgtw::held::HeldFanouts::new()), add: add::Sponsoring::new(), listening: (false, false), depart_shown: false, listen_pass: 0, listen_said: (255, 255), offered: Vec::new(), select_waiting: None, selected_by: None, entry: 0, space: space::SpaceSync::new(), watchers: Vec::new(), watch_gen: 0, watch_seen: Vec::new(), fgtw_asked_us: 0, facets: facets::Facets::new(), capsules: capsule::Capsules::default(), sessions: session::Sessions::new(me), announce: announce::Announce::new(), declare_seen: None, put_back_tried: None, put_back_answered: None };
    c.run()
}

static mut GIVEN: Option<Addr> = None;

#[unsafe(no_mangle)]
pub extern "C" fn fgtw_main(grants: u64, input: u64, input_len: u64) -> ! {
    unsafe { ferros_sys::relocate() };
    unsafe { ALLOC.0.init((&raw const __bss_end) as usize, input as usize, input_len as usize) };
    unsafe { GRANTS = grants };
    fgtw::set_entropy(kernel_entropy);
    fgtw::set_log(crate_log);
    if input_len >= 19 {
        let mut b = [0u8; 19];
        for (k, x) in b.iter_mut().enumerate() {
            *x = unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input + k as u64) as *const u8) };
        }
        let mut ip = [0u8; 16];
        ip.copy_from_slice(&b[1..17]);
        unsafe { GIVEN = Some(Addr { fam: b[0], ip, port: u16::from_be_bytes([b[17], b[18]]) }) };
    }
    let stack = unsafe { &mut *STACK.0.get() };
    stack.fill(STACK_PAINT);
    ferros_sys::thread_spawn(work, stack, 0);
    ferros_sys::thread_exit(0)
}

/// A panic says what and where on the console before the process ends (nothing allocated: the heap may be why).
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    struct Buf {
        b: [u8; 256],
        n: usize,
    }
    impl core::fmt::Write for Buf {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let k = s.len().min(self.b.len() - self.n);
            self.b[self.n..self.n + k].copy_from_slice(&s.as_bytes()[..k]);
            self.n += k;
            Ok(())
        }
    }
    let mut b = Buf { b: [0; 256], n: 0 };
    let _ = core::fmt::Write::write_fmt(&mut b, format_args!("fgtw: PANIC {}", info.message()));
    if let Some(l) = info.location() {
        let _ = core::fmt::Write::write_fmt(&mut b, format_args!(" at {}:{}", l.file(), l.line()));
    }
    let _ = core::fmt::Write::write_str(&mut b, "\n");
    let mut r = [0u8; 16];
    ferros_sys::call(cap(unsafe { GRANTS }, 0), &b.b[..b.n], &mut r);
    ferros_sys::panic_report(env!("CARGO_BIN_NAME"), info)
}
