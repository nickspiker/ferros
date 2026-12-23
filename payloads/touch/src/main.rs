//! The touch server: an EL0 process that reads the ST FTM5 touch controller over the HSI0 USI2 SPI port and serves contacts on the `touch` endpoint.
//!
//! It brings the controller up itself (KERNEL-OUT.md move 1): the `touch` power switch does what only the kernel may — the port's clocks, the rails over ACPM, the reset (`fts_chip_powercycle`'s order) — and then this process waits for the controller-ready event, applies the GPIO6 fix-up, and sets scan mode, the probe's order (docs/oracle/TOUCH.md). From then on the port is driven exactly as the kernel drove it: CPU mode, byte transfers, every transfer inside the 64-byte FIFO, through one MMIO capability. The controller's interrupt line is read as a GPIO *level* rather than taken as an interrupt, because EL0 has no interrupt capability on ferros today and every EL0 driver polls (payloads/pcie1, the WiFi driver). A level read costs one syscall and the queue holds events until drained, so polling loses nothing but latency.
//!
//! Spawn: ferros-bridge spawn touch.bin 00 --name touch --serve touch --hw usi2-spi --hw gpio-gpn0 --irq touch-int --power touch
//! Grant slots, in that order: 0 console, 1 the `touch` endpoint (serve), 2 the SPI port, 3 the GPIO bank with the interrupt line, 4 the interrupt, 5 the `touch` power switch.
//!
//! The `touch` endpoint. One op per call, first byte the op, and a contact record is 20 bytes (ferros_sys `touch::REC`; 12 until 2026-12-22, when the time came and every reader was rebuilt at once):
//! `id u8`, `phase u8` (0 enter, 1 move, 2 leave), `kind u8` (the controller's touch type — finger, glove, stylus, palm), `pressure u8` (A#0-255, the controller's own scale, passed through unscaled), `x u16 LE`, `y u16 LE`, `major u16 LE`, `minor u16 LE`, `at u64 LE` (when the driver read the report it came in, the timer's count as `ferros_sys::now` gives it: komodo's controller reports 240 times a second while a finger moves and a reader that looks once a frame cannot tell how far apart two places were taken without it). Coordinates are panel pixels, the same space the `display` endpoint takes and fluor hit-tests in, so nothing converts anywhere.
//!
//! - `0` CHANGES: the contact events this reader has not seen yet: a count byte, then that many records (at most 16), oldest first. This is what an event loop wants.
//!   Every reader has its own cursor over one ring of the latest 64 records (ring.rs; 2026-11-28, after the scribble pad's held call took every batch from Mahere's polls on the Pro): what one reader reads never leaves another's view. A reader is a process (the kernel's SYS_CALLER x2 = 1, `ferros_sys::caller_process`; on a kernel from before, the holds `caller` answers, which tell kists apart by their surfaces), first seen at the newest record, so it replays nothing from before its first call.
//!   A reader that keeps up gets every event; one slower than the controller (more waiting than a reply carries, or than the ring keeps) loses moves that a later record of the same contact supersedes, oldest first, never an enter, a leave or a contact's latest move (ring.rs `push` and `read`).
//!   `[0]` alone answers at once, with a count of 0 when nothing is new for this reader (every client before 2026-11-28 polled it so).
//!   `[0, 1]` (`WAIT`) is the doorbell (owner, 2026-11-28: "Touch, ideally doorbelled or event related of course"): with nothing new for this reader the call is held, its reply token kept, and answered with this reader's own records when the next contact event lands (the controller's, or an injector's), so an idle reader sits in its call and costs nothing. With records waiting for it, it answers in the same pass.
//!   A call held by a process that ends is dropped by the kernel with it (its token leaves this process's cspace); the tables here keep no more than the readers alive (`Readers::hold`, `Readers::cursor`).
//! - `1` HELD: the contacts on the glass *now* — a count byte, then that many records, phase always move. This is what "how hard is this control being pressed" wants, and it exists because the controller reports a contact entering, then only when something about it changes, then leaving: **a finger held perfectly still produces no events at all**. A delta-only endpoint would make every client rebuild this table, and get it wrong the same way the decay screen did before the owner caught it.
//! - `2` INFO: `x_max u16 LE`, `y_max u16 LE`, `slots u8`, `features u8`: the panel's largest coordinates, how many contacts the table holds, and what this server does past the ops above: bit 0 (`INFO_WAITS`), op 0's `WAIT` is held. A server from before answers the first five bytes, and treats `[0, 1]` as `[0]`.
//! - `3` INJECT, development builds only (docs/INPUT-INJECT.md, payloads/inject): `count u8`, then that many records as above without the time (12 bytes, ferros_inject `op::REC`; the driver gives each the time it lands) with the id a finger number (below `ferros_inject::FINGERS`) → `status u8` (0 taken, 1 refused), `injected u16 LE`. The records go into the table in order exactly as the controller's events do, so CHANGES and HELD serve them to every consumer alike; finger f takes the slot 15 − f. A batch is taken whole or not at all: refused when a finger enters while its slot is held (by a real finger or itself) or moves or leaves while it is not an injected contact. A real contact landing on an injected slot takes it over, and the injector's next record for it is refused.
//! - `4` INJECTED, development builds only: `injected u16 LE` (bit s: the contact in slot s is injected), `taken u32 LE` (injected records taken since this process started): the one place an injected contact differs from a real one, for diagnostics.
//! A production build (FERROS_PRODUCTION set at build time, as the kernel's and the display's) has neither op: they answer as unknown ops do.

