# kohi on ferros: one pool, every source

Status, 2026-12-08: a survey and a plan. Nothing here is built, nothing was run on a device, and no code was changed.
It was read from the code and the docs of this tree, from the kohi crate at its commit e24135a (`/mnt/Harbor/Code/kohi`), and from fgtw `IDENTITY.md`.
Whatever was inferred and not verified is marked **(inferred)** or **(not verified)** where it stands, and listed again at the end.
Its neighbours: KOHI-SOURCES.md (the source table of 2026-10-15, which section 1 extends), IRA-ENTROPY-SOURCES.md (the ira's per-die sources: identity, not randomness), KEY_REGISTERS.md, AUTH.md, PRESENCE.md "The extra egg", SENSORS.md, fgtw IDENTITY.md section 1.

The owner, 2026-12-08:
- kohi is to be the one generator for keys everywhere: ferros, and Photon on Android, Windows, macOS and Linux.
- "accelerometer, magnetometer, barometer, temperature and really anything we can get our hands on without permissions ... the more eggs the better"
- Of ferros: "ferros itself we can pick whatever we want and make a dedicated TRNG for things that need it."
- An identity's mint records what it was made from.

Two things carry one name.
**KOHI** in capitals is the kernel's generator of today (`kernel/src/kohi.rs`, PIPE's state name, GLOSSARY.md).
**kohi** in lower case is the new crate: a `no_std` pool that mixes every reading of every source into BLAKE3, credits a physical source by measurement (`pool.physical(name, family)`, `pool.sample(source, reading)`), credits a generator by its caller's claim (`pool.conditioned(name, family, claim)`, `pool.block`), refuses a draw for a key until the rule's credit comes from enough independent families (`Rule::KEY`: 2^9 bits in all, 2 families holding 2^6 each), and answers a report with every draw.

## 0. The kernel's KOHI today, and who calls it