#![no_std]
#![no_main]

extern crate alloc;

mod ring;

use alloc::vec::Vec;
use ferros_sys::{cap, console, delay_us, freq, mmio_read, mmio_write, now, recv, reply, NOTHING};
use ring::{Contact, Ring, REC, REC_IN, SLOTS};

// The record this serves is the one every reader takes it for.
const _: () = assert!(REC == ferros_sys::touch::REC && SLOTS == ferros_sys::touch::SLOTS);

const S_CONSOLE: u64 = 0;
const S_TOUCH: u64 = 1;
const S_SPI: u64 = 2;
const S_GPIO: u64 = 3;
/// The controller's interrupt line (kernel `touch-int`, gpn0-0): the loop waits on it instead of polling the pin.
const S_IRQ: u64 = 4;
/// The `touch` power switch: clocks, rails and reset (the kernel's touch.rs `power`).
const S_POWER: u64 = 5;

/// The SPI port thru its hardware grant, for ferros_spi (the kernel's `touch` switch sets it up with the same code): mode 0, no feedback delay, byte transfers inside the 64-byte FIFO, no DMA.
struct Spi(u64);
impl ferros_spi::Regs for Spi {
    fn rd(&self, off: usize) -> u32 {
        mmio_read(self.0, off as u64) as u32
    }
    fn wr(&self, off: usize, v: u32) {
        mmio_write(self.0, off as u64, v);
    }
    fn now(&self) -> u64 {
        now()
    }
    fn freq(&self) -> u64 {
        freq()
    }
}
/// The interrupt line is gpn0 pin 0; a GPIO bank's data register is at +4, and the line is active low.
const GPIO_DAT: u64 = 0x04;
const GPIO_CON: u64 = 0x00;
/// The bank's external-interrupt registers (pinctrl-exynos.h, relative to the GPIO_CUSTOM_ALIVE block the grant covers): control (a nibble per pin: 0 = low level), mask and pending.
const EINT_CON: u64 = 0x700;
const EINT_MASK: u64 = 0x900;
const EINT_PEND: u64 = 0xA00;

/// FTM5 commands (docs/oracle/TOUCH.md).
const FIFO_READ: u8 = 0x87;
/// Hardware-register read and write (32-bit address, big-endian; a read returns one dummy byte first) and the scan-mode command (ftsHardware.h, SPI variant).
const HW_REG_R: u8 = 0xFB;
const HW_REG_W: u8 = 0xFA;
const SCAN_MODE: u8 = 0xA0;
const EVT_SIZE: usize = 8;
/// Event identifiers are the HIGH NIBBLE of byte zero alone: the low nibble is payload, carrying the top two bits of the major axis.
const EVT_CONTROLLER_READY: u8 = 0x0;
const EVT_ENTER: u8 = 0x1;
const EVT_MOTION: u8 = 0x2;
const EVT_LEAVE: u8 = 0x3;

/// A development build (FERROS_PRODUCTION unset): the injection ops exist (payloads/display's `DEV`).
const DEV: bool = option_env!("FERROS_PRODUCTION").is_none();
/// Fingers an injector may hold (ferros_inject::FINGERS): finger f is slot 15 − f.
const INJECT_FINGERS: usize = 1 << 3;
/// Op 0's second byte: hold the call while nothing is new (the module's op list).
const WAIT: u8 = 1;
/// Op 2's sixth byte, bit 0: op 0's `WAIT` is held here.
const INFO_WAITS: u8 = 1;

/// The heap the readers' and held calls' tables grow in (`Readers`): as many as there are readers, no ceiling but what the device holds (ferros_sys::HEAP_DEVICE, docs/NO-CEILINGS.md step 3), the start one page, a few hundred holders' worth.
const HEAP_CEILING: usize = ferros_sys::HEAP_DEVICE;
const HEAP_START_LOG2: usize = 12;

#[cfg(target_arch = "aarch64")]
unsafe extern "C" {
    /// The end of .bss (payload.ld): the heap starts there, in the zeroed tail the kernel maps after it.
    static __bss_end: u8;
}
/// A WebAssembly build (docs/TOKA.md): the module's own heap base, as the map's and the display's builds take it.
#[cfg(target_arch = "wasm32")]
unsafe extern "C" {
    #[link_name = "__heap_base"]
    static __bss_end: u8;
}

#[global_allocator]
static ALLOC: ferros_heap::ArcHeap<ferros_heap::Kernel> = ferros_heap::ArcHeap::new(ferros_heap::Kernel);

struct Port {
    grants: u64,
    spi: ferros_spi::Spi<Spi>,
}

impl Port {
    fn new(grants: u64) -> Port {
        Port { grants, spi: ferros_spi::Spi { regs: Spi(cap(grants, S_SPI)), mode: 0, fb: 0 } }
    }
    /// True while the controller is asserting its interrupt line.
    fn irq(&self) -> bool {
        mmio_read(cap(self.grants, S_GPIO), GPIO_DAT) as u32 & 1 == 0
    }
    /// gpn0-0 as an external interrupt, unmasked, pending cleared: level-low for the FTM5 (the GIC line fires while the controller holds INT low), a falling edge for akita's Goodix (it pulses INT low once a frame: the tree's `irq-flags = 2`; the edge latches in the bank's pending bit until `irq_done`).
    fn irq_setup(&self, edge: bool) {
        let g = cap(self.grants, S_GPIO);
        mmio_write(g, GPIO_CON, (mmio_read(g, GPIO_CON) as u32 & !0xF) | 0xF);
        mmio_write(g, EINT_CON, (mmio_read(g, EINT_CON) as u32 & !0xF) | if edge { 2 } else { 0 });
        mmio_write(g, EINT_PEND, 1);
        mmio_write(g, EINT_MASK, mmio_read(g, EINT_MASK) as u32 & !1);
    }
    /// The line masked in the bank: it no longer reaches the GIC.
    fn irq_off(&self) {
        let g = cap(self.grants, S_GPIO);
        mmio_write(g, EINT_MASK, mmio_read(g, EINT_MASK) as u32 | 1);
    }
    /// The line handled: the bank's pending bit cleared, the GIC line unmasked.
    fn irq_done(&self) {
        mmio_write(cap(self.grants, S_GPIO), EINT_PEND, 1);
        ferros_sys::irq_ack(cap(self.grants, S_IRQ));
    }
    /// A command, then its reply, each inside the 64-byte FIFO, which is what keeps this DMA-free (ferros_spi `transact`). The controller's select is the controller's own, so no GPIO is touched here.
    fn transact(&self, cmd: &[u8], out: &mut [u8]) -> bool {
        self.spi.transact(ferros_spi::Cs::Native, cmd, out).is_ok()
    }
    /// Drain the event queue as the vendor interrupt handler does: one read for the first event, whose byte seven carries in its low five bits how many are still queued, then bursts of up to seven more (seven events and the dummy byte fill one 64-byte segment).
    /// Reading one event at a time races the queue cursor — the same event returns with its tail zeroed, which decodes as a contact at the top of the screen at zero pressure.
    fn drain(&self, buf: &mut [[u8; EVT_SIZE]; 32]) -> usize {
        let mut b = [0u8; 1 + EVT_SIZE * 7];
        if !self.transact(&[FIFO_READ], &mut b[..1 + EVT_SIZE]) {
            return 0;
        }
        if b[1] == 0x00 || b[1] == 0xFF {
            return 0;
        }
        buf[0].copy_from_slice(&b[1..1 + EVT_SIZE]);
        let mut n = 1;
        let mut queued = (buf[0][7] & 0x1F) as usize;
        while queued > 0 && n < buf.len() {
            let k = queued.min(7).min(buf.len() - n);
            if !self.transact(&[FIFO_READ], &mut b[..1 + EVT_SIZE * k]) {
                return n;
            }
            for i in 0..k {
                let e = &b[1 + i * EVT_SIZE..1 + (i + 1) * EVT_SIZE];
                if e[0] == 0x00 || e[0] == 0xFF {
                    return n;
                }
                buf[n].copy_from_slice(e);
                n += 1;
            }
            queued -= k;
        }
        n
    }
}

/// An event's contact fields, assembled as the vendor driver assembles them (`AREA_SCALE` is 16).
fn decode(e: &[u8; EVT_SIZE], phase: u8) -> Contact {
    Contact {
        id: (e[1] >> 4) & 15,
        phase,
        kind: e[1] & 0x0F,
        pressure: e[5],
        x: (((e[3] as u16) & 0xF) << 8) | e[2] as u16,
        y: ((e[4] as u16) << 4) | ((e[3] as u16) >> 4),
        major: ((((e[0] as u16 & 0x0C) << 2) | ((e[6] as u16 & 0xF0) >> 4)) * 16).min(4095),
        minor: ((((e[7] as u16 & 0xC0) >> 2) | (e[6] as u16 & 0x0F)) * 16).min(4095),
        at: 0,
    }
}