**What it is** (`kernel/src/kohi.rs`, A#340 lines).
- Each source gathers W = 2^16 one-bit samples.
- Each buffer must pass three tests with ring_health.v's parameters: the repetition count (no run over A#32), the adaptive proportion (at most A#614 of A#1024), and the popcount of 7 levels of GF(2) differencing inside A#32000 to A#33536.
- The sources: the firmware TRNG (SMCCC `TRNG_RND64`, G#C400_0053, A#192 bits a call), RNDR (absent on the Tensor G3, CPU-FEATURES.md), and CPU timing jitter (the parity of a PMCCNTR delta over 4 loads into a 1 MiB working set).
- The threshold: at least half of the sources present must be healthy, else no value.
- The healthy buffers are XORed and BLAKE3 `derive_key` under the caller's context gives A#256 bits.
- It is a one-shot gather: nothing is kept between calls, nothing is credited, and no report beyond the three `Health` words leaves it.

**Read from the code, a weakness the family rule would close.**
With RNDR absent, at most 2 sources are present.
When the firmware TRNG refuses, 1 source is present and 1 healthy, and `healthy * 2 < present` is false: jitter alone carries the gather.
That is the case for every gather after the wairua's on a session jumped from Android: the wairua's draw wipes the hv's TRNG pool (`wairua.rs`, `wipe_jump_pool`), after which `trng_words` answers false, so a new device secret's fresh egg there is jitter only (mixed with the wairua's stream, which had both).
Not run on a device; a cold boot keeps the firmware's own TRNG and is not affected.

**The call sites.**

| Caller | What it draws | When | Cost today |
|---|---|---|---|
| `kohi::start_early` (`main.rs`, before the gate; not after a jump) | the TRNG's 2^16 bits, on worker 3 beside the boot | as early as the page tables allow | A#329 ms of SMCs (2026-11-01), off the boot path |
| `wairua::draw` → `kohi::gather("ferros.wairua.husky.v1")` (`wairua.rs`) | the wairua: the power session's secret, held in registers (`keys::set`) | once a power session: at the gate (`ready.rs`, during "Ready?", and at once on a production build), else the first of the service loop's first pass (`service.rs`), an identity unlock (`kvault.rs`), the first spawn or the first entropy syscall | the wairua step waits for worker 3's words, to about A#339 ms after the press (BOOT.md); jitter A#15 ms (KOHI-SOURCES.md, 2026-10-15); `diag` prints `KOHI_MS` and each source's microseconds |
| `kvault::fresh_secret` → `kohi::gather("ferros 2026-11-24 device secret egg v0")` | the fresh egg of a new device-only secret, mixed with the wairua's stream (`ferros_pieces::kv::device_secret_mix`) | an identity's first unlock on the device, and every renewal | "about a third of a second" under the kernel lock (its own comment): the TRNG is gathered inline here |
| `keys::random` → `kohi::trng_words` (`keys.rs`) | mask and nonce words for the key registers, before the wairua is held | setting the ira and the wairua into registers at boot | about A#1.3 ms a call (2026-10-28); when the TRNG refuses it falls to the counter and counts `WEAK_MASKS` |
| hv (`hv/src/main.rs`, the jump) | A#1278 TRNG words into a pool for ferros (KOHI's A#1024, the key self-test, room) | just before ferros starts from Android | the hv's own SMCs |

**What rests on the wairua, and so on that one gather.**
- The entropy syscall (`SYS_ENTROPY`, 6; `process.rs`): BLAKE3 keyed from the wairua over a kernel counter, at most A#4096 bytes a call, ERR with no wairua.
- The capability tokens' MAC key (`CAP_KEY_CONTEXT`), so the first spawn needs it.
- The session root handed to system processes (`SESSION_ROOT_CONTEXT`).
- The vault's nonces (`wairua::TrngNonce`).
- The key registers' masks once it is held (`keys::random`).
- The second egg of every device-only secret (`keys::stream`).

**What does not draw from KOHI.**
The ira (`ira.rs`) is derived from fuses, devinfo and the UFS serial: it binds, it is not random.

**Before or after sensors.**
Every draw above but a late renewal can run before any driver exists: the wairua is drawn at the gate, and init starts the drivers after it.
So the boot's keys rest on the processor and the firmware alone, today and under any plan.

## 1. The sources, no person's permission asked

Families name what a source shares its noise with (kohi's meaning).
A second column is needed on ferros: **the path**, what stands between the physics and the reader, because a firmware in the path could hand over chosen numbers (section 2).
Rates are the rates the drivers already take; nothing here adds a read.
"Raw word" is what would go to `pool.sample`.

### Read by the kernel itself

| Source | Family | Read today | Rate | Raw word | Available |
|---|---|---|---|---|---|
| CPU timing jitter | processor | `kohi.rs` `jitter_words` (PMCCNTR around 4 loads) | on demand; 2^16 samples in A#15 ms | the whole PMCCNTR delta (today only its parity is kept) | from the first instruction, both boards |
| Interrupt arrival times | each device's own clock against the processor's | nowhere as a source; every IRQ enters the kernel (`irqarm.rs`, `process.rs` `irq_wait`) | as they come: the AoC's doorbell some A#160 a second, the panel's TE, touch, the UFS, USB, the radios | the counter at entry | once drivers run; the keys' and the timer's from boot |
| Firmware TRNG (EL3) | firmware generator | `kohi.rs` `trng_words` | A#192 bits in about 1 ms | a generator: `pool.block`, by claim | cold boot: from the start; after a jump: only the hv's pool, until the wairua is drawn |
| RNDR | (absent) | `kohi.rs` `rndr_words` | none | none | not on the Tensor G3 |
| Fuel gauge (MAX77759 on the AP's hsi2c_11, target G#36) | battery | `hsi2c.rs` `gauge::sample`, from `service.rs` `gauge_poll` | every 2 s with the screen on, every A#64 s dark | the raw A#16 bit words: VCELL (A#78.125 µV a count), CURRENT (A#312.5 µA a count), TEMP, the averages | once the service loop runs; before attest |
| SoC temperature (TMU over ACPM, 7 zones) | SoC thermal | `thermal.rs` `poll` → `acpm::tmu_read` | once a second, A#28 µs a zone | whole degrees C: expect almost nothing | once the service loop runs |
| The PMICs' power meters (ODPM, s2mpg14 and s2mpg15 over ACPM) | supply rails | `odpm.rs`, only during a `diag odpm` sweep | none in normal running | the A#41 bit energy accumulators | only if something reads them; a read riding the gauge's poll would be new work |
| RTC against the counter (s2mpg14 over ACPM) | the RTC's crystal against the SoC's | `rtc.rs`, at the service's start and every hour | once an hour | the counter at a second's edge | too slow to matter; listed for completeness |
| MCT against a divided PLL (IRA-ENTROPY-SOURCES.md, G#100D_0000) | SoC clocks | nowhere | none | a count ratio | not built; KOHI-SOURCES.md "later" |

### Read by a system service

| Source | Family (noise) | Path | Read today | Rate | Raw word | Available |
|---|---|---|---|---|---|---|
| Accelerometer (ICM45631) | IMU | AoC firmware | `payloads/sensors` `usf.rs` (sample events), the motion mailbox | every 2^4 ms | 3 f32 as bits, the AoC's timestamp | once the AoC is online (A#675 ms after its start; init starts sensors with the shell, before attest **(inferred)**) |
| Gyroscope (ICM45631) | IMU | AoC firmware | not subscribed (`diag usf subh` only) | none | 3 f32 | would need a subscription |
| IMU temperature | IMU | AoC firmware | not subscribed | none | 1 f32 | as above |
| Gravity, linear acceleration, rotation vectors | IMU (fusions of it: no eggs of their own) | AoC firmware | gravity every A#10 ms | | | mixed, never credited |
| Magnetometers (MMC5633, 2) | magnetometer | AoC firmware | `usf.rs`, the motion mailbox's field | every 2^6 ms, continuous | 3 f32 | once the AoC is online |
| Barometer and its temperature (ICP20100) | barometer | AoC firmware | not subscribed | none | 1 f32 each | would need a subscription |
| IR thermometer (MLX90632; the Pro only **(not verified for the 8a)**) | thermopile | AoC firmware | `usf.rs`, the thermo mailbox | A#64 a second and A#20 a second, batched to about 4 publishes a second | the 4 raw words a sample (object signal 2, ambient 2), 2 f32 | once the AoC is online; the owner, 2026-11-20: "open, no permission necessary" |
| Front light sensor (TMD3719), ferros's own driver | photodiodes under the panel | AoC as bus master only (USF I2C); the counts are the chip's | `payloads/sensors` `tmd3719.rs`, the light mailbox's chip block; `payloads/display` `ambient.rs` reads it | A#91 integrations a second, 8 channels (6 non-zero on the desk) | the FIFO's A#24 bit counts: the only AoC-side source whose word is the chip's own ADC count | once the display has TE2 on and the AoC is online; the Pro (the 8a's part **not verified**) |
| Rear spectral and flicker sensor (VD6282) | rear photodiodes | AoC firmware | `usf.rs`, the light mailbox | every A#200 ms | A#16 floats | once the AoC is online |
| TMD3719 temperature | (the chip's die) | AoC firmware | not subscribed since Google's driver was cut | none | | gone with Google's driver |
| Touch contacts (FTM5 on the Pro, Goodix on the 8a) | the person's hand, and the controller's scan clock | ferros's own driver over SPI | `payloads/touch` `main.rs` (the contact decode), `goodix.rs` | only while a finger is down | pressure, major, minor, x, y, and the counter at the event | from the attest screen on; a typed handle is exactly this (PRESENCE.md "The extra egg") |
| Touch raw frames (the mutual-capacitance map) | touch sensor noise | ferros's own driver | nowhere: the driver reads events only | none | a frame of counts | not built |
| WiFi signal (BCM4398): RSSI and `phy_noise` per BSS | 2.4/5/6 GHz air | Broadcom firmware | `payloads/pcie1` `main.rs` (`wl_bss_info` +A#78, +A#80) | per scan result | 2 small integers a BSS | when WiFi is on and scanning |
| Modem signal (Exynos 5300) | cellular air | modem firmware | `payloads/modem` `modem.rs` (`IND_SIGNAL_STRENGTH` G#0906, asked every 2 s while registered with the screen on) | every 2 s | the indication's bytes | when the modem is registered |
| Bluetooth advertising RSSI | 2.4 GHz air | Broadcom firmware | `payloads/bt` `main.rs` (LE advertising reports) | per report while scanning | 1 byte | only while something scans |
| The panel's frame times (TE) | the panel's oscillator against the SoC's | ferros's display | the frame mailbox's `AT` | a frame | the counter at the frame | from the first frame |
| The AoC's timestamps against ferros's counter | the AoC's clock against the AP's | AoC firmware | every sample event carries both | every event | the difference | once the AoC is online |

**What the rows say together.**
- At boot, before any driver: two families, the processor and the firmware's generator. That is what KOHI has now.
- From the service loop's first second: the battery's gauge, read over the AP's own bus with no firmware between. It is slow (a word every 2 s), so it adds an egg over minutes, not at boot.
- From the attest screen on **(inferred)**: the IMU, the magnetometers, the thermopile, the two light sensors, touch. This is where "the more eggs the better" is met, and it is in time for everything a person's keys need, since those are minted after attest.
- The barometer, the gyroscope and the IMU's temperature stream only if subscribed. A subscription is a new reading, and no USF unsubscribe is known (SENSORS.md), so each is a standing cost on the AoC: the owner's call (section 7).
- Every AoC sensor is a float the AoC's firmware computed, never the chip's word, the TMD3719 alone excepted. The estimator sees the low byte of the difference of the f32's bits **(inferred: nobody has looked at what that byte carries for a filtered, scaled float)**; section 6 measures it.

### Not proposed: a person expects an indicator, or a right gates it

- **The microphones** (`payloads/audio` `mic.rs`, the mic mailbox): thermal noise at some A#100 to A#200 kbit a second (KOHI-SOURCES.md, an estimate). The mic right is asked and the beads show it (privacy indicators, decided). Never opened for entropy.
- **The cameras** (4 modules; dark frames, optical-black pixels): the richest source on the device. A camera that is on shows it. Never opened for entropy.
- **GNSS** (`payloads/gps`: C/N0 per satellite, a fix a second): "where you are" is an asked right, and the chip is on only under a holder's claim. Never started for entropy.
- **If one of these is already on by the person's own act**, its driver's readings could be mixed (and credited) while it runs, since nothing is opened and nothing leaves the hash. That is a question for the owner (section 7), not a proposal.

**Motion is not in this list, with a note.**
Whether a kist reading motion is a right asked once is open (SENSORS.md "The motion mailbox": "proposed and not decided").
That question is about what a kist learns. The pool learns nothing anyone can read back, so the kernel mixing the accelerometer needs no answer to it.

## 2. Where the pool lives

What any answer must hold to:
- The kernel needs keys before any service exists (section 0).
- A feeder must not be able to lower credit or learn the state. kohi's hash makes a hostile feed harmless to the mix: readings are only ever added. Credit is the exposure: a feeder that sends numbers from a formula earns whatever the estimator measures in them, and the estimator cannot tell a formula from noise.
- No timers and no polling: feeding rides on readings the drivers already take.
- No fixed ceilings: sources are a `Vec`, and no cap is put on how many there are or how much is fed.
- Neither secret has a RAM copy today (KEY_REGISTERS.md). A pool's BLAKE3 state in kernel memory is a secret in DRAM.

### Option 0: the pool in the kernel (recommended)

- One `kohi::Pool` in the kernel, made at boot, living for the power session.
- The kernel's own sources feed it directly: the jitter's whole deltas, the TRNG as a generator, the gauge's words inside `gauge_poll`, the TMU's inside `thermal::poll`, the counter at interrupt entry.
- A service's readings come in at the moment it publishes. A mailbox's writer already makes one kernel call a publish: the `SYS_WAKE` on its sequence word, which the kernel recognises as the writer's own (`process.rs` `mbox_wake_word`, by the writer's epoch). At that call the kernel reads the payload words it already maps and samples them. No new syscall, no new right, nothing for a driver to forget.
- **Who may feed, and under which names.** The source's name and family come from the kernel's table of mailboxes, never from the caller. The writer is whoever holds the `<name>-mailbox` region, which the kernel grants with the driver's right (motion, thermo and light with the Sensors right). A kist is never a writer, so a kist never earns credit.
- For what has no mailbox (touch events, the radios' signal words): either a feed call behind a capability the kernel binds to one source name at the grant (init's grants, the release's signed program set), or a mailbox for it. A feed call is the smaller change; `mix` (never credited) is enough until section 6 says the source is worth crediting.
- **The path column becomes a rule the kernel checks.** kohi's `Rule` counts families and cannot say "one of them must be mine". The kernel reads the report before it accepts a draw and also asks that some credit came from a source with no firmware in its path (jitter, the gauge, touch, the TMD3719's counts). Without this, a key drawn after attest could rest on "IMU" and "magnetometer" as two families while both are numbers the AoC's firmware chose.
- **The state in DRAM.** Every output is mixed with the wairua in the registers, as `fresh_secret` does today with `device_secret_mix`: `keys::stream(context, pool's bytes)`. Someone who reads the pool's state out of memory still lacks the wairua, and the wairua itself is the pool's first draw. kohi's `squeeze` already ratchets, so what was drawn before is not recoverable from the state.
- **A refused draw is never a wait.** Jitter is gathered by computing, so the kernel can always work for what it lacks on the caller's own time, as kohi's README loop does. The sensors only make that work shorter and the families more.
- Cost: kohi (and its estimator, A#64 compares and one hash update a reading) inside the kernel lock on every publish, some hundreds a second with everything streaming **(not measured)**. A path dependency on a sibling repo, built `--no-default-features --features pure`, as the kernel takes BLAKE3.
- Cost: the mailbox holds the newest sample, not every sample, so a batched source (the thermometer: A#29 samples an event, one publish) gives the kernel one reading a publish. Enough for credit over seconds; the ring planned for motion (SENSORS.md) would give all of them.

### Option 1: a kohi service

- A process holding the pool, the drivers calling it, everyone asking it for bytes.
- It cannot serve the wairua, the capability key or the first spawn: it does not exist yet. So the kernel keeps a generator of its own anyway, and there are two.
- Its state is a process's memory, not the registers' neighbour, and a restart loses it.
- The kernel would have to trust bytes from EL0 for its own keys, or never use them.
- Not recommended.

### Option 2: the kernel's pool, and an app's own beside it

- Photon carries kohi on every platform, with the platform's generator as one conditioned source (kohi's `os` feature over getrandom).
- On ferros that already works: getrandom's custom backend is `ferros_rt`'s, which is the entropy syscall (section 4). Photon's own pool would then hold "the kernel's pool" by claim and its own jitter, as `payloads/fgtw` `person_eggs` does by hand today (the kernel's bytes, an EL0 jitter egg, the fleet key).
- It costs nothing to allow and it is what an unported app gets. But on ferros the kernel's report is the better record, so the ported path should ask the kernel for the key draw itself (section 4).

**Recommendation: option 0, with option 2 as what falls out for code that does not know ferros.**

## 3. The one-bit health stack

kohi's measure and KOHI's tests answer different questions.
The tests pass or fail 2^16 bits of a binary source against fixed bounds: they are PIPE's, written for raw ring bits.
The measure estimates bits a reading from byte symbols and credits accordingly; on a one-bit source it gives under half a bit a reading (kohi's own test), and on a generator's output it says nothing, by design.

### Way 0: the stack stays in the kernel as the judge of the binary sources (recommended now)

- The firmware TRNG: gathered as today, judged as today. Healthy: `pool.block` under its claim. Failed: `pool.mix`, no credit, and the report's line reads silent while the flash log says why.
- What changes is how much is gathered. A claim of 2^8 bits needs 2 SMCs, not A#342, so the boot stops spending A#329 ms on a core for it. But the tests need their 2^16 bits to mean anything. The middle: judge the TRNG on worker 3 as today, off the boot path, and let the boot's first draw go ahead on the first block's claim plus jitter, with the verdict reaching the pool when it lands. Whether a key may be drawn before the verdict is the owner's (section 7).
- Jitter leaves the one-bit stack: its whole delta goes to `pool.sample` and kohi measures it. The parity fold threw away most of the reading.
- The "half of the sources present" threshold goes: kohi's rule replaces it, and the weakness in section 0 with it.
- Nothing in kohi changes. `kernel/src/kohi.rs` shrinks to `health`, `trng_words` and the jump pool.

### Way 1: the stack moves into the kohi crate

- A third class beside physical and conditioned: a binary source, judged by RCT, APT and the differencing levels, dead when it fails.
- Every platform gets it. On Android, Windows, macOS and Linux nothing is a raw binary source, so it would run only over generators' outputs, where passing proves little.
- It is the right home once PIPE exists: its 16 rings are raw binary sources, the tests are its own, and ferros and anything else holding a PIPE would judge them with one code.
- It changes a crate another session is writing now, and the crate's premise ("no measurement can tell a good generator from one seeded with zeros") argues against judging generators at all.

**Recommendation: way 0 now; way 1 when a real binary source (PIPE) is in hand, moved as it is.**

## 4. The entropy syscall and std

**Today.**
- `SYS_ENTROPY` (6): the wairua's keyed stream over a counter, for any process holding an Entropy capability. One gather at boot stands behind every byte for the whole power session.
- The capability: `Grant::Entropy` at spawn (`--entropy` on the bridge); for a kist, the `entropy` right (`ferros_kist::RIGHTS` code 5, "randomness").
- `ferros_sys::entropy(cap, buf)` is the bare call. Its users: `payloads/fgtw` (the fleet key's mint, the person key's eggs), `payloads/vault`, `payloads/bt` (the static random address), `payloads/ip` (DNS ids), `payloads/pcie1` (the WiFi firmware's seed), `crates/android` `jutil.rs` (an Android app's random bytes), `std/lumis`, `payloads/keytest`.
- std (`forks/rust` `library/std/src/sys/random/ferros.rs`) calls `ferros_rt::random::fill_bytes`: the syscall when the process holds the capability (found by probing each grant at entry), else a splitmix64 over the counter that is not cryptographic and says so. That fallback seeds `HashMap` and nothing else should use it.
- getrandom 0.2, 0.3 and 0.4 (`crates/rt/src/getrandom.rs`): the syscall, or an error. Never the mixer: "keys come from the kernel or not at all".

**What would change so every key rests on the pool.**
- `SYS_ENTROPY` keeps its number and its meaning ("bytes that cannot wait") and is served by `pool.fast` mixed with the wairua's stream. Nothing above it changes: std, getrandom, rand and every caller above pick up the pool, with everything fed since boot mixed in.
- A new call for a key: `pool.draw` under the kernel's rule, the bytes and the report answered together, refused whole when the rule is not met after the kernel has worked for it. Behind the same Entropy capability. `ferros_sys` and `ferros_rt` get a wrapper; the report comes back as a VSF document (section 5).
- The kernel's own draws (`fresh_secret`, and the wairua itself) call `pool.draw`, so the device-only secret's "KOHI gathered now" becomes "a draw under the rule now", with more families the later it happens.
- A draw spends the pool's credit (kohi's rule), so two key draws in a row cost two gathers. A process cannot starve another: the second caller's draw works on its own time. Whether a kist may ask for key draws without limit is a cost on its own core only **(inferred)**.
- kohi's `os` feature needs nothing: getrandom 0.2 with the program's `custom` feature (as `std/photon/Cargo.toml` has) lands in `ferros_rt`. A kohi built for ferros could instead take the kernel's key draw as its whole answer; that is a change in kohi, for its session.
- The `len <= 4096` bound and the bridge's `--entropy` stay as they are.

## 5. The mint record

fgtw IDENTITY.md section 1, decided: "Only a signed Photon kist on a signed ferros build can be trusted to have minted honestly."
Proposed there: "A mint record names the ferros build and the kist build that made the key."
And from this tree's own session there: "A mint record is small to build and only as strong as that."

**What the kernel can say about a draw, all of it already in its hands.**
- The draw: the rule asked, and kohi's report (each source's name, family, class, state, readings, credit, and a physical source's last measured window), plus the path of each source (section 2).
- Its own build: the commit (`update.rs` `COMMIT`, A#20 bytes; zeros on a development build that named none), and whether it is a production build.
- The program set bound to the boot slot (`ferros_kist::system`: each program's name and BLAKE3, the kernel's commit, the release's), so the drivers that fed the pool are named by hash.
- The caller: the kist's capsule BLAKE3 (`process.rs`, `capsule: [u8; 32]`), its developer key, whether it runs under a warrant, and the warrant.
- When: Eagle time.
- The device: a signature by a key rooted in the ira.

**What it cannot say.**
- That the bytes became the key the record is shown with. The kernel hands out bytes; what the kist does with them is the kist's. Two ways to bind (the owner's, section 7): the kist names the public key and the kernel signs "kist X, drawn under report R, says this is key K", which is as honest as the signed kist; or the kernel derives the key pair itself from the draw and signs the public half, which is KEY_REGISTERS.md's direction (`person_mint`, `fleet_mint`, planned, not found in the kernel's code) and needs the key generation in the kernel.
- Anything to a remote party beyond the ira's floor. Nothing hardware-rooted tells a verifier "locked, ferros key" (IDENTITY.md: "the real open item of the mint"). The record is worth writing now because it is cheap and because what it names is fixed at the mint and cannot be recovered later.

**Its shape.** One VSF document, schema-built (`SectionSchema`), a nested section a source, typed fields thruout (hashes as `hb`, the time as `e`, counts unsigned), never a string carrying structure. kohi's README lists "the record as a VSF document" as not yet built; the document's source section should be kohi's own so Photon on other platforms writes the same one, with ferros adding the build, the program set, the kist and the signature around it.

## 6. The first measurement

Nothing counts as a source before it is measured, and that includes the jitter kohi would rest the boot on.
The first thing to build is a development-only capture on the 8a that reads every candidate as its driver already reads it, keeps the raw readings, and prints what kohi's estimator says.

**What it must answer, a source.**
- Bits a reading as measured (`measured_q16`), window by window over at least 2^6 windows, still on a desk and in the hand.
- Readings a second, so bits a second.
- Whether it reads stuck, and when (the screen off, the device still, the radio idle).
- For pairs in one family or one path: whether they move together (the raw capture answers this on the host; the estimator does not look across sources).
- How long from boot until `Rule::KEY` is met, from jitter and the TRNG alone, and with everything.

**Where it hooks in.**

| Source | The place | What is captured |
|---|---|---|
| Jitter | `kernel/src/kohi.rs` `jitter_words`: the `dt` before the parity fold | the whole delta, as a u64 |
| Jitter, kohi's own way | `kohi::jitter::gather` in the kernel (CNTVCT, 2^5 touches a reading) | to compare: the system counter is far coarser than PMCCNTR **(not verified: the counter's frequency was not read)** |
| Firmware TRNG | `kohi.rs` `trng_words` | the words, to show the estimator says nothing useful about a generator, and the health words beside it |
| Gauge | `kernel/src/hsi2c.rs` `gauge::sample`: the raw `read_word` of VCELL, CURRENT, TEMP before scaling, in `service.rs` `gauge_poll` | 3 raw words every 2 s |
| TMU | `kernel/src/thermal.rs` `poll`, each `acpm::tmu_read` | the zone's reply words |
| Interrupt times | the kernel's IRQ entry, a line at a time (the AoC's doorbell `aoc-mbox-a32`, the touch line, TE) | the counter at entry |
| Every AoC sample | `payloads/sensors/src/usf.rs`, where a sample event is decoded ({u64 timestamp, the values} a sample) | each f32's bits, the AoC's timestamp, the counter at the drain; for the capture, the gyroscope, the barometer and the IMU's temperature are subscribed too |
| TMD3719 counts | `payloads/sensors/src/tmd3719.rs`, the FIFO read | each A#24 bit count with its channel tag **(the 8a's part not verified; if it has none, this row is the Pro's)** |
| Touch | `payloads/touch/src/main.rs`, the contact decode (`goodix.rs` on the 8a) | pressure, major, minor, x, y, the counter at the event |
| WiFi | `payloads/pcie1/src/main.rs`, where a `wl_bss_info` is read | RSSI and `phy_noise` a BSS |
| Modem | `payloads/modem/src/modem.rs`, `IND_SIGNAL_STRENGTH` | the indication's bytes |

**How it is built, smallest first.**
0. The kernel's own (jitter both ways, the TRNG, the gauge, the TMU): a `diag kohi` beside `diag thermal` in `service.rs`, development builds only, the kernel taking kohi as a path dependency for `estimate::Estimator` alone. It prints a line a source: readings, readings a second, the windows' least, median and greatest `measured_q16`, stuck or not. This alone says whether the boot's rule can be met and in how long.
1. The sensors process, behind a build feature as `tmd3719-probe` was (`FERROS_PAYLOAD_FEATURES`): an estimator a stream at the decode, the same line a stream on its console.
2. The raw readings kept, so the host can judge them again with another estimator (and with kohi's, as it changes): a VSF capture in the vault as Cal keeps its captures (`payloads/cal` `keep.rs`), pulled to `keys/akita/` and never into the repo.
3. Touch, WiFi and the modem the same way, once 0 to 2 have shown the shape.

**One thing to look at in the captures** **(inferred from kohi's `estimate.rs`, arithmetic only, not tested).**
The symbol is a difference of two readings.
For a source whose readings are independent with a lopsided distribution, the commonest difference comes less often than the commonest reading (it is the chance two readings agree), so the window can measure up to twice the per-reading min-entropy.
A source at 0.9 and 0.1 holds A#0.152 bits a reading; its differences measure A#0.286.
The halving covers exactly that factor and then has nothing left for the guesses the estimator does not make.
The captures will show whether any real source sits there; if one does, it is a note for kohi's session, not a change to make here.

## 7. Build order, and what is the owner's

**Order, smallest first.**
0. `diag kohi` on the 8a: the kernel's sources measured (section 6, step 0). No behaviour changes.
1. The sensors' streams measured and captured (steps 1 and 2). No behaviour changes.
2. The table of section 1 rewritten from the measurements: what is credited, under which family and path, what is only mixed.
3. The pool in the kernel, fed by jitter and the TRNG alone, beside KOHI and not yet used: its report on `diag`, compared with KOHI's health over many boots.
4. The wairua and `fresh_secret` drawn from the pool; `SYS_ENTROPY` served by `fast`. KOHI's gather and its threshold go; `health` stays as the TRNG's judge (section 3, way 0).
5. The gauge, the TMU and the interrupt times fed. Then the mailbox hook: motion, thermo, light.
6. The key draw as a call, its report as a VSF document. `fgtw`'s `person_eggs` and the fleet key's mint move to it.
7. The mint record around the report (section 5), once the owner has said how a key is bound to it.
8. Touch and the radios by a feed call or a mailbox, as measured.

**The owner's to decide.**
0. **Where the pool lives.** In the kernel, fed at the drivers' publishes (option 0, recommended), or a service (option 1)?
1. **Who is trusted to earn credit.** Only the kernel's own reads, or also the system's signed drivers thru their mailboxes (recommended), or anything holding a feed capability?
2. **The AoC.** Every motion, field, pressure and thermopile reading is a number Google's firmware computed. Does each chip count as its own family (the physics), do all of them together count as one (the path), or the recommended middle: families by physics, and every key draw also needs credit from a source with no firmware in its path?
3. **The rule on ferros.** kohi's `Rule::KEY` is 2 families. "Four eggs is good" (2026-10-15). At boot only 2 exist. Is the boot's rule 2 and a person's keys' rule 4 (available after attest), or one rule for all?
4. **A key before the TRNG's verdict.** May the wairua be drawn on the TRNG's first block and jitter, with the 2^16 bit health verdict arriving after (the boot A#300 ms shorter), or does it wait for the verdict as today?
5. **The health stack's home.** In the kernel as the TRNG's judge (way 0, recommended now), or in the kohi crate as a class of its own (way 1, recommended once PIPE is in hand)?
6. **"A dedicated TRNG."** Is that the kernel's pool as described, PIPE when it exists, or something built on this hardware (the MCT ring oscillator, a sensor kept on for the purpose)?
7. **New standing reads for entropy.** The barometer, the gyroscope and the IMU's temperature are not subscribed today. Subscribe them for the pool (a standing cost on the AoC, no unsubscribe known), or take only what something already reads?
8. **Sources with an indicator.** When the person has the microphones, a camera or the GPS on by their own act, may the kernel mix (and credit) what the driver reads while it is on, or never those?
9. **The entropy right.** Does a key draw with a report ride the existing `entropy` right, or is it a right of its own?
10. **Binding a key to its record.** The kist names the public key and the kernel signs the claim, or the kernel derives the key and signs the public half (section 5)?
11. **Off ferros.** Out of this document's reach, but it meets it at the record: is the VSF record's source section kohi's own, so every platform writes the same one?

## Not verified

- Nothing was run: every rate and time above is from the docs' own measurements (their dates beside them) or from the code's comments.
- That init starts the sensors, the radios and touch before a person attests is read from `payloads/init`'s start line, not traced thru the lock rules.
- The 8a's parts: its touch controller (Goodix) is in the code; whether it has the TMD3719 and the IR thermometer was not read from its registry. `payloads/sensors` says of the light reports "another board has no such part, and those blocks stay empty".
- The names the sensors process finds its parts by are the Pro's registry's ("ICM45631 Accelerometer", "MMC56", "VD6282 Spectral"); which of them the 8a lists was not read.
- That the kernel maps every mailbox's frame for reading at a publish is taken from its writing the dead bit there and from `mbox_wake_word`; the read itself is not in the code today.
- The system counter's frequency, and so how coarse kohi's own jitter gather is on this SoC.
- The cost of the estimator under the kernel lock.
- `person_mint` and `fleet_mint` are named in KEY_REGISTERS.md and were not found in the kernel's code: taken as planned.
- Whether the Pro's production boot is ever a jumped session, which decides whether the jitter-only gather of section 0 can happen there.
- The note on differences in section 6 is arithmetic from reading `estimate.rs`, tested against nothing.
- kohi was read at e24135a; an `android.rs` appeared in its tree during this survey and was not read.