/// What is on the glass, and what has happened lately: the endpoint's state, whichever controller fills it.
struct Table {
    held: [Contact; SLOTS],
    down: u16,
    /// The latest records, for CHANGES (each reader's cursor is in `Readers`).
    ring: Ring,
    /// The lowest cursor of the readers known (`Readers::keep`), as of this pass: no reader needs a record older than it. Only ever behind the readers (cursors only move on, a new one starts at the newest), so a full ring never drops what a reader still needs on its account.
    keep: u64,
    /// Bit s: the contact in slot s came from an injector (op 3), not the controller. Diagnostics only (op 4): nothing served to a consumer carries it.
    injected: u16,
    /// Injected records taken since the process started.
    taken: u32,
    /// When this pass began, in the timer's counts: the loop wakes on the controller's line (or a client's call), so it is when a report read this pass was raised, less the wake.
    at: u64,
}

impl Table {
    /// One contact event from the controller. A real finger in a slot an injector held takes the slot over.
    fn push(&mut self, c: Contact) {
        self.injected &= !(1 << c.id);
        self.record(c);
    }
    /// Op 3: an injector's batch, `count` records at `recs` with finger numbers for ids, taken whole or refused whole (see the module's op list). Returns whether it was taken.
    fn inject(&mut self, recs: &[u8], count: usize) -> bool {
        // The order first, on copies: nothing is applied unless every record is in order.
        let (mut down, mut injected) = (self.down, self.injected);
        for r in recs.chunks_exact(REC_IN).take(count) {
            // WHY: the finger number is the caller's; a finger past INJECT_FINGERS has no slot (15 − f would leave the table's top half, and underflow past 15).
            if r[0] as usize >= INJECT_FINGERS {
                return false;
            }
            let bit = 1u16 << (SLOTS - 1 - r[0] as usize);
            match r[1] {
                0 if down & bit == 0 => {
                    down |= bit;
                    injected |= bit;
                }
                1 if injected & bit != 0 => {}
                2 if injected & bit != 0 => {
                    down &= !bit;
                    injected &= !bit;
                }
                _ => return false,
            }
        }
        for r in recs.chunks_exact(REC_IN).take(count) {
            let w = |at: usize| u16::from_le_bytes([r[at], r[at + 1]]);
            let c = Contact { id: (SLOTS - 1 - r[0] as usize) as u8, phase: r[1], kind: r[2], pressure: r[3], x: w(4), y: w(6), major: w(8), minor: w(10), at: 0 };
            self.record(c);
            self.taken = self.taken.wrapping_add(1);
        }
        self.injected = injected;
        true
    }
    /// One contact event, whoever made it: the held table updated, the event remembered in the ring (which makes room as ring.rs `push` says).
    /// Its time is this pass's (`at`): the controller's report read this pass, or an injector's batch taken in it.
    fn record(&mut self, mut c: Contact) {
        c.at = self.at;
        let id = c.id as usize;
        if c.phase == 2 {
            self.down &= !(1 << id);
        } else {
            self.held[id] = c;
            self.down |= 1 << id;
        }
        self.ring.push(c, self.keep);
    }
    /// The contact `id` has left, where it was last seen.
    fn leave(&mut self, id: usize) {
        let mut c = self.held[id];
        c.phase = 2;
        self.push(c);
    }
}

/// One reader of CHANGES: the process it is (`reader_of`) and its cursor, the number of the next record it has not read.
struct Reader {
    id: u64,
    cursor: u64,
}

/// One CHANGES call held (op 0 with `WAIT`): its reply token, its reader, and whether that reader is a kist, which reads nothing while nobody is present (the `blind` rule).
struct Held {
    token: [u8; 32],
    reader: u64,
    kist: bool,
}

/// Which reader the call `token` answers is, and whether it is a kist: the process behind it (its epoch, marked with `CALLER_PROCESS`), or on a kernel from before 2026-11-28 the holds `caller` answers (bits under 48: a kist's own surface slots tell kists apart; processes holding the same things read as one reader, as every reader did before the cursors), 0 with neither.
fn reader_of(token: &[u8; 32]) -> (u64, bool) {
    let holds = ferros_sys::caller(token);
    let kist = holds.is_some_and(|h| h & ferros_sys::CALLER_KIST != 0);
    let id = match ferros_sys::caller_process(token) {
        Some(epoch) => epoch | ferros_sys::CALLER_PROCESS,
        None => holds.unwrap_or(0),
    };
    (id, kist)
}

/// The readers known and the calls held, oldest first.
struct Readers {
    list: Vec<Reader>,
    held: Vec<Held>,
}

impl Readers {
    /// Where reader `id` is in `list`, a reader first seen added at the newest record. None when the device has no memory for its entry (said): the call is answered as if nothing were new.
    fn cursor(&mut self, grants: u64, id: u64, ring: &Ring) -> Option<usize> {
        if let Some(i) = self.list.iter().position(|r| r.id == id) {
            return Some(i);
        }
        // WHY: the table grows by one entry a reader, and a reader that ended is not known here (no token of a polling reader is kept to ask about); before it takes more memory, the entries already behind the base are dropped: those lost records anyway and start again at the newest like a new reader. A caught-up reader is never dropped (2026-11-29: it was, whenever a new reader came while it stood at the newest, and made again at the newest on its next call, so the map lost every tap that landed between, each time a capture or an injection spawned a helper process).
        if self.list.len() == self.list.capacity() {
            let (base, held) = (ring.base(), &self.held);
            self.list.retain(|r| held.iter().any(|h| h.reader == r.id) || r.cursor >= base);
        }
        if self.list.try_reserve(1).is_err() {
            console(grants, b"touch: no memory for a reader's cursor; its CHANGES answered empty\n");
            return None;
        }
        self.list.push(Reader { id, cursor: ring.newest() });
        Some(self.list.len() - 1)
    }
    /// The lowest cursor of the readers known, `newest` with none: the oldest record any of them still needs (`Table::keep`).
    fn keep(&self, newest: u64) -> u64 {
        self.list.iter().map(|r| r.cursor).fold(newest, u64::min)
    }
    /// Hold the call `token` answers for reader `reader` (known already, `cursor`). False when it could not be held (the device has no memory for its entry: said), and the caller answers it at once instead.
    fn hold(&mut self, grants: u64, token: &[u8; 32], reader: u64, kist: bool) -> bool {
        // WHY: a reader that ended with its call held is gone from the kernel (its token left this process's cspace) but not from here; before the table takes more memory, those are dropped (`caller_alive` asked now, at the moment the answer is needed, never on a clock). PROOF it is needed: a reader that starts, calls and ends again and again with no touch between would otherwise grow the table without end, since only an event answers a held call.
        if self.held.len() == self.held.capacity() {
            self.held.retain(|h| ferros_sys::caller_alive(&h.token) != Some(false));
        }
        if self.held.try_reserve(1).is_err() {
            console(grants, b"touch: no memory to hold a CHANGES call; answered at once\n");
            return false;
        }
        self.held.push(Held { token: *token, reader, kist });
        true
    }
    /// Every call held whose reader has records waiting, answered with that reader's own (ring.rs `read`), its cursor moved on. Two calls of one reader (two threads of a process) take turns: the second waits for the next event.
    /// A kist's call is not answered while nobody is present, nor while a request waits on the approve's screen over a person present (`Facts::glass_is_the_persons`; since 2026-12-08 an approve locks nothing, and the handle is typed on that screen all the same): it stays held, never answered empty (an empty answer would only bring its call straight back), and its cursor is moved to the newest record, so it never reads what was touched meanwhile (the attest screen's keyboard). A reply to a caller that has ended fails in the kernel and is dropped with the rest.
    fn answer(&mut self, ring: &Ring, out: &mut [u8]) {
        if self.held.is_empty() {
            return;
        }
        let present = ferros_sys::facts().glass_is_the_persons();
        let list = &mut self.list;
        self.held.retain(|h| {
            // A held call's reader is never dropped (`cursor`): a missing one is a bug here, and panics.
            let r = list.iter_mut().find(|r| r.id == h.reader).unwrap();
            if h.kist && !present {
                r.cursor = ring.newest();
                return true;
            }
            if !ring.has_new(r.cursor) {
                return true;
            }
            let len = ring.read(&mut r.cursor, out);
            reply(&h.token, &out[..len]);
            false
        });
    }
}

/// One line to the console, formatted without a heap.
struct Line {
    b: [u8; 160],
    n: usize,
}
impl core::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let k = s.len().min(self.b.len() - self.n);
        self.b[self.n..self.n + k].copy_from_slice(&s.as_bytes()[..k]);
        self.n += k;
        Ok(())
    }
}
macro_rules! say {
    ($g:expr, $($t:tt)*) => {{
        let mut l = $crate::Line { b: [0; 160], n: 0 };
        let _ = core::fmt::Write::write_fmt(&mut l, format_args!($($t)*));
        console($g, &l.b[..l.n]);
    }};
}

mod goodix;
mod syna;

/// Bring the controller up from cold, as the kernel's `touch::up` did until KERNEL-OUT.md move 1: the `touch` power switch (the port's clocks, reset low, DVDD, 1 ms, AVDD, 15 ms, reset high), then the probe's order from the oracle capture — the controller-ready event (up to 2 s), the GPIO6 fix-up (`FTS_GPIO6_UNUSED`: bit 7 of hardware register G#2000_00DE), the chip ID, and scan mode active with every sensing bit on (`A0 00 FF`, after the two-byte zero write to G#2000_0000 the controller needs before a mode change). Each step goes to the console; a step that fails is said and the rest still run, as the kernel's did.
fn bring_up(p: &Port, grants: u64) -> bool {
    if !ferros_sys::power(cap(grants, S_POWER), true) {
        console(grants, b"touch: the power switch failed (port clock gated, or a rail)\n");
        return false;
    }
    let t0 = now();
    let mut ready = false;
    while now().wrapping_sub(t0) < 2 * freq() {
        let mut b = [0u8; 1 + EVT_SIZE];
        if !p.transact(&[FIFO_READ], &mut b) {
            console(grants, b"touch: SPI transfer failed waiting for the controller\n");
            return false;
        }
        // An empty FIFO reads as all zeroes or all ones; zero shares its high nibble with controller-ready, so nothing-pending is ruled out first.
        if b[1] == 0x00 || b[1] == 0xFF {
            delay_us(4000);
        } else if b[1] >> 4 == EVT_CONTROLLER_READY {
            ready = true;
            break;
        }
    }
    let ms = now().wrapping_sub(t0) * 1000 / freq();
    if !ready {
        say!(grants, "touch: no controller-ready event in 2 s\n");
        return false;
    }
    say!(grants, "touch: controller ready after A#{ms} ms\n");
    let mut g = [0u8; 2];
    if p.transact(&[HW_REG_R, 0x20, 0x00, 0x00, 0xDE], &mut g) && p.transact(&[HW_REG_W, 0x20, 0x00, 0x00, 0xDE, g[1] | 0x80], &mut []) {
        say!(grants, "touch: GPIO6 register G#{:02X} -> G#{:02X}\n", g[1], g[1] | 0x80);
    }
    let mut id = [0u8; 9];
    if p.transact(&[HW_REG_R, 0x20, 0x00, 0x00, 0x00], &mut id) {
        say!(grants, "touch: chip ID G#{:02X}{:02X}, fw G#{:02X}{:02X}\n", id[1], id[2], id[6], id[5]);
    }
    let scanning = p.transact(&[HW_REG_W, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00], &mut []) && p.transact(&[SCAN_MODE, 0x00, 0xFF], &mut []);
    say!(grants, "touch: scan mode {}\n", if scanning { "set" } else { "failed" });
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn payload_main(grants: u64, _input: u64, _input_len: u64) -> ! {
    // The bring-up's console lines format through tables of absolute addresses: apply the payload's relocations first.
    unsafe { ferros_sys::relocate() };
    // The heap (the held calls' table), before anything allocates.
    unsafe { ALLOC.init((&raw const __bss_end) as usize, _input as usize, _input_len as usize) };
    let p = Port::new(grants);
    // akita carries a Goodix where husky has the FTM5 (fact 84; goodix.rs): the same port, reset and rails, its own protocol.
    let akita = ferros_sys::facts().board() == Some(2);
    let mut gdx = None;
    // komodo carries a Synaptics S3908 (fact 84; syna.rs): the same port and interrupt line, its own protocol.
    let komodo = ferros_sys::facts().board() == Some(3);
    let mut syn = None;
    // Up to three tries, the controller switched fully off between them: after the jump from Android (the controller still in Android's session) the first bring-up found no controller-ready event, and a restart of this process brought it up (2026-11-01).
    for attempt in 0..3 {
        let up = if akita {
            gdx = goodix::bring_up(&p, grants, cap(grants, S_POWER));
            gdx.is_some()
        } else if komodo {
            syn = syna::bring_up(&p, grants, cap(grants, S_POWER));
            syn.is_some()
        } else {
            bring_up(&p, grants)
        };
        if up {
            break;
        }
        if attempt < 2 {
            console(grants, b"touch: powering the controller off and trying again\n");
            ferros_sys::power(cap(grants, S_POWER), false);
            delay_us(64_000);
        }
    }
    console(grants, b"touch: serving the touch endpoint\n");
    let mut t = Table { held: [Contact::default(); SLOTS], down: 0, ring: Ring::new(), keep: 0, injected: 0, taken: 0, at: 0 };
    // Room for an injection batch: the op, the count and a record per finger an injector may hold.
    let mut msg = [0u8; 2 + REC_IN * INJECT_FINGERS];
    let mut out = [0u8; 1 + REC * SLOTS];
    let mut token = [0u8; 32];
    let mut readers = Readers { list: Vec::new(), held: Vec::new() };
    let tick = freq() / 128;
    p.irq_setup(akita);
    // komodo with no controller answering: nothing here reads a message, so a line the controller holds low would fire on every pass; it stays masked in the bank and the loop runs on its tick.
    if komodo && syn.is_none() {
        p.irq_off();
    }
    let mut screen_off = false;
    let mut rate = Rate { first: 0, last: 0, reports: 0, events: 0, short: u64::MAX, long: 0 };
    // akita: the line fired since the last pass (an edge, gone by the time the pin could be read).
    let mut fired = false;
    loop {
        // The process watchdog's pet, once a pass (ferros_sys::pet; measuring, `diag pets`).
        ferros_sys::pet();
        t.at = now();
        // Screen off, sensing off (owner, 2026-10-25: lean power): the controller stops scanning while the screen is dark and starts again when it comes back, as the vendor driver's mode handler does on screen down/up — scan mode active with every sensing bit clear (`A0 00 00`) or set (`A0 00 FF`), each after the two-byte zero write to G#2000_0000 the controller needs before a mode change. The FTM5's commands only: akita's Goodix sleeps by a command through its command address (`brl_suspend`), and komodo's Synaptics by its own (`syna_tcm_sleep`, commands G#2C and G#2D); neither is written yet, and both keep scanning.
        let off = ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) == 1;
        if off != screen_off && !akita && !komodo {
            p.transact(&[0xFA, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00], &mut []);
            p.transact(&[0xA0, 0x00, if off { 0x00 } else { 0xFF }], &mut []);
        }
        screen_off = off;
        // The oldest record any reader still needs, for this pass's events.
        t.keep = readers.keep(t.ring.newest());
        // The controller first, so a client's call is answered from a table that is already current.
        let (before, was_down) = (t.ring.newest(), t.down);
        if let Some(g) = gdx.as_mut() {
            if fired || p.irq() {
                g.frame(&p, &mut t);
            }
        } else if let Some(s) = syn.as_mut() {
            if p.irq() {
                s.event(&p, &mut t);
            }
        } else if !komodo && p.irq() {
            let mut batch = [[0u8; EVT_SIZE]; 32];
            let n = p.drain(&mut batch);
            for e in batch[..n].iter() {
                let phase = match e[0] >> 4 {
                    EVT_ENTER => 0,
                    EVT_MOTION => 1,
                    EVT_LEAVE => 2,
                    // Status, controller-ready and error events carry no contact.
                    _ => continue,
                };
                t.push(decode(e, phase));
            }
        }
        // The controller's report rate, measured (owner, 2026-12-22: "I do need to know what max freq is"): a pass whose read put records in the ring is one report, its time the read's end.
        // Said at the lift of the last finger: the reports and events of the touch, its length, and the shortest, mean and longest gap between reports.
        let events = t.ring.newest() - before;
        if events != 0 {
            let at = now();
            if was_down == 0 {
                rate = Rate { first: at, last: at, reports: 0, events: 0, short: u64::MAX, long: 0 };
            } else {
                let gap = at - rate.last;
                if gap < rate.short {
                    rate.short = gap;
                }
                if gap > rate.long {
                    rate.long = gap;
                }
                rate.last = at;
            }
            rate.reports += 1;
            rate.events += events;
            // A touch of one report has no gap to say.
            if t.down == 0 && rate.reports > 1 {
                let us = |ticks: u64| ticks * 1_000_000 / freq();
                let whole = us(rate.last - rate.first);
                say!(grants, "touch: A#{} reports (A#{} events) in A#{} us: gaps A#{} shortest, A#{} mean, A#{} longest, us\n", rate.reports, rate.events, whole, us(rate.short), whole / (rate.reports - 1), us(rate.long));
            }
        }
        // The events that landed, to the calls held for them.
        readers.answer(&t.ring, &mut out);
        // Then any client waiting. `recv` polls, so the loop never blocks and the table keeps moving.
        let n = recv(cap(grants, S_TOUCH), &mut msg, &mut token, true);
        // A kist reads no contacts while nobody is present (the audit of 2026-11-24), nor while a request waits on the approve's screen over a person present (`Facts::glass_is_the_persons`): the kists run on under the attest screen, and every kist holds this endpoint (the implicit set), so one could otherwise read where the handle is typed on the attest screen's keyboard. Until 2026-12-08 an approve locked the device and "nobody present" covered both; since then the person stays present thru an approve (owner: "So back button needs to actually go back"), and the kernel says that one waits (fact 91). Answered as an empty glass, the changes left for the system's readers; asked of the kernel only for a kist's call (SYS_CALLER, then fact 83). A call the kernel cannot name (no SYS_CALLER) is served as before: the attest screen itself must never go blind.
        let got = n != NOTHING && n != 0;
        let blind = got && matches!(msg[0], 0 | 1) && ferros_sys::caller(&token).is_some_and(|h| h & ferros_sys::CALLER_KIST != 0) && !ferros_sys::facts().glass_is_the_persons();
        if got && msg[0] == 0 {
            let (id, kist) = reader_of(&token);
            // WHY the length: a one-byte `[0]` leaves the buffer's second byte as the last message wrote it, which is no word of this caller's.
            let wait = n >= 2 && msg[1] & WAIT != 0;
            match readers.cursor(grants, id, &t.ring) {
                // Held: answered by `readers.answer`, at the end of this pass when records wait for this reader, else when the next event lands.
                Some(_) if wait && readers.hold(grants, &token, id, kist) => {}
                // Blind (above): answered as an empty glass, and what was touched meanwhile skipped for good.
                Some(i) if blind => {
                    readers.list[i].cursor = t.ring.newest();
                    out[0] = 0;
                    reply(&token, &out[..1]);
                }
                Some(i) => {
                    let len = t.ring.read(&mut readers.list[i].cursor, &mut out);
                    reply(&token, &out[..len]);
                }
                None => {
                    out[0] = 0;
                    reply(&token, &out[..1]);
                }
            }
        } else if blind {
            out[0] = 0;
            reply(&token, &out[..1]);
        } else if got {
            let len = match msg[0] {
                1 => {
                    let mut k = 0;
                    for id in 0..SLOTS {
                        if t.down >> id & 1 == 1 {
                            let mut c = t.held[id];
                            c.phase = 1;
                            c.write(&mut out[1 + k * REC..1 + (k + 1) * REC]);
                            k += 1;
                        }
                    }
                    out[0] = k as u8;
                    1 + k * REC
                }
                2 => {
                    // The panel's largest coordinates: husky's HK3 1344 × 2992, akita's AK3B 1080 × 2400 (its tree's panel-max-x/y), komodo's 1344 × 2992 as husky's (its tree's `goog,display-resolution`; syna.rs scales the firmware's coordinates onto it).
                    let (xm, ym): (u16, u16) = if akita { (1079, 2399) } else { (1343, 2991) };
                    out[0..2].copy_from_slice(&xm.to_le_bytes());
                    out[2..4].copy_from_slice(&ym.to_le_bytes());
                    out[4] = SLOTS as u8;
                    out[5] = INFO_WAITS;
                    6
                }
                3 if DEV => {
                    let count = msg[1] as usize;
                    // WHY: the count is the caller's; records it names past the bytes it sent were never sent (the kernel cuts a message to this buffer, so a count past INJECT_FINGERS lands here too).
                    let taken = 2 + count * REC_IN <= n as usize && t.inject(&msg[2..2 + count * REC_IN], count);
                    out[0] = if taken { 0 } else { 1 };
                    out[1..3].copy_from_slice(&t.injected.to_le_bytes());
                    3
                }
                4 if DEV => {
                    out[0..2].copy_from_slice(&t.injected.to_le_bytes());
                    out[2..6].copy_from_slice(&t.taken.to_le_bytes());
                    6
                }
                _ => {
                    out[0] = 0;
                    1
                }
            };
            reply(&token, &out[..len]);
        }
        // An injector's batch (op 3) lands here, and a call held this pass may have found records waiting for its reader: both answered now.
        readers.answer(&t.ring, &mut out);
        // Until the controller raises its line, a client calls (the kernel ends the wait early for the endpoint's poller), or the tick — whichever first. The line is masked from firing to `irq_done`; the drain above has emptied the FIFO by then, so INT is high again.
        // A finger is the world: the watchdog's clock paused while waiting for one (ferros_sys::irq_wait_world).
        fired = ferros_sys::irq_wait_world(cap(grants, S_IRQ), now() + tick) == 0;
        p.irq_done();
    }
}

/// One touch's reports, first finger down to last finger up: the first's and the last's time in timer ticks, how many reports and events, and the shortest and longest gap between two reports in ticks.
struct Rate {
    first: u64,
    last: u64,
    reports: u64,
    events: u64,
    short: u64,
    long: u64,
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    ferros_sys::panic_report(env!("CARGO_BIN_NAME"), info)
}

// The entry and its image header (ferros_sys::entry!: the kernel sizes the arc from the image and its .bss).
ferros_sys::entry!(payload_main, grows HEAP_CEILING, starts HEAP_START_LOG2);
