# BOOT — ferros Kernel Boot Sequence
**Version:** Zila (1)
**Author:** Nick Spiker
**Principle:** Scan, verify, restore. Deterministic from any valid state.

---

## Overview

The kernel boot sequence is the second stage after the seed verifies and jumps.
It transforms raw hardware into a running system by scanning the vault root ring, restoring state, and launching the first process.
On husky it is split by the "Ready?" gate below: plumbing before the owner's press, the boot proper after it.
The boot sequence is deterministic: given the same vault root state, it produces the same running system.

Targets: **M1 MacBook Air** (active, boots via m1n1 proxy) and **Pixel 8 / Tensor G3** (primary, bring-up in progress).
The Fairphone 5 (QCM6490) is dropped; FP5-specific steps below are marked legacy and are not built.

---

## The "Ready?" Gate (decided 2026-10-14)

Everything before the gate is vendor plumbing we tolerate; ferros's own boot starts when a human presses the power button.

**As it stands (2026-12-12).** This section is the gate as decided and first built, kept as history; almost none of it is on the glass today.
- A production build has no gate (below, "Production: straight to ferros", 2026-11-24).
- An ordinary development build asks nothing and shows nothing either. Every flashed boot goes thru the hv's gate (hv/src/gate.rs `ask`), and since 2026-12-03 (hv 8a18f9a5; owner: "nix the whole 1s boot chooser screen") that gate starts ferros at once: no screen, no second, no keys, its answer "no one chose" (telemetry 2).
- The chooser (the mark, the one second, power for ferros, volume up to hold) is a flag-only development aid: an hv built with `FERROS_GATE_CHOOSER=1`, for the panel hand-over tests. Its volume down gave Android until 2026-12-12 and answers nothing now ("The two ways into Android", below).
- The kernel's own gate (kernel/src/ready.rs `wait`) still has the chooser on a development build, and runs only where the kernel is started with no hv's answer before it (a bare kernel); behind the hv it is skipped. Its screen has been wordless since 2026-10-27: the green triangle at power, no "Ready?"; the chevron at volume down and that key's Android answer went on 2026-12-12, and the gate's one answer is ferros.
- No setting follows any gate's answer: ferros is what every boot ends in (below, "Start into (removed 2026-12-12)").

```
power on → BootROM → … → ABL (unlocked-bootloader nag) → ferros plumbing → "Ready?"
                                                                       │
                                            power key PRESSED (not released)
                                                                       ▼
                                                       boot, officially: the <1 s budget starts here
```

### The screen
- Black, a green triangle on the right edge pointing at the power button, and white "Ready?" in the top third, thin (Oxanium ExtraLight).
- The text is rasterised at build time on the host into an alpha bitmap; the kernel only blits it (no font engine in the kernel). The triangle's height is calibrated by eye against the physical button.
- The press is an interrupt, like the killswitch: the power key is gpa4-0 on the always-on bank (SPI 28, INTID 60), armed on its falling edge (the key is active low); the release is ignored.

### Before the press: only what it takes to ask
1. Integrity of the code about to draw the screen (see Boot integrity below; on husky that is ABL's job).
2. The killswitch (armed first, as always).
3. The static cache map (KERNEL.md, Execution Model: identity, written once).
4. The panel and the "Ready?" screen.
5. The buttons, with the power key armed.

Nothing that talks to the outside world or holds the self runs before the owner says go.
The USB controller is held halted and its PHY in reset, so nothing ABL left behind can answer either.

### After the press: the boot
UFS power-on and link, the vault and the *ira*, slot marking, USB data, radios, services, the first process.
The disk and the identity are never touched without a human present.

### What is not affected
- **Charging.** Power is not data: the charger and USB-C controller chips negotiate and charge on their own, without the main CPU, so a phone at "Ready?" charges normally. Only the AP's USB data path stays dark.
- **The killswitch.** Vol Up + Vol Down works before, during and after the gate.

### The gate's contract (owner, 2026-10-17)

As decided on 2026-10-17: dev builds never default to Android: the one-second auto-press goes to ferros, and Android takes an explicit volume-down during the second (or volume-up to hold, then down). Release builds do not auto-press; they stop on Ready? and wait for the power key (ferros) or volume down (Android). Superseded for production on 2026-11-24 (below, "Production: straight to ferros"), and for development builds on 2026-12-03: the hv's gate has no chooser, no second and no keys unless it is built with `FERROS_GATE_CHOOSER=1`, so an ordinary development boot goes straight to ferros. The contract's first clause stands, and since 2026-12-12 it is whole (owner: "ferros should always be default"): no build, no gate and no setting defaults to Android. kernel/src/ready.rs keeps the chooser as written here for a development kernel started with no hv before it. Slot-a hypervisor tests bypass the gate by making slot a active, which is the owner-approved override for those tests only.

**Planned: a USB handshake at the gate.** The host should be able to choose ferros or Android from the Ready? screen (a PT command while the gate waits), for the dev loop and for recovery without touching the phone. The gate currently stops the USB controller before the press on purpose ("nothing answers on USB before the press"); the handshake means bringing DWC3 and a minimal PT endpoint up while the screen waits, so it costs the gate its "only what it takes to ask" economy on release builds only when the cable is present.

### Production: straight to ferros (decided 2026-11-24)
The owner, 2026-11-24: "no 1s boot gate or green arrow, just straight to ferros since the google nag is already obnoxious."
A production build has no "Ready?" screen, no one-second wait, no press and no green arrow, in the kernel (ready.rs returns at once, `GATE_HOW` 4) and in the hv (gate.rs `ask`, telemetry 7). Development builds kept the gate as below until 2026-12-03; since then the hv's gate asks and shows nothing on them either, unless built with `FERROS_GATE_CHOOSER=1`.
Nothing else depended on the press: the boot checklist's start time becomes "now", the Start into setting read the unattended answer (until 2026-12-12, when the setting was removed: below, "Start into (removed 2026-12-12)"), and no USB door opens during the wait. The hv's 100 ms early-fastboot check (both volumes held at its start) still runs in production; it leads only to the bootloader, which a person needs for a reflash.

### Dev builds: auto-press
Since 2026-12-03 this is the chooser's behaviour only, where one is built: an hv made with `FERROS_GATE_CHOOSER=1`, or a development kernel started with no hv before it (ready.rs). An ordinary development boot shows no gate and waits for nothing.
Where the chooser is built, dev builds show it and proceed as if the key were pressed after one second; production builds have no gate at all (above).
In a dev build, a volume key (up or down) during that second cancels the timer: the gate then waits for the power key indefinitely, as production does (owner hardware test 2026-10-15: PASS).
Every line after the gate is identical in both, and nothing new listens on any interface: flashing a dev build is itself the developer's consent.
There is deliberately no remote "press" (no USB bypass): USB data does not exist before the press.

### Hot reload skips the gate
A RELOAD (the bridge's `ram-reload` since 2026-12-11) swaps code on a device that has already booted; it is not a boot.

### Boot integrity: no runtime hashing by ferros, ever
- **Data at rest is not the reason to check.** The data is bound to PIPE: separate or damage PIPE and it is gone, whatever code boots.
- **Corruption is one reason:** a flipped bit in code that writes the vault could damage data quietly.
- **The evil maid is the other:** with the bootloader unlocked, anyone holding the phone for a minute can flash a modified ferros. It draws a perfect "Ready?", the owner presses and unlocks, and from then on it has full use of PIPE — PIPE answers whatever host asks and cannot see which code is asking. The check protects **who gets to ask PIPE**, not the data.
- **ferros cannot check itself**: a replaced ferros simply skips the check. The anchor must be something the attacker cannot reflash. On husky that is Google's chain: relock the bootloader with **the owner's own key** (`avb_custom_key`, see Locked-bootloader endgame). ABL then verifies our image on every boot, in the vendor phase before "Ready?", so it costs nothing in our budget; it catches corruption for free, and flashing anything else requires an unlock, which wipes the device.
- **The first lock is trust-on-first-use**, the same bootstrap problem as HTTPS: whoever locks first picks the key. The backstop is the human: ABL's warning screen shows the ID of the key it verified on every boot, and the owner compares it with what they recorded when *they* generated the key. Like SSH and better than HTTPS, there is no CA to compromise: the owner is the CA. Each owner generates their own key; there is no single ferros-project key.
- **On Glyph silicon** the bootstrap becomes PIPE's genesis ceremony (*whakaira*): the trust anchor is born in the owner's hands instead of inherited from a vendor's lock. The first-trust moment cannot be removed, only made a ceremony the owner performs.
- **Not now:** we stay unlocked while we are flashing constantly. Until we relock, an evil maid with a minute and a cable wins, PIPE or not.

---

## Boot Entry Paths (per target)

How control reaches `_entry` differs per target; everything after Stage 0 converges.

```
M1 (active):
  m1n1 (patched, ESP) → proxy mode → m1n1-boot.py uploads flat binary + minimal DTB
  → p.reload() → _m1_entry (skips teardown; m1n1 already shut down MMU/caches)

Pixel 8 / Tensor G3 (primary):
  ABL (LK-based, Google-signed, immovable) → reads boot_a/boot_b slot
  → boot.img v4 (header_size=1584, header_version=4)
  → kernel payload must be LZ4-compressed (legacy frame, magic G#02214C18)
  → ABL decompresses, jumps to ARM64 Image header entry
  → _entry (MMU-state-checked teardown; see entry findings below)
```

### Tensor G3 ABL facts (measured 2026-03-31, ABL build ripcurrent-16.4-14540574)

- **`fastboot boot` DOES NOT WORK** — ABL accepts the image ("Booting OKAY") but never jumps.
  There is no RAM-boot dev loop on this device; the dev loop is flash-to-slot.
- `fastboot oem pkvm disable` works → kernel entered at EL2.
- `fastboot oem dmesg` dumps the full ABL log — primary bring-up diagnostic.
- Kernel must be LZ4-compressed (legacy format, magic G#02214C18); ABL decompresses then jumps.
- Boot image header v4 required (header_size=1584, header_version=4).
- **Small kernels fail silently** — a 12KB image decompressed but never ran; code injected into the 37MB GrapheneOS kernel executed.
  ABL likely validates the ARM64 Image header image_size or enforces a minimum. Threshold unknown — bisect experiment pending.
- Hardware watchdog (Exynos CLUSTER0_NONCPU WDT) fires at ~60 seconds if the kernel doesn't pet it — confirmed 2026-08-14: reboot reason G#CBEA "APC Watchdog Early", RST_STAT G#1.
- On watchdog reset ABL silently retries the active slot (decrementing its retry counter) — the visible symptom is a frozen Google splash cycling every ~70s until retries exhaust and it falls back to the other slot.
- AVB verification of an unsigned image logs `avb_ret=ERROR_VERIFICATION, avb_error_parts=boot` and **boots it anyway** while the bootloader is unlocked. Signing (avb_custom_key) is only needed for the locked endgame.
- A/B rollback observed working: a failing slot is marked and ABL falls back to the other slot or fastboot.
- **The A/B fallback test (2026-10-28, signed slots, identical boot chains):**
  - **Setup:** slot a was given a gate whose ferros stops at entry (`FERROS_TEST_HANG=1`: before the watchdog is petted or the slot marked, as a broken build would), and the slot words were set to a = 2 retries, active, not successful; b = a clean spare, successful, not de-activated, 7 retries (`diag slot word`).
  - **What ABL did:** with no hands on the phone it tried slot a until its retries ran out. Each attempt ended in "APC Watchdog Early"; the last read `slot data a: 0x00000c00` and "decrement active slot boot retry". Then it booted slot b (`boot slot: b`, "active slot boot ok"), left a as `0x0800` (no retries, de-activated), and ferros came up on b 366 s after the first reboot and marked it.
  - **Cost:** each failed attempt is about 1.5 to 2 minutes (the watchdog plus ABL), so a dead slot with the usual 7 retries falls over in about 12 to 15.
  - **Restored:** the normal gate went back on both slots; a is active and successful, b a clean spare.
- **The spare re-arms itself.** A slot switch (fastboot's or ferros's `set_active`) leaves the other slot de-activated, and the fallback above is proven only onto a slot without that flag. So `slot::mark_booted_slot` now clears the other slot's de-activated flag whenever that slot has booted successfully before. Tested: b set to `0x0A07`, a plain reboot on a, and b came back `0x0207`.
- **What the redundancy covers:** a slot that goes bad, not a bad build. `tools/husky-cold.sh` writes both slots at once, so a build that dies before the vault fails on a, falls back, and fails on b too, which ends in fastboot (recoverable, but no ferros). The protocol above ("write slot B, verify, only then slot A") is the guard against that.
- `diag slot` reads both slot words; `diag slot word <a|b> <retries> <flags>` sets one (development).

### Current husky layout (2026-10-14): slot b boots ferros, slot a is Android

- **Slot b = ferros, cold.** `tools/husky-cold.sh` builds the cold image (`ferros-mkimg boot --pad 16`), flashes `boot_b`, runs `--set-active=b`, and reboots. ABL loads the kernel at G#8008_0000, the cold link base (`kernel/aarch64-pixel8.ld`; m1 keeps `aarch64.ld`). The image is statically linked, so it must run where it is linked: DIAG reports `BASE` and `RUNNING_AT`.
  - Slot b's other partitions are stock, and `product_b` is empty; ABL doesn't care.
  - Measured first boot: EL2, USB enumerated, `EXC=0`, hot RELOAD to GEN=1/2, RUN payloads, and text drawn on ABL's splash surface.
- **Slot a = Android + the handoff kernel.** It is the escape hatch, and the handoff is kept **only as a register oracle and guide, not as a boot option** (decided 2026-10-14): when bringing up new hardware (WiFi/PCIe, the modem) we boot Linux, let it set the hardware up, hand off with `tools/husky-hotload.sh` and dump/diff what it left. ferros itself runs from the cold boot on slot b; new features are not ported to or tested on the handoff path. Delete it once the oracle has served (after WiFi bring-up).
- **Back to Android (ended 2026-12-12 but for `diag android`: the `android` switch, its launcher and the gate's volume down are gone, and "The two ways into Android" under Dual Boot says what stands; what follows is the record):** from within ferros, behind an attest (owner, 2026-11-01 and 2026-11-04): on a device that allows it (the vault's device-class `android.allowed` = 1, SYS_FACTS 82), an Android launcher asks the kernel's `android` switch, which accepts only while the vault's identity class is unlocked (an attest, SYS_UNLOCK: the kernel's own state) and lets the service loop take the gate's Android path once: ANDROID_ONCE, slot a, the reset with its scrub. Any reboot of Android lands in ferros again. The launcher is not part of the base OS (owner, 2026-11-04: nothing is built in but system settings): it is an app a person who wants Android stows, and the switch is in no one's grants until stowing exists. The 2026-11-04 Android circle on the deck was removed the same day. Tested 2026-11-04 with `ferros-bridge spawn switchtest.bin 01 --power android` while nobody had attested: refused ("no one has attested"), fact 82 = 2. The opt-in itself (the disclaimer and its typed confirmation) is next; this device is marked allowed from the host for now. Development doors: `bridge diag android` and volume-down at the Ready? gate, both compiled out of a production build (a production gate offers no Android), and from the host `tools/husky-cold.sh --android` (`bridge diag android`, after a `fastboot reboot` into the gate when the device sits in fastboot; no slot switch since 2026-11-18). They call `slot::set_active(0)` and reset.
- **How the bootloader really picks the slot (measured 2026-10-17 from its own log, `bl_log` at G#FD80_0000, 512 KiB, `bl_old_log` at G#FD88_0000 for the boot before):** the ROM boots the bootloader chain from the UFS Boot LU named by the device attribute `bBootLunEn` (1 = Boot LU A = LU1, 2 = Boot LU B = LU2), and ABL takes the Android slot of the same letter *before* it reads devinfo: `ufshc: bBootLunEn 0x2` → `[RIPCURRENT] boot slot: b` → `[A/B] slot data a/b` → `[PXL] AB Decision: active slot boot ok` (or `decrement active slot boot retry`). When devinfo disagrees, ABL re-syncs it to the boot LU's slot: three devinfo-only writes of "a active" (including one byte-identical to what `fastboot --set-active=a` leaves) came back with a's active bit cleared and b's set, a never tried. `set_active` now writes `bBootLunEn` as well (WRITE ATTRIBUTE, idn 0) and reads it back; the first hand-off with it booted Android in 36 s. GPT entry attributes carry no slot state here (only bit 49 on persist/efs/efs_backup). The Pixel kernel exposes the same attribute to root as `/sys/bus/platform/devices/13200000.ufs/pixel/boot_lun_enabled` (ufs-pixel.c, `PIXEL_ATTRIBUTE_RW`), which is how Android's own slot switch works and how `tools/husky-to-ferros.sh` comes back from Android without fastboot.
- **What DRAM keeps across a reset (measured 2026-10-17, markers written from ferros, read back after a PSCI reset and after the fastboot round trip):** nothing in the high bank (G#8_8000_0000 and up) and nothing in the low bank outside the bootloader's preserved debug regions; markers at G#A000_0000, G#B610_0000, G#C800_0000, G#F000_0000, G#FD90_0000 and the whole high bank all came back as either decayed cells (FF with scattered zero bits, the same pattern every time) or bootloader-written data. What does survive: the pstore ramoops console zone (G#FD3F_F000, 2 MiB, header "DBGC" + start + size) — which ABL also appends its own boot log to and re-initialises when it finds it invalid — and the debug-snapshot header (G#D810_0000, 64 KiB), which the bootloader rewrites. ferros's result block at G#FD60_0000 is inside ramoops's *pmsg* zone: it survives ferros's own resets because nothing else writes there until Android's logd does. Nothing written by a hypervisor or kernel outside those regions can be read after the next reset; HV.md's diagnostics went to the glass for that reason.
- **devinfo flag bit 3 is `fastboot_ok`** (`fastboot getvar all`: `slot-fastboot-ok:a:no`, `b:yes`, matching the words): ABL sets it on a slot it has booted; `--set-active` clears it on the new slot. Not a boot gate.
- **Exits from cold ferros:**
  - A plain reset just boots ferros again (slot b is marked successful), so every exit except a plain host `bridge reboot` goes to fastboot, where the host decides what boots next: idle 512 s, a 64 s enumeration timeout, a 16 s PT stall, or `bridge reboot fastboot`. Both volume keys are the killswitch (KILLSWITCH.md): power off, no exit path, no report.
  - The report block at G#FD60_0000 survives warm resets and the trip through fastboot. The next cold boot shows it as `PREV_*` in DIAG, and Android's handoff kernel prints it as `ferros: r[..]`.
- **Fastboot from ferros:** stamp PMU SYSIP_DAT0 = G#FC through the EL3 monitor, then fire the cluster watchdogs (count = reload = 1).
  - **The reset is not immediate:** these watchdogs reset the SoC about 15-20 s after they start expiring, so ferros waits up to 64 s by the clock.
  - A PSCI SYSTEM_RESET from ferros loses the reboot mode (ABL sees a PIN reset).
  - **How ABL reads the mode (its disassembly, ripcurrent-16.4-14540574, the mode getter at G#C48C, 2026-11-15):** once per boot it reads RSBM, a copy of the mode kept in the fuel gauge's storage (gbms tag `RSBM`, max77759 MAXQ), and when that copy is valid (bit 31) and RST_STAT has neither bit 0 (the cluster-0 watchdog reset) nor bit 7, it writes the copy into SYSIP_DAT0; then it clears the copy's valid bit and boots by SYSIP_DAT0. Linux writes both with every reboot command (pixel-zuma-reboot.c `pixel_reboot_mode_set`), which is why its PSCI reset (PIN_RESET | PO_RESET, a power-on reset) keeps the mode; ferros writes only SYSIP_DAT0, which a power-on reset clears, so only a warm reset (the watchdog's) carries ferros's mode.
  - **Its mode table** (the jump table at G#13E13E): G#FA fastbootd, G#FB (no name), G#FC bootloader, G#FD factory, G#FE "Reboot/Boot to ROM Recovery" (`reboot,rom_recovery`), G#FF recovery.
  - **From a jumped session it does not work (2026-11-15, the Pro, b875):** `bridge reboot fastboot` gave the ROM's USB recovery ("Pixel ROM Recovery", 18d1:4f00) 9 s after the order, for 2 s, then ferros again (b876, its counter starting at the ROM's exit, its previous-boot words decayed). Every reset ferros has ordered from a jumped session ended in a power cycle (b863, b871, b875), which clears SYSIP_DAT0, and the ROM enumerates its recovery for a moment on a power-up with USB power present (KILLSWITCH.md). The service now keeps the request in the vault and resets plainly; the cold boot after it, finding it (vault_boot `next_boot_take`), takes the watchdog path above. Why the bootloader turns a jumped session's reset into a power cycle is not measured: every cold boot now copies ABL's reset lines into the flash log (`bootloader saw:`), so the next one is on record.
- **Slot b marks itself successful** (`kernel/src/slot.rs`, since 2026-10-14; since 2026-12-09 a boot on its own released programs marks only once it has proven itself, "The slot proves itself" below), so ABL stops counting down its retries and a power cycle lands in ferros again. This is what Android's boot-control HAL does once boot completes.
  - The record is `devinfo`: UFS LUN 3 (`sdd1`), 4 KiB LBA 6. It holds magic "DEVI", u16 major = 3, then at G#30 one word per slot (a, b): byte 0 = retries left, byte 1 = flags (b0 unbootable, b1 successful, b2 active, b3 fastboot-ok). Measured on hardware: `--set-active` sets retries to 3, each ABL boot of an unmarked slot takes one, and a marked slot keeps its count. Nothing else in the partition changes (no checksum, no mirror).
  - **The rest of devinfo is factory identity data:** serials, WiFi/BT MACs, both IMEIs. ferros rewrites the block byte-identical apart from the one flag bit and verifies it by read-back. `bridge diag devinfo` returns only the 128-byte header plus a BLAKE3 fingerprint of the rest. A pre-experiment backup of the whole 8 KiB partition is in `keys/husky-devinfo-2026-10-14.bin` (sha256 c0735a11…; rest-of-partition BLAKE3 starts 7034e633).
  - The booted slot must agree in two sources: the last `androidboot.slot_suffix` in ABL's bootconfig (end of the initrd; it carries `_a` and then the real one) and devinfo's active bit. Marking happens only on a real ABL boot with the vault verified, so a build that dies earlier still falls back. `--set-active=b` clears the mark; the next ferros boot sets it again. DIAG: `SLOT`, `SLOT_WORD_BEFORE/AFTER`, `SLOT_MARK` (0 marked now, 1 already marked, G#1x/2x/3x refusals, see slot.rs).

### Entry teardown hazard (the 2026-03 crash, root-caused)

The original `_entry` cache-clean + SCTLR MMU/cache-disable sequence **faults on Tensor G3** (crash ~2s), same class of failure as the M1.
Current `_entry` checks the MMU bit first and skips the teardown entirely when the MMU is already off; `_m1_entry` skips unconditionally.
**Hardware-validated 2026-08-14**: first husky boot ran from ABL jump to the ~60s watchdog with no fault — the guard works.
Full first-boot ABL log archived locally (gitignored — device identifiers) at tools/pixel8/abl_dmesg_first_ferros_boot_2026-08-14.txt.

---

## Boot Stages

```
Seed verifies kernel, jumps to entry point
  ↓
Stage 0: Hardware Init (EL2/EL1, no allocator)
  - Configure exception vectors
  - Enable I-cache, D-cache, MMU (identity-mapped)
  - Parse DTB for memory layout, reserved regions
  - Initialize bump allocator from available DRAM
  - Initialize pstore/ramoops for crash logging
  - Initialize framebuffer console
    (M1: simplefb from boot_args, 30bpp; Pixel 8: none at bring-up — DECON sits behind
     a Samsung SYSMMU, framebuffer has no fixed physical address; USB is first output)
  - Log: "ferros v{version}"
  ↓
Stage 1: Storage Init (per target)
  - Pixel 8: UFS — ABL leaves the flash powered off; the seed brings the link up cold to read the kernel (SEED.md), set up UTRD list, NOP OUT ping
  - M1: NVMe via ANS2 (future — bring-up uses USB only, no persistent storage yet)
  - [FP5 legacy, dropped: SDC2 clocks, RPMh LDO, SDHCI/SD probe]
  ↓
Stage 2: Spine Scan
  - Read the root ring at the start of a half: the newest valid entry names the spine's residence (RING.md)
  - Read spine (vault root ring) at that residence
  - Binary search for highest valid generation (BLAKE3 verified)
  - If a copy is corrupt → fall back to the other copy (see Mirror Media below)
  - The seed made the same reads to find this kernel, so a kernel that runs has a spine to find
  - Both root ring copies lost → the recovery scan (RING.md "The root ring")
  - Extract: HAMT root (hash, lba), plow position, ledger head
  ↓
Stage 3: PAC Key Init
  - Generate per-boot session key via TRNG (ARM RNDR instruction)
  - Store in PAC key registers (APIAKey_EL1, etc.)
  - These keys never touch RAM — hardware registers only
  - Used for: runtime encryption, capability token derivation
  ↓
Stage 4: GIC + Interrupt Init
  - Configure interrupt controller (Pixel 8: GIC; M1: AIC — future, polling today)
  - Route USB DWC3 interrupt
  - Route timer interrupt (for scheduling)
  - Enable WFI (Wait For Interrupt) in idle path
  - CPU power draw drops dramatically
  ↓
Stage 5: USB Init
  - DWC3 device mode init
    (M1: DART IOMMU + full DWC3 bring-up, code complete;
     Pixel 8: DWC3 at G#11210000 is clocked, but ABL shuts down the eUSB PHY at G#11100000
     before jumping — Samsung eUSB PHY re-init required, sequence from AOSP
     drivers/phy/samsung/phy-exynos-usbdrd.c)
  - Bulk endpoints for Photon Transport
  - Device enumerates as "ferros" (VID G#1209, PID G#4665)
  ↓
Stage 6: Capability Restore
  - Deserialize capability table from vault root snapshot
  - Rebuild kernel CSpace (capability space)
  - Verify capability chain integrity (BLAKE3 provenance)
  - Issue initial caps to kernel subsystems
  ↓
Stage 7: Process Restore (future)
  - Read HAMT for process snapshots
  - Allocate rings for each process
  - Restore register state, memory contents
  - Resume scheduling
  ↓
Stage 8: Userspace Launch
  - Start ledger server (receives pre-boot log buffer)
  - Start display compositor (priority: get pixels on screen)
  - Start USB/PT bridge server
  - Start remaining services
  - Kernel enters idle loop (WFI + interrupt-driven scheduling)
```

---

## Mirror Media (per target)

The spine/vault mirror protocol (see VAULT.md, manifestus) needs two verified copies.
What the second medium is depends on the hardware:

```
FP5 (dropped):  UFS primary + SD card mirror        [the original design; SD code is legacy]
Pixel 8:        UFS only — no SD slot.               Mirror = the ferros partition's two halves (placement-diverse):
                                                     block p of half 0 and block p of half 1 (RING.md "Partition Layout")
                + generation ring depth + off-device (custodian Shamir / NFC anchor, future)
M1:             ferros partition (disk0s9) only.     Same single-device reality as Pixel.
```

On single-device targets the two on-device copies do not protect against whole-device loss; that tier is the off-device story (TOKEN custodian shards), not the boot path's job.

---

## Dual Boot (Pixel 8): mirrored ferros slots + Android chainload

Decision (2026-08-14): **both boot slots are ferros. Android is a payload, not a peer.**
`boot_a` and `boot_b` each hold the ferros seed.

### The slots hold the seed, the kernel lives in the vault (decided 2026-12-10; not built)

The owner, 2026-12-10: "the priority is the seed. Open questions for me so we can get that built. Everything rests on that." The specs are SEED.md, RING.md and VAULT.md; the plan and what is still open are in ONE-VAULT.md. For this document it means:
- **The two boot slots are the seed's two copies**, independent, each verified by the bootloader when it boots it. On production the boot image is the seed alone, signed with the owner's AVB key; the hv is a development thing. Not yet measured: whether the bootloader falls back when a slot marked good fails verification (the fallback measured below, 2026-10-28, is from a slot that hangs before it is marked).
- **The kernel is read from the vault by the seed** on every boot, by its block runs in the newest spine entry. Two kernels are kept, the active one and the one before.
- **A kernel update is a vault write.** Only a seed update touches the boot slots: one slot written and verified, then the other.
- **A bad kernel:** the seed appends a try-once mark to the root ring (the kernel's hash, SEED.md "The try-once mark") before it jumps to a kernel that has not proven itself; a kernel that never proves itself is not tried again, and the seed starts the kernel before.
- **A restart is a jump to the seed**, which verifies the kernel from the vault every time.
- **Built 2026-12-11 and in both of the Pro's slots since that day (ONE-VAULT.md "Run on husky, 2026-12-11"): the image for the slots.** tools/husky-hv.sh packs the signed seed in the hv's gate in place of the kernel (`ferros-mkimg seed --flat`), tools/husky-cold.sh writes only that to the slots (the booting slot, then the other once ferros is up from it; no one-slot or both-at-once mode), after asking the running ferros that the vault holds an active, proven kernel, and the gate sends the boot after a seed's halt to fastboot. A kernel packed in the gate is a rescue image, started from RAM only. SEED.md "Packed in the hv's gate" has it, with the watchdog's window on a restart that jumps to the seed, which is not yet inside it.
- **What is built below is not this yet.** "A/B updates", "The slot proves itself" and "The kernel's own kept copy" describe today's code, where a boot slot holds the kernel: the boot-slot writer is what a seed update needs, the slot's proving is the nearest thing built to a kernel proving itself (what proves a kernel in the vault is open, ONE-VAULT.md), and the restart from the kept copy is not the jump to the seed. They stay as the record of what runs until the seed does.
A=Android/B=ferros is rejected — it spends the slot mirror on the wrong thing (one corrupt ferros slot would "fall back" to Android, i.e. ferros redundancy zero).

```
ABL (Google's, immovable)
  → boot_a / boot_b: ferros seed — verify ring, jump    [identical, mirrored]
    → ferros kernel — always boots, <1s
      → [key held?]  chainload staged Android payload
      → [default]    ferros proper
```

### Slot mirroring

- The seed flashed to both slots (as built today the slots carry the kernel; see above).
- ABL's A/B rollback (observed working) = hardware-enforced fallback between our two copies — write-verify-then-mirror implemented by the bootloader itself.
- Slot updates follow the vault protocol literally: write slot B, verify, only then slot A. Never both dirty at once.

### A/B updates (built 2026-12-06; docs/FLASHER.md "Updating while locked" (a))

The kernel's one writer of a boot partition (kernel update.rs), in a production build too: only `boot_a` or `boot_b`, the slot this boot did not come from, and only the boot image a release signed by the ferros key names for this board, after the person's approve on the attest screen. Not yet run on a device.
- **Which slot runs:** ABL's bootconfig (`androidboot.slot_suffix`, the last one), kept at every real ABL boot before the marking (slot.rs `remember_booted`, `booted`); a RELOAD or a handoff knows none, and the updater refuses there.
- **Before the write:** devinfo must name the running slot active and successful and the other not active (slot.rs `update_ready`): an update waits for this boot's own mark (made once the boot has proven itself, "The slot proves itself" below), so the fallback is onto a slot that booted and drew.
- **The write:** a run at a time to the other slot's partition by its GPT name (LU 0 on both boards, never power-on write protected: only LU1 and LU2 are), the flash's cache flushed, read back whole and its BLAKE3 checked against the release's again. Then the pending record into the kernel's vault (`\0update.pending`: the slot it came from, the slot written, the release's commit, the image's BLAKE3, the boot's number; read back), then the switch.
- **The switch (slot.rs `switch_for_update`):** `set_active`'s write but for two bits, each from the A/B fallback test (2026-10-28, above): the new slot gets 3 retries and the active flag and nothing else (its successful flag cleared, since a slot marked successful is never counted down and a bad image there would never fall back); the old slot loses the active flag only (it is not marked de-activated, since ABL refuses a slot carrying bit 3 and the fallback is proven onto one without it; its successful flag and retries stay). Then bBootLunEn to the new letter, as `set_active` does. A switch refused leaves the record removed and the running slot the one that boots.
- **The restart** is a separate request (the door's reboot, the Settings page's Restart, SYS_UNLOCK op 28).
- **The next boot:** a boot of the new slot marks itself successful once it has proven itself ("The slot proves itself" below; a boot on the plain names marks where every boot did, `mark_booted_slot`, which also leaves the old slot armed); a bad one burns its 3 retries, by its own restarts at a failed proof or by resets, and ABL falls back to the old slot. `update::boot_check` (main.rs, after the mark is decided) reads the record and says on the ledger "update: release G#… started from slot x"; while the slot is still proving itself the record is kept, and `update::proved` removes it at the mark. A boot of the old slot after a fallback says "update FAILED: release G#… written to slot x did not boot; the bootloader fell back to slot y, the one it came from, which runs now", and removes it (read back gone). A boot that knows no slot keeps the record for a later one.

### The slot proves itself (built 2026-12-09; not yet run on a device)

The owner, 2026-12-09, on a release that boots but cannot draw being marked successful and never falling back: "I'd do 1", the first of the choices put to him: mark the slot successful only after the system has proven itself. Until then the mark was made right after the vault opened, before any driver, the GPU, the display or the attest screen had run.

- **When it applies** (ferros_kist::proving `at_boot`, main.rs): a cold boot the bootloader started, of a slot devinfo does not yet name successful, running the programs released with this kernel (the set bound to the slot, system.rs). Then `mark_booted_slot` writes nothing (`UNPROVEN`, SLOT_MARK 2) and the slot stays unmarked. Every other boot is as it was: a slot an earlier boot marked is `ALREADY` and is never unmarked or restarted by any of this; a boot on the plain names (a development build, a device installed by the door, the first update from a release before sets) marks at once, since its programs may be older than the reports and would never prove it; so does a jump; a reload or a handoff marks nothing, as ever.
- **The proofs** are three events, each said to the kernel once (SYS_PROVED, A#53) by the process whose job it is, and taken from no other (process.rs `proved_by`: that system name, never a kist, holding what only that service is given):
  - 0, `gpu` (holds the blocks' window): a job ran to its end on the GPU (payloads/gpu serve.rs `reap`: its sequence set, not a refused one).
  - 1, `display` (holds its endpoint's receive right): a frame its present stage composed is on the layer and the panel started it (the frame-start count past the shadow update that carried it; the panel thread, where the brightness owed already waits for the same event).
  - 2, `ahau` (holds the Unlock capability): the display took the attest screen's first window; or, on a device unlocked at boot, where no attest screen is shown, the process is up as the keyboard.
  - The update path answering (the usb process, the door) is not a proof: it is an event only when a host is on the cable, so it would never come on a device restarted in a pocket.
- **Every proof in:** the service loop (proving.rs `step`, woken by the report, never a timer) marks the slot (`slot::mark_proven`, the same write and checks as ever, the spare re-armed), says so in the flash log, and settles a pending update: its record removed and only now the old programs dropped (update.rs `proved`, system.rs `drop_after_update`).
- **A failure is an event too:** the GPU service says a system client's job failed with none having run yet (a fault in its address space, a command-stream fault, its guard passed; a kist's own failed job says nothing), or one of the three processes ends by itself (an exit, a panic, a fault; never a kill from outside) before its proof. The display leaves by an exit when it cannot bring the panel up, the GPU service when its firmware does not start or a group does not end, the attest screen with no display or no surface: each is that end.
- **On a failure** the service loop writes why to the flash log (which process, how, its number, what was still owed) and restarts the device at once. The reset costs the slot a retry, and the bootloader falls back when they are gone: three boots after an update. The restart is taken only when it leads somewhere (ferros_kist::proving `fallback`, `within`): the other slot's word says successful, not unbootable, not de-activated, not active, retries left; and a pending update's record names this slot, written no more than the slot's three retries of boots ago (the flash log's boot numbers), so a bootloader that did not count could not make it a loop. Otherwise the failure is said and the device stays up, unmarked.
- **What the fallback finds.** The flash log is outside the vault and shared by both slots (flashlog.rs), each line on the flash before the reset, so the old slot's boot holds every "proving: FAILED" line with its boot number, and its own `boot_check` adds "update FAILED: ... fell back". The vault's programs: the old slot's set, its objects and the plain names are dropped only at the mark, so the old kernel starts its own set whole; the new slot's set stays bound to the new slot, unread, until the next update writes over it. The old slot's devinfo word is never written by a proving boot (only the mark writes devinfo, and it changes this slot's successful flag and the other's de-activated flag alone).
- **While unmarked** the panel shows what every boot shows: the kernel's boot ring until the display's first client frame, then the attest screen. Nothing here draws or blanks.
- **Both slots safe:** the proving boot writes devinfo once, at the mark. A restart is the plain reset every restart is. The restarts end without the bootloader's help (the boot count), and with it (its retries). The slot fallen back to is marked, so it is never armed.
- **What events do not cover: a hang.** A service stuck and silent, a display that never gets a client's frame, a refused first window: nothing reports and nothing ends, so the slot stays unmarked and the device stays up. Each restart by the person then costs a retry, and the third falls back. Meanwhile updates are refused (`update_ready`: the running slot is not marked), and that is right: an update writes the other slot, which is the only one known to boot. The fix is sent after the fallback, from the old slot. No deadline was added for this (owner's rule: a timer only for a proven real deadline). The choices put to the owner: a hardware watchdog deadline for the proofs, as a proven real deadline (how long a good boot takes to its attest screen is measured, docs/BOOT.md "Boot time"); or the person's restarts as now; or a "go back to the last release" on the screen, which switches to the old slot without spending retries.
- **Tested on the host:** ferros_kist `proving::tests`: `decide` over every input (2^8 proof bytes, failed or not, a fallback or not), the mark only with all three and no failure, the restart only with a fallback, `fallback` over every retries and flags byte, `within` for the counts and numbers that do not follow, who reports, an end failing only before its proof. Built: the kernel plain and with FERROS_PRODUCTION=1, payloads/gpu, display and ahau, payload-check passing for the three.
- **The device run must check first** (none made): on a slot an earlier boot marked, nothing changes (SLOT_MARK 1, "proving: not armed"); after an update with its programs, the flash log has "proving: slot x is not marked successful ...", the three "proving: gpu / display / ahau: ..." lines, "proving: every proof is in; slot x marked successful", "update: release ... proved itself", the drop; an update offered before the proofs is refused at its check ("the running slot is not marked successful yet ..."); and, before any failure is trusted to restart, that the bootloader does take a retry at a plain reset of an unmarked slot (the word's retries one lower at the next boot).

### The kernel's own kept copy: a restart with no bootloader on a bare boot (built 2026-12-10; not yet run on a device)

The owner, 2026-12-10, of the production Pro: "on the restart, the vol up and pow does restart but it's SSLLOOWW and ideally does the hotload path so it does a full reboot without the google chain, as low as we can. Same with the 'reboot' option. It literally takes 30s, then the nag comes up with takes 10, then ferros boots in 0.5." And: "we just drop it like it's hot. that's the killswitch." The jump-style restart (restart.rs, 2026-11-10) needed the image the hv kept, and what ships has no hv (FLASHER.md), so every restart went thru the bootloader. Now the kernel keeps its own.

- **What is kept** (restart.rs `keep`, keep.rs for the layout): the image as the bootloader loaded it, the bootloader's device tree, and the bootconfig at the initrd's end with its trailer. Each at its own length: the linker's for the image, the tree's header for the tree, the trailer's for the bootconfig. Nothing else the bootloader passes is read after entry (`board::detect`, `sensorlink::read_board`, `modem::read_board`, `modem::keep_bootconfig`, `slot::remember_booted`, `slot::mark_booted_slot` and the DIAG word all read the tree or the bootconfig thru `x0`; the bootloader's own log at G#FD80_0000 is not kept and is not read after such a restart, as after the hv's).
- **The image, with no second copy on the flash and no decoder.** Text and read-only data never change, so they are copied from the running kernel. The data does, so `_entry` copies [`__data_start`, `__data_end`) to `__data_snap` (aarch64-pixel8.ld: a run as long as .data itself, after the page tables, inside the image's own extent) as its first act after the MMU check: before the stack, before .bss is zeroed, before any Rust. The disassembly shows one store ahead of it, the entry breadcrumb to its own scratch at G#92F0_0100. The kept image is text and read-only data from the running kernel and the data from that snapshot. .bss is zeroed by every entry and is not kept.
- **Where.** At the start of the heap's second region (cachemap `HEAP2`, G#8260_0000): page 0 a record, then the image, the tree and the bootconfig each from a page's start, the whole rounded up to 2 MiB blocks (two of them with today's 1.9 MiB image and a tree under 2 MiB). The heap gets the rest (`cachemap::heap2`), and grows from the frame pool as before. The one bound is the region's real room less one block for the heap; a copy that does not fit is not made, and restarts go thru the bootloader. The exit scrub leaves the copy (it holds nothing a session decrypted).
- **When.** At the board's read (main.rs), where the bootloader's tree was already copied into cached memory once: that one pass now lands in the kept copy and the walks read it there, so the boot pays for about 2 MiB of cached copy more. Only on husky, on a boot the bootloader started with no hv (the hv keeps its own), with the cache map on.
- **The kept tree's /chosen `linux,initrd-start` and `-end` are re-pointed** at the kept bootconfig (the hv does the same to its copy), so the next boot's readers find it where the tree says.
- **Sealed.** Once written, its blocks are read-only and never executable in the kernel's map (`cachemap::seal`), until the hand-over opens them to write the record's last two words. A stray store of the kernel's own faults instead of changing the next restart's image. Before the kill the copy is compared again, byte for byte, with the running text and read-only data and the data's snapshot (`whole`), and the kept device tree and bootconfig, which have no second copy, are hashed again (BLAKE3) against the hash taken when the copy was adopted; a difference in either sends the restart thru the bootloader. The image the copy is made from is everything the bootloader loads: the link stops on any section the Pixel script does not place (build.rs, `--orphan-handling=error`), so none can land past the data's end unkept.
- **What can still reach it.** The kernel at EL2 with its map changed (the hand-over does exactly that), so anything that already runs code in the kernel. No process: the region is the kernel's alone, mapped into none. Of the bus masters: UFS and the WiFi chip (HSI2, fenced to the UFS buffers and the DMA pool), the modem (its shared windows), the GPU (its own memory and admitted frames), the display engine (its framebuffers), the AoC after a jump (its carve-out) cannot. The USB controller can: its S2MPU is bypassed on a bootloader's boot (`open_usb_dma_path`), so whoever programs the DWC3 (the usb process, a system program) can aim it at any DRAM, the kept copy as much as the running kernel. The copy is no weaker than the kernel it is a copy of, and from the first restart on it is what the device runs until the next boot thru the bootloader: verified boot covers the first boot only.
- **Which restarts take it** (`refusal`): power + volume up, a verified fleet session's restart, and the cable's plain reboot, when this boot's slot was found or made good at boot, it is not still proving itself, this boot has itself been given all three proofs a new slot must give (a GPU job run to its end, a frame on the panel, the attest screen's process up: a boot nobody can use goes back thru the bootloader's full power-on, never round again from the copy), no update is being written or is written and no slot switch was tried this session, no recovery request waits, and the copy is whole. Under an hv the chord uses the hv's copy as before, and the other two reset as before.
- **Under an hv the cable's and the fleet's restart take the hv's kept seed first** (2026-12-11, built and run on the Pro, (ONE-VAULT.md "Run on husky, 2026-12-11"); restart.rs `seed_refusal`, ONE-VAULT.md "A restart is a jump to the seed, as built"). The conditions in this section are the kernel's own kept copy's, and hold for that copy only: it is what a boot with no hv, or with no seed kept, still falls to.
- **Which never do:** the restart into a written update (op 28; the bootloader is what boots the other slot), anything on an unproven slot, a failed proof's restart, panics and faults, the watchdog, fastboot and recovery, identity removal, the choice of Android. All are the reset they were.
- **The hand-over** is the hv path's, step for step (the kill, the same stub, the caches off), with the record in place of the gate's mark: the count of restarts raised and the record armed, with the MMU off. No timer is added. The cluster watchdogs stay armed across it, petted and stamped last before the stub (`handover_stamp`), so a stub or a boot that hangs is reset by them.
- **The new boot knows itself** by two things together (keep.rs `warm`): the armed record, and `x0` being the kept tree's own address, which no bootloader passes (its tree lies outside the kernel's window). It disarms the record at once, MMU off, so the record answers one entry. It then runs as the hv's answer 7 does (`platform::jumped`, fact 31 = 7), the path proven on the Pro (GPU.md). No gate mark is written: with no hv, nothing would take a stale one away.
- **The log** (flash log): "restart: <who>: ferros's own restart, no bootloader, from the kernel's kept copy" before the kill, or "restart: <who>: thru the bootloader (<why>)"; and at every boot "restart: this boot is ferros's own restart from the kernel's kept copy, no bootloader: restart A#n of this power-on; ..." or what this boot keeps or why it keeps nothing.
- **If it goes wrong.** The copy wrong: caught by the compare before the kill (a reset thru the bootloader), or the new boot faults (the exception sink resets) or hangs (the watchdog resets). The stub faulting, the new boot hanging: the same. Every one ends in a reset, and a reset boots thru the bootloader from the flash, with the bootloader's own `x0`, which the armed record cannot match. The restart writes nothing to the flash but its log line: no slot flag, no retry count, no boot LU. A build whose bootloader boot breaks on this code is an update's unproven slot, which falls back as any other.
- **What differs after such a restart** (every `platform::jumped` and fact 31 = 7 difference, as after the hv's restart; file and line in the commit's report). Kept as the proven path has them: UFS powered down and brought up whole (cold_ufs.rs), the display's whole modeset with no adoption (display.rs), the PD gate at once (pd.rs, service.rs), the USB DMA path closed until the controller's reset (service.rs), the trace stopped and the GPU and AoC fenced (service.rs), the repeater's tune and the bootloader's log skipped (main.rs), the boot's choice of Android not applied (main.rs), the modem taken down first (payloads/modem). **Open, the owner's call:** the sensors process is not started (payloads/init: the AoC is in the last session's state and its start knows only the bootloader's), so no sensors and no sound until a boot thru the bootloader; a recovery request is not answered in such a session (it makes the next restart a bootloader's, then it is); `reboot fastboot` goes by the vault's wish and a reset; the 8a keeps the bootloader's restart.
- **Tested on the host:** tools/keep-check (keep.rs itself: the layout, the record, the armed test against a bootloader's `x0`, a RELOAD's tag and a torn record, the bootconfig's trailer, the tree's cells). The production and development kernels build; the ELF has `__data_snap` at .data's length after the page tables.
- **The device run must check first** (none made): the boot's "restart:" line and its byte count; the chord on a marked slot (the attest screen with no bootloader screen, "restart A#1 of this power-on" in the log, fact 31 = 7); a second chord (A#2); the display, touch, USB, UFS, WiFi and the modem after it; a restart with an update written (must go thru the bootloader); `diag heap` for the second region's size.

### Android as managed guest

- Graphene/Android is **left alone** — its boot images are not modified, they are *relocated*: `boot.img`/`vendor_boot` contents live as staged payloads in the ferros partition (vault objects, BLAKE3-verified like everything else).
- **Seed stays dumb.** Seed never parses Android images — its job remains verify-and-jump, nothing else grows the trust anchor.
- **The kernel does the chainload**, as a capability sibling to RELOAD: load staged kernel Image + DTB + ramdisks, tear down to Linux arm64 boot protocol state (MMU off, caches clean, x0 = dtb, jump — EL2 entry is fine), go.
- **ABL impersonation is the real work item:** Android init expects androidboot.* bootconfig (slot suffix, serial, hardware rev, verifiedbootstate…) that ABL normally synthesizes. ferros must reproduce these or Android userspace misbehaves in non-obvious ways.
- **OTA caveat (stated plainly):** chainloaded Android cannot self-update its kernel — its OTA wants the boot slots, which are ours. Kernel/vendor updates get re-staged through ferros (future: ferros-bridge stage-android <boot.img>); system-partition OTA still works normally.

### As built on husky (2026-10-22)

The chainload above is not built. What runs instead is mirrored gates:
- **Slot b** holds cold ferros.
- **Slot a** holds the hv gate (hv/src/gate.rs) in front of Android's own kernel, with the same ferros packed in. `tools/husky-cold.sh` rebuilds and flashes both slots on every deploy, the booting slot first and the other once ferros has booted from it, never switching slots (since 2026-11-18). Since 2026-12-11 the script has no other order (`FERROS_ONE_SLOT` and `FERROS_BOTH_AT_ONCE` are refused), and what it writes is the gate with the seed packed, not a kernel (above, "The slots hold the seed").

How a boot goes:
- **Every boot lands on the gate**, from either slot, and the gate starts ferros. As built on 2026-10-22 it showed "Ready?": power, or 1 s untouched on dev builds, gave ferros; volume down gave Android; volume up held. Since 2026-12-03 the hv's gate shows and asks nothing (the chooser only with `FERROS_GATE_CHOOSER=1`), and Android is reached only by the one-shot word ferros leaves ("Android only by the identity's choice", below).
- **The slot ABL boots is the UFS boot LUN's, not devinfo's** (measured again 2026-10-23): `fastboot --set-active=b` left ABL booting slot a and marked a "de-activated" (devinfo flag bit 3), which ABL refuses — twelve seconds to fastboot on every boot until a `--set-active=<the current slot>` or a ferros boot rewrote the word. Both slots carry the same image, so the flash scripts no longer switch slots at all (`tools/husky-cold.sh`, `tools/husky-mirror-slot-b.sh`); slot b's own boot-chain partitions (dtbo, init_boot, vendor_boot, vendor_kernel_boot, pvmfw, vbmeta) were mirrored from slot a's factory build the same day, so the slots are byte-identical where ABL reads them. ABL copies the vendor and init ramdisks to G#8600_0000-G#8900_0000 (its log), inside the display server's heap region — harmless, the heap is written before it is read.
- **A session never leaves for fastboot on its own any more** (2026-10-23): a PT transfer half-open for 16 s is dropped and the endpoint re-armed (`PT_STALLS` in DIAG) instead of ending the session; the host's first DIAG after a fresh enumeration tripped it on three of the day's four flashes. The no-enumeration and idle exits already apply only with no process alive. `bridge reboot fastboot` is the one way out.
- **Dev builds have USB up at the gate** (since 2026-10-23): the controller is brought up before the screen and serviced while the gate waits, so the host answers it like the keys — `ferros-bridge gate ferros|android|hold` (an EP0 vendor request, G#5C) — and the service takes the enumerated controller over after the press, so the host sees one device. Release builds bring USB up only after the press.
- **Open (2026-10-23): Android by the volume key came up with its display stuck on the logo** (adb was up), while Android by `bridge diag android` (the marker, which skips the gate screen) came up fine from the same hv — and a test hv whose marker path also paints Ready? and restores the splash (`FERROS_GATE_PANEL_TEST=1 tools/husky-hv.sh`) booted Android with SurfaceFlinger presenting, as far as the host can tell without eyes. The remaining difference is the key itself being held into Linux; the owner's next test is a *tap* at the gate.
- **Android is one-shot, and it is a slot switch.** (As built 2026-10-22; since 2026-12-12 no gate's key and no `gate android` starts it, only the two ways below.) Volume down (or `gate android`) at slot b's gate, or `bridge diag android`, makes slot a active and leaves a marker in the ramoops block the moment the disk link is up — before the vault, the display or the shell — and resets. Slot a's gate takes the marker and boots Android without asking, once. Android cannot be chainloaded from slot b: its own Android partitions are not a working system (`product_b` is empty), so the one boot through ABL into slot a is the price of the choice.
- **A reboot from Android lands on slot a's gate again**, and from there on ferros. Verified 2026-10-22: `diag android` → Android on slot a → `adb reboot` → ferros on USB 17 s later, shell up. Before this, the volume-down path set no marker and slot a held an oracle capture build, so Android was a trap (owner).
- **Not yet:** USB up during the gate on dev builds, so the host can choose before anything boots (owner's ask). Today the host chooses from a running ferros.

### Boot selection

- Default path is **always ferros** — silent boot never lands in Android.
- Android boots only on explicit physical input: a volume key held through early boot (GPIO read at EL2, small driver). Superseded 2026-11-21: Android starts only by the attested identity's choice ("Android only by the identity's choice", below).
- Future: NFID/sticker-gated — Android as a summoned domain, invisible unless its token is present.

### Production: pure ferros, no Android (decided 2026-11-24)

The owner, 2026-11-24: "Default pure ferros, we do not support Android dual boot. Period. This will be the first legit production build and deploy." And: "if they want to enable the development gate that lets them run Android and build it themselves, they can but we do not host built OS images that run Android in any way."
- A production build has no way into Android or its recovery: the hv's gate honours neither ANDROID_ONCE nor RECOVERY_ONCE (ferros, or fastboot with no ferros packed); the kernel's ANDROID_ONCE writer (platform::android_once), the Android launch, `diag android` with every other DIAG subcommand, and the recovery "yes" are compiled out (`cfg(ferros_production)`), so a production path that still reached them would not compile. (The Start into launch was compiled out with them until 2026-12-12; it is now in no build.)
- The Android code below stays in the source, behind the development build, for people who build it themselves.
- The hosted image is bare (no hv, no Linux Image): docs/FLASHER.md "Production images". Decided 2026-12-10: on production the boot image is the seed alone, signed with the owner's AVB key; until the seed is built it is the kernel with its AVB footer.
- Updating a locked phone (the in-ferros A/B updater, "Allow unlocking" in Security, kernel updates as vault writes) is designed in docs/FLASHER.md "Updating while locked", for the owner.

### Android only by the identity's choice (decided 2026-11-21; development builds only since 2026-11-24)

The owner, 2026-11-21: Android keeps Google's own identity (no keys of ours under it, the "plate and papers" it would have without ferros), and it starts only when the attested identity chose it, by a reboot ferros triggers.
Since 2026-12-12 that choice is a one-time act, never a standing one. The owner, 2026-12-12: "since it's a dev build, I'd just remove the boot into android by default entirely so when you want to it's a one time gig. ferros should always be default. production builds don't even ship with it and we really only use it for bringup captures and a few random apps that I need, mostly Chrome." ferros is what every boot ends in; Android is reached by "start Android now" on the settings' Android page and by `diag android` over the cable, each for one boot ("The two ways into Android", next); Android's recovery is reached by the recovery paths below.
From 2026-11-21 until then a "Start into: ferros / Android" setting on the Settings page was the person's standing choice for the device, beside "start Android now": ferros booted, attested, then rebooted into Android when the person had chosen it (below, "Start into (removed 2026-12-12)").
Production builds have no gate screen and no Android. An ordinary development build's gate asks nothing and shows nothing (since 2026-12-03, hv 8a18f9a5). The 1 s chooser (power ferros, volume up hold) is a flag-only development aid, an hv built with `FERROS_GATE_CHOOSER=1`, and the kernel's own gate where no hv ran before it; its untouched second is ferros, and since 2026-12-12 no key at it gives Android.

**The two ways into Android (owner, 2026-12-12).** The owner, 2026-12-12: "ONE way to launch android, you MUST be on a dev build AND must ALREADY be attested!!! From the ferros settings ONLY! Which then rebots with a ONE TIME BOOT TO ANDROID FLAG WITH ZERO SECOND ATTESTATION EVER!!!" And later the same day: "With the cable is fine too, you need a way to get into Android if needed." So there are two ways and no other, and both hold to the one rule: a development build, a person already attested, ANDROID_ONCE and a reset, then straight into Android with no attest screen and no second approve on the way.
- **From the settings:** "start Android now" on the Android page (two taps; the map, SYS_UNLOCK op 13 request 0 with the Settings right). The kernel takes it only with a person present on a device that allows Android (process.rs op 13, service.rs `store_unlock` op 13), and the service loop launches (service.rs `ANDROID_REQ`), the person checked again.
- **Over the cable:** `ferros-bridge diag android` (and `diag "android here"`, which leaves the active slot as it is), refused with "no one has attested" unless a person is present; it does not ask whether the device allows Android. `tools/husky-cold.sh --android` is this.
- **What both then do:** misc is read, and a recovery request Android left there stops the launch until the person has answered it; slot a is made active (`slot::set_active(0)`, Android's slot on both boards; not by `android here`); the word is left (platform::android_once) and the device resets (platform::reboot: the identity's keys dropped, ferros's memory zeroed, PSCI SYSTEM_RESET). The bootloader boots the active slot's image, whose hv gate takes the three one-shot words, clears them, and on ANDROID_ONCE answers Android at once, before the packed seed or kernel is touched and with nothing shown or asked (ferros_hv gate.rs `ask`, main.rs `hv_primary`). ferros does not run between the reset and Linux, so nothing can ask for an attest.
- **The word.** The hv goes on into Linux only on ferros's one-shot word: ANDROID_ONCE for a normal boot, RECOVERY_ONCE for a recovery boot. All three words are cleared at every gate run, so a word counts only for the boot right after it was left. They live in the ramoops page G#FD60_0000, which the hv maps read-only to Linux (HV.md "What Android cannot write"), with the hv's own memory unmapped, so Android cannot leave the word for itself.
- **Neither is in a production build:** platform::android_once, the service loop's launch and every DIAG subcommand are compiled out, the map has no Android page, and a production hv honours no word.
- **Ended 2026-12-12, with the rule:** the kernel's `android` power switch (process.rs `POWERS`, service.rs `android_request`; for a launcher nobody built, in no one's grants); volume down at the kernel's own gate (ready.rs: the chevron, `Choice::Android`, and main.rs's set-active, word and reset before the vault opened); volume down at the hv's chooser (gate.rs, telemetry 3, FERROS_GATE_CHOOSER builds), and the kernel's reading of that answer; `ferros-bridge gate android`. A gate's keys now are power (ferros) and volume up (hold), and every gate ends in ferros.
- **Where ferros can still come up instead of Android** (the word is lost or not honoured, and the person finds the attest screen, or the deck on a device that unlocks at boot; Android does not start after it, since nothing remembers the request):
  - a session that began with the hv's jump from a running Android: every reset ferros has ordered from one was a power cycle, which decays the word in DRAM (HV.md "`bridge reboot fastboot` from a jump", measured 2026-11-15). Not fixed: carrying the request across a power cycle means a kernel that launches Android before any attest, which is the kind of path the rule ends. Whether a session begun by ferros's own restart (the chord, `reload`) resets warm is not measured.
  - a recovery boot, or a boot whose bootconfig the gate cannot read: the gate reads those before ANDROID_ONCE and gives ferros (telemetry 4) unless RECOVERY_ONCE is there. The launch refuses while misc holds a request, so this needs the bootloader to choose recovery for another reason.
  - a production hv in the slot under a development kernel: it honours no word.
  - the bootloader falling back to the other slot: both slots hold the same gate, which takes the word and starts Android from slot a's partitions all the same (`android_from_slot_a`).
- **Not ferros's ways, and still there:** a capture hv (`FERROS_HV_ORACLE`, development only) with no ferros packed starts Android with no word (gate.rs `no_ferros`), and an unlocked bootloader can flash or boot anything; both need the host and fastboot, not a running ferros.
- Android's recovery is a different thing with its own word: the person's yes to Android's recovery request on the Android page, and `diag recovery`, both refused unless a person is present ("Recovery requests from Android" below).

**Start into (removed 2026-12-12).** The owner's words are above: ferros is always the default, and Android is a one-time act.
- **What it was (2026-11-21 to 2026-12-12).** `start_into` in the device document, the kernel's own setting (settings.rs `START_ANDROID`; SYS_UNLOCK op 13 requests 4 and 5, `diag "start into ..."`): 0 ferros, 1 Android, written to 1 only while a person was present on a device that allowed Android. main.rs armed it only for a boot nobody answered (a production boot, or a development gate's untouched second: hv telemetry 2 or 7, ferros's own gate 2 or 4), and at the first attest of such a boot the service loop launched Android if the setting said so. It was never a preference byte: as preference 8 for a day it read slot 0's surface generation, and the 8a started into Android unasked (measured on the 8a, 2026-11-21, b297 to b299). The gate could not read the setting and no mirror of it was made (the gate runs with the flash off, and Android's own reboot decays the ramoops page), which is why ferros applied it after the attest.
- **What went.** The setting and its field in the device document; its arming at boot and the launch at the first attest; requests 4 and 5 of op 13 (answered ERR now, as any request the kernel does not know); `diag "start into ..."`; the Android page's row and its words in all sixteen languages; approve kind 7 and its three messages; the "require attest" guard 1 with its checkbox, its row among the settings that follow the person and its fact's reader (AUTH.md "Require attest", SETTINGS.md).
- **What an older device keeps, and what reads it: nothing.** A device document that still carries `start_into`, `guard_start_into_identity` or `guard_start_into_follow` loads as before: the document's parser passes over a field its schema does not name (vsf `SectionBuilder::parse`: an unknown field's values are read past and discarded), bit 1 of `guards` is masked off as the document is read (settings.rs `apply`: only bits that name a guard), and the next write of the document leaves all of them out. A "require attest guard" fact numbered 1 left in a person's space stays there unread: no setting names it (ferros_space `settings::ALL`), so the identity service hands the kernel nothing for it. No reader was kept for any of them.
- **The gates' answers** mean what they meant, less the setting: an untouched second (telemetry 2) and a production boot (7, or the kernel's 4) are ferros, and ferros stays.

**The disclaimer, once per person** (owner, 2026-11-01, android_behind_attestation): the Settings page's Android page shows it in full while the device does not allow Android and the person present has not accepted it before. Its button asks for an approve on the attest screen (since 2026-11-24, AUTH.md "Approve on the attest screen"; until then a second handle-entry screen, ahau kind 6 and SYS_UNLOCK op 14): the approve's screen comes up (nothing locks since 2026-12-08; until then the device locked at once), and the handle typed on it (no tap, no hold) is the person's approve, at which the kernel keeps the acceptance in the person's identity class (kvault `ANDROID_DISCLAIMER`, a VSF document with the text's number and the Eagle time) and writes the device's `android.allowed` = [1] (service.rs op 22). A person who accepted before turns Android on again with the same approve (op 13's request 2 is refused since); "turn Android off" writes [0] (request 1). The owner's dev devices carry `android.allowed` = [1] from the host already, so none of this stands in the way of testing; the page then shows "start Android now" and "turn Android off".

**Paths that started Android without the identity, and what became of them:**
- The gate's volume down (ferros's and the hv's): from 2026-11-21 development builds only and thru ferros's word, kept then as the developer's override; removed 2026-12-12 ("The two ways into Android").
- `diag android` / `diag android here`: refused unless an identity is unlocked (production closes every DIAG subcommand anyway). Kept as the second of the two ways (owner, 2026-12-12).
- Android setting its own next boot (forging ANDROID_ONCE or RECOVERY_ONCE in pmsg): closed by the read-only page.
- Android's own reboot: lands on the gate with no word: ferros (as before on husky; new on akita, below).
- Android's recovery and RescueParty: refused without RECOVERY_ONCE, as since 2026-11-02; the person answers the request after the attest (below), and `diag recovery` needs a person too.
- akita's slot a, the hv alone in front of Android (`ferros-mkimg gate` without `--ferros`, 2026-11-18): every boot of slot a started Android, and slot a is the active slot after `diag android`, so every reboot of Android landed in Android again. Closed by building slot a's boot as the full gate (hv, slot a's own kernel, ferros: `SLOT=a tools/akita-hv.sh`), and by the hv refusing to start Android without the word when no ferros is packed (it goes to fastboot instead). Needs that image flashed to boot_a.
- OTA: husky's firewall refuses Android's writes to the boot chain and its slot switch; akita's hv carries no firewall yet (FERROS_HV_UFS not on its build) and relies on automatic updates being off.
- Can't close in software: an unlocked bootloader. Its fastboot can flash a stock boot image (or a capture hv) to either slot and boot Android with no ferros in front of it, and the boot ROM's USB recovery restores Google-signed stages. Only the production lock closes that (BOOT.md "Locked-bootloader endgame"). DMA masters writing the ONCE page are outside stage 2 (the S2MPUs' job).

### Recovery requests from Android (built 2026-11-22)

The owner, 2026-11-22: "this one time flashey thing is annoying. We should have it boot into ferros and then have the user attest, then grant the one time boot wipe." Built in the 2026-11-02 shape (android_behind_attestation: the gate refuses, ferros reads the reason, asks in plain words, yes with proof, no clears).
- **Android asks** by writing misc's bootloader message (AOSP bootloader_message.h: `command` "boot-recovery", then `recovery\n--wipe_data\n--reason=...` for a factory reset, `--prompt_and_wipe_data` for RescueParty, `--update_package=`, `--sideload`, `--fastboot`) and rebooting. The bootloader boots recovery at every boot while the command stands; the hv's gate refuses it without RECOVERY_ONCE (telemetry 4) and starts ferros.
- **ferros reads it at boot** (main.rs, once the disk answers: slot.rs `misc_request`, classed by ferros_hal::bcb `ask`, host-tested) and keeps it in RAM (service.rs `RECOVERY_ASK`), with its arguments in the flash log. misc is not touched: it is the record, so a reboot before the answer asks again.
- **The proof scales with the stakes** (owner, 2026-11-02): a factory reset (`--wipe_data`) or RescueParty's prompt (`--prompt_and_wipe_data`) touches Android's data only, and the attest is the proof; a wipe a device admin asked for (`--reason=` naming DevicePolicyManager: Find My Device) is refused, since no one chose it at the device; anything that can change what boots (an update, a sideload, fastbootd, the bare recovery menu, any argument the classifier does not know) needs a second fleet device as well, not built, so only no.
- **The question** is the map's system question (NOTIFY.md "System questions": a note from the system, the Deck button red at 703 nm, one tap on Deck opens it, a tap of the motor as it arrives unasked), answered on the Settings page's Android page, at its top whatever else the page shows. Not a screen in ahau: ahau is the attest screen and its keyboard, which the person leaves at the attest, and a system question already has the path that waits for an answer across apps, restarts of the map and the deck's view; the Android page is where the rest of Android's choices are. In plain words, each in all sixteen languages (ferros_lang `RecoveryWipe`, `RecoveryRescue`, `RecoveryRemote`, `RecoveryChanges`): "Android asked to erase its data and reset (a factory reset). Allow it once?"
- **Yes** ("allow once", two taps, as "start Android now": a stray tap must not erase Android's data; SYS_UNLOCK op 13 request 7): the service loop checks the person again, reads misc again (it must still ask what the person was shown), leaves RECOVERY_ONCE and resets into recovery mode. misc keeps Android's arguments, so recovery wipes (or shows its rescue prompt) without the person picking it again, clears misc itself and reboots: no word, so ferros. Not taken in a jumped session, whose reset is a power cycle that loses the word.
- **No** (one tap, request 8): the command and arguments cleared in misc, nothing else there (slot.rs `misc_clear_recovery`, read back), and ferros stays.
- **A launch of Android never answers it** (owner, 2026-11-22): "start Android now" waits while a request is held (logged once), and the launch reads misc again before it resets, so a request the boot's read missed is asked too, never cleared on the way past (19357b74's clear at launch is gone). The person's no clears it and the held launch goes on; their yes goes to recovery instead. `diag android` refuses while a request stands and says how to answer.
- **Development doors:** `diag recovery ask` (what the kernel holds, what misc holds now, and the pKVM signs below), `diag recovery clear` (no), `diag recovery` (RECOVERY_ONCE and recovery, as before), and in development builds `diag recovery test` (writes the harmless request "boot-recovery" + `--just_exit`, classed as one only no answers) and `diag recovery pretend <A#1..4>` (the held class in RAM alone, misc untouched: a yes then finds misc not asking it and resets nothing).

**pKVM after a recovery wipe.** `fastboot -w` puts pKVM back on (`fastboot oem pkvm status` from `disabled (fastboot=kvm misc=auto)` to `enabled (fastboot=auto misc=auto)`, 2026-10-30), and the hv's Android then fails (pkvm_resets_on_wipe). A recovery wipe did not: on husky, 2026-11-02, a Settings factory reset let thru once by `diag recovery` ran its wipe and pKVM stayed disabled. That fits where the two settings live: `fastboot=` is the bootloader's own, which its fastboot erase handler resets and which Linux and recovery cannot reach; `misc=` would be a flag in misc's vendor space (G#800 on, where both Pixels carry Android's `theme-dark` and no pKVM flag: `misc=auto`), which recovery's wipe does not touch (it clears only the bootloader message). Not yet measured on the 8a; its 2026-11-22 factory reset (by `diag recovery` from the host) is the case to check (`fastboot oem pkvm status` next time it is in fastboot).
- ferros now logs what the bootloader handed each boot about KVM (modem.rs `KVM_SIGNS`: each word of /chosen/bootargs and each bootconfig line naming kvm, "pKVM signs from the bootloader" in the flash log, also in `diag recovery ask`). Whether the enabled and disabled states differ there is not measured yet; if they do, ferros can tell the person at its next boot, plainly, to run `fastboot oem pkvm disable` before starting Android. The gate itself runs before Linux on the same DTB and could refuse Android with that sign the same way.
- ferros does not write the pKVM setting itself: `fastboot=` is the bootloader's, in a place not found (devinfo's known words do not carry it; never written beyond the slot flags) and only `fastboot oem pkvm disable` is a documented way to set it; a misc vendor-space flag would be undocumented. Writing either waits for the owner.

### Locked-bootloader endgame (much later)

- Pixel supports one `avb_custom_key`. With the mirrored gates (both slots carry the same image: the hv, Google's own Android kernel and ferros, from `tools/husky-hv.sh`), nothing of Android is rebuilt or re-signed (corrected 2026-10-28; this line used to say the Android build must be signed by our key, which was true only of the old chainload design). The owner's key signs each slot's top-level `vbmeta`, which holds:
  - the hash of our gate image (Google's kernel rides under it, packed inside);
  - Google's own hash descriptors for `init_boot`, `vendor_boot`, `vendor_kernel_boot`, `dtbo` and `pvmfw`, copied as they are;
  - chain descriptors to Google-signed `vbmeta_system`/`vbmeta_vendor`, with Google's public keys, so Android's system and vendor verify under Google's keys as today.
- The two slots' `vbmeta` must be byte-identical. The gate hands Android slot suffix `_a` whichever slot ABL booted; locked, first-stage init re-verifies the `_a` vbmeta against the digest ABL passed, and a mismatch boot-loops (unlocked, it is tolerated). `tools/husky-mirror-slot-b.sh` already makes the partitions identical.
- What Android sees when locked: verified-boot state yellow, the key's fingerprint on the boot warning, and an attestation root of the owner's key, so apps that demand Google's attestation (banking, Wallet) may refuse, as on GrapheneOS. A new Android kernel means repacking and re-signing the gate, as now.
- Stock GrapheneOS (their key) still cannot share a locked device with ferros: one key per device, and their key cannot sign our gate.

**The USB development doors close in a production build (2026-10-28).** With `FERROS_PRODUCTION=1`, the PT dispatch answers only a reboot and a plain DIAG (status, no secrets), and refuses everything else: reload, run, memory read and poke, the vault store, the display read, spawn, seal, and every DIAG subcommand. ABL checks only what it boots, so without this a cable could replace the running kernel of a locked phone. One gate at the top of the dispatch (service.rs); dev builds compile it out. The portal (STATUS.md 7) will grant those verbs back to the owner's identity.
- Opened since, each its own door with its own gate: a kist offered to stow (the person's Stow on the glass), the held read, the install door (its state, the A/B update behind the person's approve, and the person's device log while a person is attested, whatever the door's state; the rest only while the device is not installed; FLASHER.md "The install door", "The device's own log").
- **Tested** by hot-loading a production kernel into RAM: the plain DIAG answered, `diag keys` and a memory read got the refusal, a reload was refused (the phone stayed on it), and a reboot brought back the flashed dev build. The bridge does not expect a refusal mid-transfer and lost step after the refused reload; the next command was fine.
- A production build has no "Ready?" gate since 2026-11-24 ("Production: straight to ferros"); before that it waited for the power key.

**Signed and unlocked: done (2026-10-28).** ABL verified slot b's whole chain under the owner's key, still unlocked: the next boot's record reads `Last AVB: avb_ret=OK`, `avb_veritymode=enforcing`, `avb_error_parts=` (none), and `boot_state: 160000:20260505:20260505` (OS 16, both security patch levels, which ABL could not find while verification was off).
- **How it is built:** in Rust, `ferros-mkimg` (tools/mkimg/src/avb.rs), not avbtool.
  - Google's top-level `vbmeta` does not hash `boot`: it *chains* to it (and to `init_boot`, `vbmeta_system`, `vbmeta_vendor`), each carrying its own signed `vbmeta`.
  - So `avb-sign` gives the gate image its own footer `vbmeta`, signed with the owner's key: the gate's hash, Google's boot properties and rollback index carried over, the whole 64 MiB partition with the footer in its last 64 bytes.
  - It re-points the top-level `boot` chain at the owner's key and signs the top level with it. The other 22 descriptors are Google's, byte for byte.
  - Both images are made by one command, and are checked as ABL checks them before either is written.
- **The key:** RSA-4096, `keys/avb.vsf` (VSF section `avb_key`: `kgr` = its primes, `kvr` = its modulus; types added to vsf for this, deprecated as legacy). `avb-pubkey` makes the blob for `fastboot flash avb_custom_key`, fingerprint sha256 `f066329b2b8a763f51dde7fd74d60b7250112a42afb0ea4a9c155f9080bfe3f0`. The blob builder reproduces Google's own keys' blobs byte for byte (a test).
- **Reading the verdict:** ABL's log is in RAM at `G#FD80_0000` (512 KiB) and ferros reads it with `bridge read`. Each boot's log ends its AVB part with a `Last AVB:` record of the boot before.
- **What it found about slot a:** its `init_boot`, `dtbo`, `vendor_boot` and `vendor_kernel_boot` do not match the build installed (CP1A.260505.005, the same build as the factory image). Their data was patched with the footers left stale or gone: root in `init_boot`, earlier hv and oracle tweaks in the rest. Slot b carries the stock images (`tools/husky-mirror-slot-b.sh`), so it verifies clean.
- **Both slots verify end to end under the owner's key (2026-10-28, overnight).** The top level now hashes `dtbo`, `vendor_boot` and `vendor_kernel_boot` *as installed* (slot a's patched images, mirrored on b), and `init_boot` is chained to the owner's key like `boot` and re-signed: root's patched image under its own footer, Google's properties and rollback index carried over.
  - **How:** `ferros-mkimg avb-sign --installed <dir> --google-init-boot <factory init_boot.img> --out-init-boot <file>`. Each hash spans exactly the image's own length, read from its header (`avb::image_len`: DT table total_size, vendor boot v4 sections, boot v4 sections). For the factory images that reproduces Google's image_size for all four (a test).
  - **On husky:** ABL logs `avb_ret=OK`, verity enforcing and no error parts on both slots. Android boots from each (42 s, `_a`, root), and Android reports the owner's key as its verified-boot key (`ro.boot.vbmeta.public_key_digest` = f066329b…).
  - **Kept so:** the top-level vbmeta and init_boot on the device were made once with `avb-sign --installed`. Since 2026-11-18 (the factory zip and the installed copies under /mnt/Harbor/tmp were cleared on 2026-11-17) `tools/husky-cold.sh` signs only the gate, with `ferros-mkimg avb-footer --key keys/avb.vsf --google-boot <template>`: the template is an earlier signed boot partition (`target/avb/boot.img`, else the newest image in `/mnt/Harbor/Android/husky/images/`), which gives the partition size, Google's properties and the rollback index; the vbmeta on the device already chains `boot` to the same key, so it is not rewritten. Every flashed image is kept with its blake3 in `/mnt/Harbor/Android/husky/images/`. A new top-level vbmeta (a new Android build, a new root patch) needs the factory zip and slot a's installed images again. `init_boot` is flashed once, not on every run: it is chained by key, so any copy signed with the owner's key verifies.
  - **If root or Android's boot images change** (a new Magisk patch, an Android update), the installed copies must be refreshed and re-signed, or that slot fails verification (harmless unlocked, a refusal once locked).
- **Production images (2026-12-04, docs/FLASHER.md "Production images"):** `tools/akita-production.sh <board> <factory zip>` signs a bare production ferros for a person's device from Google's base build (the one the release pins: akita cp2a.260805.005, husky cp1a.260505.005): `avb-sign` without `--installed`, so the top-level vbmeta keeps every descriptor Google's (the base flash writes Google's stock images, which they hash) and only its `boot` chain is re-pointed at the ferros key and the whole re-signed with it; the boot partition takes Google's boot properties and rollback index from that build's `boot.img`. That vbmeta is what the lock needs (FLASHER.md "Re-lock"); the release carries it per board (role `vbmeta`). keys/avb.vsf is read by path only.
- **`diag part avb <partition>`** reads any partition's own AVB metadata (behind its footer, or at the start of a `vbmeta_*`) over USB, read-only (kernel/src/partfs.rs).
- Both slots carry the signed gate and the owner-signed `vbmeta`, and `avb_custom_key` holds the owner's key.
- **Android only runs from slot a (measured 2026-10-28).** Android launched from the gate on slot b hung about 10 s into its kernel: first-stage init could not load `vh_mm.ko`/`vh_sched.ko` ("No such file or directory"), and the vendor drivers never probed. Android's console ring, read from ferros at `G#FD3F_F000` after the reset, showed it.
  - **The cause:** the Android kernel packed in the gate is slot a's own `boot_a` (`husky-hv.sh`, from the 2026-10-13 backup; it is not the factory kernel), so it needs slot a's companions. `tools/husky-mirror-slot-b.sh` gives slot b the *factory* `init_boot`/`dtbo`/`vendor_boot`/`vendor_kernel_boot`/`pvmfw`, whose modules do not match it. "Identical slots" holds for the gate, not for the images ABL loads beside it.
  - **Slot a is the active slot again.** There, with verification on and verity enforcing, Android boots in 42 s (orange because unlocked, root intact) and ABL logs the four stale-footer partitions without stopping.
  - **Slot b now carries slot a's companions** (owner's pick, 2026-10-28): `tools/husky-mirror-slot-b.sh` now does exactly this (from Android with root, skipping identical pairs, hashing each copy; `--factory` keeps the old behaviour). Compared pair by pair afterwards: all 22 slot partitions identical except `dram_train`, the bootloader's own per-slot DRAM calibration; Android's dynamic partitions exist for slot a only (`system_b` is a 147 MB leftover the gate now steers past), and userdata, metadata, persist and the modem data are shared, not slotted. `init_boot`, `dtbo`, `vendor_boot` and `vendor_kernel_boot` copied a→b from Android with root, each verified by sha256. Slot a's originals are backed up in `/mnt/Harbor/tmp/husky-backup-2026-10-28/`. `pvmfw`, `vbmeta_system` and `vbmeta_vendor` were already identical. Since then all four are signed under the owner's key (above).
  - **The gate never rewrote slot b's suffix.** ABL writes `androidboot.slot_suffix:=_b` (bootconfig's override form, after an `_a` from vendor_boot's own bootconfig; the last assignment wins), and the gate matched only `= "_b"`. So Android launched from slot b's gate ran with `_b`: magiskinit printed `slot=[_b]` and init set up `/system` on `system_b`. Verification off, that mounted the stale `system_b` without a word. Verity enforcing, it fails (`Hash device is too small`, then `Attempted to kill init`).
  - **The gate now rewrites every slot-b assignment** (`= "_b"`, `:=_b`, `=_b`).
  - **Then the rewrite hung the gate** (the SoC's watchdog reset it, "APC Watchdog Early": nothing feeds it until Linux's driver does). The bootconfig checksum sits at the initrd's end less 16, at any alignment (G#8905_66E5 that boot), and the gate stored it as a 32-bit word with the MMU off, where an unaligned store faults. The old code had the same store but never reached it, because its match never succeeded. It is now written byte by byte, once. The hv also logs before and after the rewrite now, which is how pstore showed the hang.
  - **Android runs from either slot (2026-10-28, owner's hand at slot b's gate):** boot animation, `ro.boot.slot_suffix = _a`, verity enforcing, root; the gate logged "slot suffix rewritten to _a". The slot-a path (`diag android`) works too (57 s). Slot b is the active slot.
- Dev stays unlocked (orange state). **Never lock until the signed chain is proven** — and macOS/stock recovery escape hatches stay per the M1 rules.
- Why lock at all, and why with the owner's own key: see Boot integrity under the "Ready?" gate (evil maid, trust-on-first-use, the on-screen key ID).

---

### Can Android be kept from writing the boot chain? Measured 2026-10-17

The question behind dual boot: once both slots are signed with the owner's key and the bootloader locked, Android (its OTA engine as a matter of routine, or anything with root) can still *write* the inactive slot and `devinfo` — the lock only governs what ABL will boot. On a locked bootloader that turns "re-flash ferros" into "unlock and wipe". The hardware answer would be UFS power-on write protection: a per-LU provisioning type, armed by one device flag (`fPowerOnWPEn`) that only a reset clears. ferros read the flash's own descriptors (`bridge diag ufsdesc`):

```
DEVICE_DESC len 89 ocs 0: numLU 1 bootEnable 0 descrAccessEn 4 features G#B300
bConfigDescrLock 0 bBootLunEn 2 bCurrentPowerMode 17 fPermanentWPEn 0 fPowerOnWPEn 0 fDeviceInit 0
CONFIG_DESC len 230 ocs 0: bootEnable 1 descrAccessEn 1 initPowerMode 1 highPriorityLUN 127
LU0: enable 1 bootLunId 0 writeProtect none memType 0 blockSize 4096 blocks 62436352 = 243892 MiB
    GPT: persist(131072K) klog(16384K) misc(1024K) frp(512K) efs(65536K) efs_backup(65536K) modem_userdata(65536K) trusty_persist(65536K) trusty_userdata(131072K) metadata(65536K) fips(2048K) ufs_internal(4096K) boot_a(65536K) init_boot_a(8192K) vendor_boot_a(65536K) vendor_kernel_boot_a(65536K) dtbo_a(16384K) vbmeta_a(64K) vbmeta_system_a(64K) vbmeta_vendor_a(64K) pvmfw_a(1024K) modem_a(204800K) boot_b(65536K) init_boot_b(8192K) vendor_boot_b(65536K) vendor_kernel_boot_b(65536K) dtbo_b(16384K) vbmeta_b(64K) vbmeta_system_b(64K) vbmeta_vendor_b(64K) pvmfw_b(1024K) modem_b(204800K) super(8331264K) userdata(105728104K) ferros(134217708K)
LU1: enable 1 bootLunId 1 writeProtect POWER-ON memType 3 blockSize 4096 blocks 8192 = 32 MiB
    GPT: bl1_a(16K) pbl_a(80K) bl2_a(540K) dram_train_a(100K) abl_a(4096K) bl31_a(256K) tzsw_a(20480K) gsa_a(1024K) gsa_bl1_a(96K) ldfw_a(4096K) dpm_a(36K) gcf_a(352K)
LU2: enable 1 bootLunId 2 writeProtect POWER-ON memType 3 blockSize 4096 blocks 8192 = 32 MiB
    GPT: bl1_b(16K) pbl_b(80K) bl2_b(540K) dram_train_b(100K) abl_b(4096K) bl31_b(256K) tzsw_b(20480K) gsa_b(1024K) gsa_bl1_b(96K) ldfw_b(4096K) dpm_b(36K) gcf_b(352K)
LU3: enable 1 bootLunId 0 writeProtect none memType 0 blockSize 4096 blocks 1024 = 4 MiB
    GPT: devinfo(8K) pinfo(8K) blenv(8K) mfg_data(3280K)
LU4: enable 0 bootLunId 0 writeProtect none memType 0 blockSize 1 blocks 0 = 0 MiB
LU5: enable 0 bootLunId 0 writeProtect none memType 0 blockSize 1 blocks 0 = 0 MiB
LU6: enable 0 bootLunId 0 writeProtect none memType 0 blockSize 1 blocks 0 = 0 MiB
LU7: enable 0 bootLunId 0 writeProtect none memType 0 blockSize 1 blocks 0 = 0 MiB
```

- **LU1 and LU2 (the bootloader's two 32 MiB boot LUs) are the only power-on-protectable LUs.** Google provisioned the protection for their chain. Ours — `boot_b`, `vbmeta_b`, `dtbo_b`, the `ferros` partition — sits on LU0 beside `userdata`, and `devinfo` on LU3 with no protection type; protecting either LU would freeze Android's own data. **No hardware barrier for our slot on this phone.**
- **`bConfigDescrLock = 0`**: the LU layout is *not* locked, so the flash would accept a re-provisioning (a new power-on-protected LU for our chain) — but writing the Configuration Descriptor erases every LU, the bootloader's two included, and with ABL gone there is no fastboot and no public ROM recovery on Tensor. That is a brick, not a factory reset. Not a path.
- **`fPowerOnWPEn` is not a barrier against Android either (2026-10-17).** ferros arms it at every cold boot (main.rs, `UFS_POWER_ON_WP` in DIAG), and the flag was clear again after a hot reload whose UFS bring-up resets the device: JEDEC clears it on a hardware reset, not only a power cycle, and the Exynos driver Android runs has a `device_reset` hook (ufs-exynos.c `exynos_ufs_dev_hw_reset`) that fires on probe. So Android's kernel comes up with the bootloader LUs writable whatever ferros did before the hand-off. Arming it still costs nothing and covers the window up to that reset.
- **Using Android for real, today (no hardware sandbox exists on this phone):** the one routine writer of slot b is the OTA engine (GMS SystemUpdate + `update_engine` stream the update straight into the inactive slot, then switch the Boot LU). Before any real use: Developer options → Automatic system updates off, and with root disable the updater (`pm disable-user --user 0 com.google.android.gms/com.google.android.gms.update.SystemUpdateService`, `settings put global ota_disable_automatic_update 1`). Nothing in Android touches the `ferros` partition or LU3 except the boot-control HAL's own-slot mark. If slot b is ever overwritten, `tools/husky-cold.sh` puts ferros back in minutes; the vault on the `ferros` partition is untouched by an OTA. The hypervisor oracle (later) is the real answer: a UFS command firewall under Android.
- **`fPowerOnWPEn = 0` under ferros**: ABL does not arm the protection before jumping to us; even LU1/LU2 are writable from this kernel. Whether ABL arms it when booting Android: to read from Android's sysfs. ferros should arm it at boot regardless (one SET FLAG; the next reset clears it, and fastboot runs before anything sets it) — pending the owner's yes.

What remains, in order of cost: (1) **signed and unlocked** — images signed with the owner's key so ABL *reports* tampering (orange/yellow), ferros re-flashed from fastboot when Android stomps on it; integrity by detection and recovery, never by prevention; the posture today minus the signing. (2) **A UFS command firewall at EL2** — ferros stays hypervisor, Android runs at EL1 with the hardware passed through, but the UFS doorbell is trapped and the 32-slot command list shadowed: every SCSI WRITE's LUN/LBA is checked against the protected set before the real doorbell rings. No virtual disk, one trap per command batch, the S2MPU fence already keeps the device's DMA out of ferros's memory. The only sandbox that holds against root inside Android; a bounded project, not pKVM. (3) **No Android.** Locking the bootloader before (2) exists is the one thing not to do.

**Decided (owner, 2026-10-28): (2) gets built, after the signed vbmeta (signed-and-unlocked first), and the hv blocks Android's UFS device reset too.**
- **Blocking the reset:** with it blocked, the `fPowerOnWPEn` the gate arms before starting Android stays armed for the whole session, so LU1/LU2 (Google's bootloader chain) are write-protected by the flash itself on top of the firewall. That is the owner's yes to arming it.
- **Refused to Android:**
  - writes and UNMAP to `boot_*`, `vbmeta_*`, `init_boot_*`, `vendor_boot_*`, `vendor_kernel_boot_*`, `dtbo_*`, `pvmfw_*`, `devinfo` and the `ferros` partition;
  - any write to LU1/LU2;
  - WRITE BUFFER (flash firmware);
  - descriptor writes (the configuration descriptor would erase every LU);
  - flag and attribute writes that change protection (`fPermanentWPEn` would freeze the flash for good).
- **Allowed:** reads anywhere, and writes to the rest of LU0.
- **Order of work:** the hv's direct-I/O hang and freeze (HV.md) come first, so the firewall is not debugged on an unstable path. It is also a prerequisite for locking, per (3).

## Genesis Boot (First Boot Ever)

```
No root ring entry and no spine exist on any medium:
  1. Write root entry 0 to the root ring: the spine's first residence,
     a run of the tract's clean space; reserve the next residence
  2. Write second copy per Mirror Media table
  3. Generate root capability (BLAKE3 of TRNG seed)
  4. Write genesis spine entry:
     - generation: 0
     - HAMT root: nil
     - plow: the tract's start, as the engine sets it at genesis
     - prev_hash: hp(BLAKE3, [0; 32])
     - the kernel: its hash, signature and block runs
  5. Derive initial kernel caps from root cap
  6. Continue to Stage 5 (USB init)
  7. System is bootable, state will accumulate
```

The seed finds the kernel thru the vault, so the vault and a kernel in it must exist before the first boot thru the seed. Who writes the first genesis is open (ONE-VAULT.md, "Open, the owner's"). The Pro starts from a fresh genesis: no old layout is migrated (owner, 2026-12-10).

---

## Pre-Boot Log Buffer

```
Before the ledger server starts, the kernel logs to a fixed ring buffer:
  - Allocated in BSS (no heap needed)
  - Raw VSF documents, unchained (no prev_hash)
  - No capability validation (server not running)
  - Overwrites oldest entries on wrap

When the ledger server starts (Stage 8):
  - Receives pre-boot buffer contents via IPC
  - Establishes genesis ledger entry
  - Chains pre-boot entries as entries 0..N
  - Pre-boot buffer released
```

As built (2026-11-17, LEDGER.md "Stage 0 as built"): the kernel keeps the ledger's flash ring itself (flashlog.rs), opened right after the UFS link is up.
The pre-boot buffer (ferros_ledger `preboot`, 2^6 entries in the kernel's static memory) holds what the kernel says until the ira is held, because nothing reaches the flash unsealed; vault boot's `flashlog::flush` then writes it, sealed and chained after the ring's head, and every line after that is on the flash before its call returns.
A boot that dies between the UFS link and the ira is covered by the glass console and the ramoops report, where every waiting line also goes.

---

## Hot Reload vs Cold Boot

```
Cold boot (power cycle):
  Seed runs → kernel loads fresh → full Stage 0-8

Restart (decided 2026-12-10; built 2026-12-11 under the hv's gate and run on the Pro, (ONE-VAULT.md "Run on husky, 2026-12-11")):
  A jump to the hv's kept seed → the seed verifies the kernel from the vault → full Stage 0-8
  (ONE-VAULT.md "A restart is a jump to the seed, as built"; ferros-bridge reload = send, store, this restart)

Hot reload (ferros-bridge ram-reload, which was `reload` — works on any target with live USB):
  Kernel receives new binary over USB PT
  Copies to staging DRAM
  Jumps to new kernel entry point
  Stage 0-1 re-run (hardware re-init)
  Stage 2 skipped (spine not needed, state was live)
  Stage 3-8 re-run

  Key difference: hot reload does NOT scan vault root
  The previous kernel's state was live in memory
  New kernel re-initializes hardware but inherits DRAM contents
  This is a development convenience, not a production path

Pixel 8 note: hot reload is the ONLY fast dev loop on Tensor — fastboot boot is broken
(see ABL facts), so the cold path is always flash-to-slot + reboot. Getting USB up
is therefore the gating milestone for iteration speed.
```

---

## Timing Budget

```
Stage 0: Hardware Init      <50ms    (cache, MMU, DTB parse)
Stage 1: Storage Init       <200ms   (UFS ping; was SD probe on FP5)
Stage 2: Vault Root Scan    <100ms   (ring scan, BLAKE3 verify)
Stage 3: PAC Key Init       <1ms     (TRNG + register write)
Stage 4: GIC + Interrupts   <10ms    (register config)
Stage 5: USB Init           <100ms   (PHY + enumeration)
Stage 6: Capability Restore <50ms    (deserialize + verify)
Stage 7: Process Restore    <100ms   (depends on snapshot size)
Stage 8: Process Launch     <100ms   (server spawning)

Total target: <500ms from seed jump to the first process running
              (husky: measured from the "Ready?" press; the plumbing stages before it are not counted)
              <1s including ABL + seed
              (excludes 10s unlocked-bootloader nag — eliminated when locked with our key)

Watchdog: Tensor G3 hardware watchdog fires at ~60s — kernel must pet it before then.
```

---

## Failure Recovery

```
Spine corrupt on primary:
  → Fall back to mirror copy (per Mirror Media table)
  → If mirror valid, restore from it, repair primary
  → If both root ring copies are lost, the recovery scan (RING.md "The root ring")

Spine generation mismatch between copies:
  → Use higher generation (more recent)
  → Repair the stale copy from the fresh one

BLAKE3 chain break in ring:
  → Scan backwards from newest entry
  → Find last entry where chain is valid
  → Restore from that point (lose entries after break)
  → Log the corruption event

Capability table corrupt:
  → Fall back to previous generation's cap table
  → If no valid generation, genesis boot with root cap only

Process snapshot corrupt:
  → Skip that process, log error
  → Other processes restore normally
  → Corrupt process must be restarted manually

Boot slot corrupt (Pixel 8):
  → ABL marks slot failed, falls back to the other slot (the seed's other copy)
  → Recovered slot re-flashed from the good one at next ferros boot (future)
```

---

## Open Items (Pixel 8 bring-up)

First boot achieved 2026-08-14 (husky, slot a, `--pad 16`): image accepted, kernel ran ~60s to watchdog, no entry fault.
Watchdog defeated same day — kernel now runs indefinitely (survived 5+ min, no reset).
Validated and closed: mkimg LZ4, pad/image_size, entry guard, cluster watchdog disable.

1. ~~**USB enumeration**~~ — **DONE 2026-08-14: ferros enumerates as `1209:4665` on the host.** The bug was the inline eUSB2 PHY init: right register *offsets* but wrong *bits* (`rptr_mode` b1 not b10, `pll_fb_div` [11:0] not [19:8], `pll_ref_div` [3:0] not [11:8]) and — the killer — it never cleared `TESTSE.test_iddq` (b6), leaving the PHY **analog powered down** so nothing reached the wire. Fixed by a faithful port of `phy_exynos_eusb_initiate` (source pulled from Google `gs-google` kernel into gitignored [tools/pixel8/phy-ref/](tools/pixel8/phy-ref/)): correct bits + `test_iddq→0` + real timing (10us / 10us / 1000us / 28us / 2500us). ABL leaves the eUSB repeater (I2C) + PMU isolation + PHY clocks up across the jump (they persist); only the analog IDDQ/enable needed re-establishing. Earlier "Qualcomm PHY" and "trust ABL" theories were both wrong/ruled-out — the active path never ran QCOM code, and warm-init-only stayed silent 91s.
   - Host side DONE: udev rule (`/etc/udev/rules.d/70-ferros.rules`, MODE 0666) added; `ferros-bridge status` connects (`VID=1209 PID=4665 EP_OUT=G#01 EP_IN=G#81`). EP0 control transfers fully work (that's what enumeration + status exercise).

2. ~~**Device-side PT dispatch**~~ — **DONE 2026-08-15: full bidirectional PT command round trip on hardware.** `ferros-bridge diag` returns live diagnostics: SPEC → ACK → DATA → COMPLETE → dispatch → PT-framed response (SPEC + DATA, root hash verified). The DATA→COMPLETE hang was the DWC3 driver, not the protocol (`crates/cable/tests/wire_replay.rs` proved the protocol sound on host first): `bulk_out_arm`'s unconditional ENDTRANSFER errored a DEPCMD on every re-arm and produced a spurious len=0 ep2 completion that ate the first DATA packet. Fix: ENDTRANSFER only when a transfer is actually in flight. Found in one boot via the EP0 vendor debug readout (`VENDOR_REQ_DBG` G#5A / `ferros-bridge dbg`, raw event ring on G#5B / `dbg2`) — EP0 keeps working when the bulk path wedges, so the counters are always reachable. Device responses are PT-framed with each packet pre-padded to 512 so the idle-pump chunks align with packet boundaries; blast mode, no FIN. **Enumeration watchdog** (same commit series): 4s of USB silence without reaching configured → full PHY+DWC3 re-init → fresh attach; disarms only on SET_CONFIGURATION. Validated three boots in a row: self-heals to enumeration in 35-80s, zero button intervention.
3. ~~**RELOAD hot-reload**~~ — **DONE 2026-08-15: kernel-over-USB proven through three consecutive generations.** `ferros-bridge reload <bin>` sends the flat image over PT (95 chunks, per-chunk BLAKE3), the kernel stages it, write-verifies the copy, flushes the COMPLETE, clears Run/Stop for a graceful detach, invalidates the icache, and jumps. Generations **ping-pong between the two proven slots** — the ABL load base (`G#8008_0000` on husky) and base+32MiB — with the vacated slot handed to the successor via `x0 | 1` (ABL's DTB pointer is 8-aligned, so bit 0 tags a reload handoff; DIAG reports `BASE=`/`STAGE=`). Marching further up is fatal: base+64MiB staged and hash-verified fine but never came back from the jump — stay inside the proven pair. The entry path being fully PC-relative (adrp/adr throughout) is what makes the two-slot scheme work. Iteration is now build → `bridge reload` → 30-80s → new kernel answering diag; fastboot is only needed if a hot kernel bricks itself.
4. **Reboot-to-fastboot from ferros**: PSCI SYSTEM_RESET boots back into slot a; getting to fastboot still needs the button dance. Port the PMU INFORM magic from `exynos-reboot.c` (gs-google) so `ferros-bridge reboot fastboot` works.
5. **androidboot.* synthesis**: enumerate exactly what Graphene init requires for the chainload path.
6. **AVB footer** (locked endgame only): unsigned images boot with a logged ERROR_VERIFICATION while unlocked; the avb_custom_key signing path picks this up in Phase 5.

**Watchdog disable** (done): Exynos cluster watchdogs (`watchdog_cl0@G#10060000`, `watchdog_cl1@G#10070000`, Samsung s3c2410-style) are armed by ABL. Writing 0 to WTCON (base+0) clears the enable bit (halts the counter) and the reset-enable bit — done first thing in kernel_main. No PMU write needed; stopping the counter stops the reset request.

---

## Dependencies on Other Specs

```
SEED.md:        Seed verifies kernel, jumps to Stage 0
RING.md:        Ring format, generation numbering, root ring and spine entries, partition layout
VAULT.md:       Persistent object store: tract, plow, HAMT, spine (manifestus engine)
LEDGER.md:      Pre-boot buffer format, ledger server bootstrap
KERNEL.md:      Running kernel responsibilities (post-boot)
SECURITY_CHAIN.md: Trust model, key management, signature verification
```

---

## Boot time: press to ready (2026-10-22)

Only the time from the press at "Ready?" to ready is ferros's; everything before it (ABL, its unlocked-bootloader warning, the gate's wait) is vendor time or the human's. `bridge diag boot` prints the counter at kernel entry and every checklist item and named stamp (`checklist::at`) since then.

**0.66 s** on a cold slot-b boot, down from 1.28 s:
- The panel is adopted once per boot (`display::adopt_once`). The checklist used to adopt it again after the gate had, about 430 ms.
- The eUSB PHY's delays run on the generic timer. A spin count calibrated for a faster core turned the 3.56 ms the PHY asks for into 230 ms.

Where the 0.66 s goes: repeater tune + checklist draw 38 ms, UFS link 96 ms, vault + ira 38 ms, slot marking 117 ms, USB PHY + controller 4 ms, the host enumerating us 346 ms.

**Held in reserve, for when a bring-up needs the room:**
1. **Start USB right after the press** (PHY, controller, run), and do the disk, vault and slot while the host enumerates. The two overlap instead of adding up, about 0.4 s. The cost is that EP0 setup requests arrive during disk work, so the boot path has to service USB events between steps.
2. **Mark the slot after ready** (117 ms). It is bookkeeping for the next boot, not something this one needs.

Before the press (not counted, but it is how soon "Ready?" shows): the cache map 158 ms and adopting the panel 388 ms. Both are worth a look if the wait for "Ready?" ever matters.

### The boot ring (redrawn 2026-11-05)

What the panel shows from the press to home (checklist.rs), drawn to the owner's direction:
- **Where:** the attest screen's circle, the same centre and outer radius (ahau `mark_at`: r = w/3, its top at w·473/5376 + w/64), in dev and production builds alike.
- **Angle is a share of the boot:** the full circle is the whole boot, from the press to init having run, clockwise from 12 o'clock; each wedge spans its step from when it began to when it ended. The length is known only at the end, so the wedges are drawn to the previous boot's length (the report page, G#FD60_02D0, tagged; it survives a reset, not a power-on), and this boot's length is kept for the next. After a power-on the whole ring is drawn once, exactly, when init has run. No timer anywhere (owner, 2026-11-05: the 1 s per turn was a session's invention, never the owner's).
- **Lanes are cores:** the boot path in the inner lane, work beside it on another core in the outer lane (today KOHI's TRNG words on worker 3, from before the press to about 340 ms), at the same angles while they overlap. The lanes span r/2 to r and split where their areas match, so a wedge's area is its duration in either lane.
- **Colour is order:** the warm ramp, dark brick to lime.
- **The centre disc is the boot's reason:** cold (dark brick: nothing survived in RAM), restart (dark gold: the previous session's report survived a reset, or the hv's chord reset), jump (deep blue: the hv's jump from Android), reload (violet: a RELOAD from the host, timed from kernel entry since there is no press), after a panic (red: the previous report's crumb G#EExx). A watchdog bite reads as a restart.
- **Steps:** the boot path calls `checklist::step` at the end of each one (eUSB repeater, panel, board read, UFS link, flash log, ira, vault opened, vault verified, flash write-protect, slot marked, settings + service, then on the service core the wairua, which waits for KOHI's words, and init), so each begins where the last ended. A step on another core stamps `begin`/`end` itself, and the service loop draws it once it has ended. `bridge diag boot` lists every step's span and lane, and what the drawing cost.

Measured on slot a (2026-11-05):
- The boot path's drawing is 24 ms over 12 steps.
- No step list under the ring any more: the display server takes the panel as soon as home starts, so nobody could read it. Its text cost 180 ms on the boot core (Oxanium blends over the boot surface, Device memory, a bus read and write per glyph pixel). `bridge diag boot` keeps every number.
- Press to service start: 235 ms, down from 338 ms.
- **Home no longer waits for a second after the press** (it did from 2026-10-22, the ring's budget made a timer, so no boot could finish in under a second). init starts on the service loop's first pass; its first spawn derives the wairua, which waits for KOHI's words from worker 3 (339 ms). Press to init: 408 ms (was ~1050 ms); press to the first IPC: 481 ms.

**Open, low priority (owner, 2026-11-05: "not irritating me nearly as much as the old 600ms timer on a black screen"):**
- **What the owner sees:** the ring stops at about two thirds, then about five frames of black, then the keyboard and the attest screen.
- **The missing third:** the wedges drawn on the service core (wairua, init, the end of KOHI's lane). All 14 are drawn, and DECON sends a frame after each one (`diag boot`'s decon lines), yet the panel does not show them.
- **The black:** it comes with the display server's start.
- **Tried with the owner watching, and none of it helped:**
  - A: skipping the panel's raster and rate commands.
  - B: keeping the DSI link running instead of restarting it.
  - C: sending the boot surface's frame right after the modeset's last panel command.
  - D: no modeset at all (which also showed that the server's 8 bpc path draws nothing any more).
- **Next to look at:** whether the service core's writes to the boot surface reach the panel. That surface is ABL's splash, mapped Device.
- **The likely cause, found 2026-12-06 (to be seen on the Pro):** the display engine's fence (s2mpu.rs `fence_dpu`, at the service's start, from 2026-11-04, the day before this report) lets the DPU read only display-fb and display-phases, and husky's splash at G#FAC0_0000 is outside both, as akita's was when its panel went black a few frames in (BOARDS.md). The HK3 holds the last frame it was sent, so nothing went black at the fence; every frame after it was refused. Both boards now draw into ferros's own framebuffer from the first adoption (main.rs `use_own_fb`), and the hv's gate no longer skips the clear on it (display.rs `adopt`: its picture was on ABL's surface, not this one).
- **The production boot (2026-12-06, DISPLAY.md "The first frame from ferros"):** ABL's Google logo stayed under the ring (the clear was skipped on the hv's gate mark, which a production hv sets without clearing anything), and the display server lit the kernel's surface at the present stage's panel setting until the attest screen; the clear always runs now, display-fb is written black before the layer points at it, and the setting waits for the first frame of the present stage's.

**The install door's line and the first boot after the install (2026-12-06; FLASHER.md "The door on the glass"):** while the install door is open the kernel keeps the ring and writes one line under it, the station the installer is at, changed by the door's commands; the first boot after `init` was stored writes "starting ferros" under the ring just before init starts, until the display server draws over it.

## komodo (Pixel 9 Pro XL, Tensor G4): bring-up, from 2026-12-15

The owner, 2026-12-15: "This is the full on test device ... Flash anything you want".
Its captures (device tree, boot log, memory map, the bootloader's log and variables) are in the keys folder under komodo, not in the repo.

**What its own Android says, against husky.** Of 277 addressed nodes in husky's kernel sources, 274 have the same name and address in komodo's live device tree: the GIC (G#1040_0000, G#1044_0000), the cluster watchdogs (G#1006_0000, G#1007_0000), UFS (G#1320_0000), the GPU (G#1F00_0000) and its S2MPU (G#1EE7_0000), the PMU (G#1546_0000) with every power domain's word and the reboot word at G#810, the RAM log (G#FD3F_F000, 4 MiB) and the debug-snapshot header (G#D810_0000).
Different: 8 cores (four small, three middle, one big; husky has 9), 16 GB (the high RAM runs G#8_8000_0000 to G#C_0000_0000), the TPU firmware's region at G#92E0_0000, a timer block at G#1005_0000, the bootloader (ripcurrentpro) and the modem.
The bootloader has husky's verbs: `fastboot oem pkvm status` ("pKVM is enabled (fastboot=auto misc=auto)" as shipped), `fastboot oem dmesg`.

**The board** (kernel board.rs `Board::Komodo`, told by KOMODO in the device tree's model). komodo stops at the probe its build names (`FERROS_PROBE=<n>`), and a build that names none stops at the first probe it meets: back to the bootloader. Every step past the last one checked on it still assumes husky's cores, memory, charger and rails.

**From RAM, nothing written.** `ferros-mkimg boot <kernel>`, then `ferros-mkimg avb-footer --google-boot <komodo's own boot.img>` (a whole signed partition, as on husky), then `fastboot boot`. The bootloader runs it unlocked, its key not the device's.

**Probe 1, run 2026-12-15:** the bootloader took the image ("Booting OKAY"), left fastboot, and came back to fastboot 53 s after; its log then read "RST_STAT: G#1 - CLUSTER0_NONCPU_WDTRESET" and "Reboot mode: G#FC - Bootloader". That mode word is the one the probe stamps thru EL3 before it fires the watchdogs, so the kernel was entered, read the model from the device tree as komodo, and the EL3 call and the watchdog behave as on husky.
- Not seen: any ferros line in the RAM log. The next Android's /sys/fs/pstore/console-ramoops-0 held only the bootloader's own log, which says "No kernel logs" where the kernel's would be. Why the kernel's `pstore` wrote nothing there is not known (its header check, or the bootloader keeping its log elsewhere). Until that is found, the probes are the only word back.

**Thru the boot to the USB process, run 2026-12-15, all from RAM.** Reached, each by a probe build that came back to fastboot about 54 s after `fastboot boot`: probes 2, 43, 44 and 5 (the end of the kernel's start), then the service's start (the cores launched, the S2MPU fences each answering 1), the first pass of its loop, probe 6 and probe 7. A control that hangs on purpose (`FERROS_TEST_HANG=1`) ended in Android after 129 s, so a return to fastboot is the probe and not a watchdog alone.
- Skipped on komodo to get there, not each measured (they write husky's parts): the repeater's tune, the storage power-up, the charger's start lines, the RTC, the GPU's power-on, the power meters, the domains' gate and the clock policy. No storage means no vault: the boot runs as akita's first ones did, with the USB process from the kernel's own capsule.
- Measured, reset 0: the first fuel gauge read reset the device within a second (the probe before it reached, the one after not; Android back 33 s after `fastboot boot`, the RAM log lost). Husky's I2C bus (hsi2c at G#10CB_0000) is disabled in komodo's device tree; its charger, gauge and port controller (max77779, max77759tcpc) sit on hsi2c at G#108D_0000, its repeater on hsi2c at G#10C9_0000. The kernel's I2C driver refuses every transfer on komodo until those buses are written (hsi2c.rs `up`, `transfer`).
- Measured, hang 1: the firmware slot's read of `super` with no storage link never came back (partfs.rs `firmware_slot`; the watchdog ended it at 72 s). komodo reads neither slot until its storage is up.
- The RAM log: komodo's bootloader hands the zone at G#FD3F_F000 over with no header on most starts from fastboot ("unable to get a real pram. create a dummy pram buffer" in its log), and the kernel's writer leaves a zone without one alone, which is why probe 1 left no line. On komodo the kernel now starts an empty ring (platform.rs `pstore`). A watchdog reset about 72 s after the start keeps the RAM and the next Android shows the lines in /sys/fs/pstore/console-ramoops-0; the quick reset of the gauge read does not.
- The way out of a free run: `FERROS_PROBE=<1000 + n>` runs past every probe and stops petting the watchdogs n seconds after the first pet (board.rs `probe_spent`), so the chip resets into Android with the log. In the pet and not the loop: the first free run, with a return placed in the service loop, stayed up past 8 minutes with no USB and had to be restarted by hand, and the Android after it showed no USB until it was restarted again (not seen since, cause unknown).
- The free run's log (`FERROS_PROBE=1016`): "home: no init in the vault: the usb process from the kernel's capsule", the kernel's link line with "repeater REV_ID error G#1: left alone" and the port controller's four reads all G#8000 (the refused bus), "usb: the link readied for the USB process", and the USB process's "usb: serving". The host saw no device: the repeater is untuned and the port controller unread.
- Measured the same evening, the cause of reset 0: a read of PERIC1's system words (G#10C2_1000 to G#10C2_100C) resets komodo at once, with the RAM lost. The bus's clock words alone read back (CMU_PERIC1, USI9: mux G#10, divider G#7, both gates G#200000), and the same run with the four system words added did not come back. Husky's I2C driver read one of those words before every transfer (hsi2c.rs `up`), which is what the gauge read ran into; on komodo a bus is now judged by its controller's own signs.
- The repeater: hsi2c 9 is left running by komodo's bootloader (CONF G#980110FF, TIMING_FS3 G#3E0000), the chip answers at G#3E with the revision husky's has (G#3), and the boot's tune writes komodo's own table from its device tree (hal hsi2c.rs `KOMODO_REPEATER_TUNE`), all eight read back.
- The port controller: hsi2c 6 (G#108D_0000) is left running too, and the max77759 TCPC at G#25 reads as husky's does: role G#A, CC G#14, power G#D, the USB switch G#9 (closed). The same registers read under Android thru its own driver's bus gave role G#B, CC G#14, power G#D, switch G#9.
- A firmware reset loses komodo's RAM log, so on komodo `platform::reboot` leaves the watchdogs to do it.
- On the cable, 2026-12-16: with the repeater tuned and the port controller on its bus, the host enumerates komodo as ferros (1209:4665, high speed) 13 s after `fastboot boot`; the 16 s runs of the evening before ended as it came up. ferros-bridge opened a session and its diag read was accepted, then went unanswered.
- The service loop stalls: the USB process, 19 s after it started, "usb: no reply from the kernel in 16 s; this driver ends, init's keeper starts another" (no init there, so the device leaves the bus), and the watchdog resets the chip about 76 s after the start whatever time the run was given, so the pets stop near the loop's first pass too. Where it sits is not known. Two lines wait for the next run: a caught stall into the RAM log with the stalled core's crumbs (platform.rs `stall_check`), and every core's crumbs as a timed run's time runs out (board.rs `probe_spent`).
- The dev box's USB controller for komodo's port died during that next run (its log: "xHCI host controller not responding, assume dead"); bound again by hand, the trial scripts are target/komodo/kbuild.sh, ktrial.sh and klog.sh.
- Measured, the stall (2026-12-16, the stall line's first sight): core 0 silent with its interrupts masked between the service loop's crumbs D6 and F4, the UFS lock held from partfs.rs line 23 (`find`). A partition was looked for on a controller with no link, and that command does not come back. `partfs::NO_LINK` (set in main.rs where the bring-up is skipped or fails) now makes `find` answer none.
- With that, the service loop runs on komodo: "allow unlocking: not read: no frp partition", the heartbeat ("up 64 s, commands from the USB process 0"), a 64 s run ending when its pets stop as built, and a 256 s run answering ferros-bridge the whole time: `diag`, `diag procs`, `diag thermal` (every zone at 31 to 34 C, read thru husky's addresses), `diag clock` and `diag sched`, each whole.
- Storage, read only (2026-12-16). Why husky's bring-up is komodo's: its device tree has the same UFS node (G#1320_0000 and its five other ranges), the same VCC regulator pin (gpp0-1, the first bank of pinctrl G#1084_0000), the same reset and clock pins (gph5-1, gph5-0), the same coherence bits (sysreg G#1302_0000 +G#710, mask 3), two lanes at gear 4, board calibration 1; and Google's kernel for it (android-gs-caimito-6.1-android15-qpr2, drivers/ufs) has no calibration of its own: its Kbuild takes zuma/ufs-cal-if.o, and that branch's zuma/ufs-cal.h is byte for byte the one ferros's table came from.
- Its flash holds its Android and no ferros partition, and every write path in the kernel was written for husky's partitions, so the driver refuses every write on komodo, unsent (ferros_hal ufs.rs `READ_ONLY`: a command with data out, a query that writes an attribute or a flag, a queued write). The vault is not looked for there.
- Measured: "power on and the link brought up cold, A#45987 us", then its partition table read from LU 0: persist, klog, misc, frp, efs, efs_backup, modem_userdata, trusty_persist, trusty_userdata, metadata, fips, ufs_internal, the a and b sets (boot, init_boot, vendor_boot, vendor_kernel_boot, dtbo, vbmeta, vbmeta_system, vbmeta_vendor, pvmfw, modem), super, userdata. The service loop ran its 32 s on the cable after it, and Android started from the same flash afterwards.
- A ferros partition (owner, 2026-12-16: "shrink to make space so we can keep Android on for hypervisorness"): userdata cut to 128 GiB and `ferros` made of the rest (LBA A#36004352 to A#62387194, A#26382843 blocks, 100.6 GiB), by tools/pixel-carve.sh's steps run by hand, the four table writes as one script on the device since the cable to it dropped about one large transfer in eight that day. Before it: both boot LUs, LU 3 and the twelve per-unit partitions of LU 0 read out and each matched to the device by hash, and the table before and after, all in the keys folder under komodo. Then `fastboot -w`: its Android starts clean and wants its set-up, USB debugging and root again.
- Writes on komodo land inside that partition and nowhere else: ferros_hal ufs.rs `WRITE_RULE` 1 (nowhere) until the partition is found, then 2 with `WRITE_WINDOW` on it; a query that writes is refused under both. No slot mark there (it is started from RAM).
- Its ira: `diag "ira sources"` read all seven sources alike on eight starts from its bootloader (the reports' digests equal), so by the rule akita's took it has its own context, "ferros.ira.komodo.v0".
- Its first vault: tools/onevault-image `make --blocks 26382843` with this kernel signed by the development seed key, `fastboot flash ferros`. On the device: "one vault: open in A#22 ms on halves of A#13191421 blocks ... active kernel ... unproven", "kvault open ok in 0 ms: in the one vault", the flash log writing (boot 1, 24 entries), `kernel status` answered. Nothing starts that kernel from the vault there yet: komodo has no seed, and ferros is started from RAM.
- The loop needs no hands: `fastboot boot`, the bridge by `FERROS_PORT` (two ferros devices on the host), `ferros-bridge reboot fastboot`.
- Its cores (2026-12-16): eight, 0 to 3 little, 4 to 6 middle, 7 the big one at affinity G#700. board.rs `big()` gives the kernel's core by board (husky and akita 8, komodo 7) and `early_core()` the one under it; x3.rs, smp.rs, keys.rs' set of cores and process.rs' `kernel_mask` take them, and `may_run` takes the kernel's core out of a thread's own cores where it is one of the middle four's bits, so a program's `CORES_WORKERS` means 4 to 6 there and `CORES_BIG` core 7. On the device: "service on the X3" 1.68 s after entry, SMP_UP G#7F (cores 0 to 6 as workers, every CPU_ON answered 0), the run trace with programs on c4 to c6 and the USB process's rows on c7, the vault open after an Android start in between. Its big core runs at the clock the bootloader left, 1163 MHz by `diag x3`'s adds: the top step set on husky is not asked for on komodo, whose table is not read yet. husky reloaded with the same kernel: proven, as before.
- Its home (2026-12-16): `init`, `vault`, `usb`, `display`, `ahau`, `touch` and `gpu` stored in its kernel vault, each built from this tree and signed by the development seed key (`FERROS_DEV_KEY`; a development kernel runs a native capsule whatever key signed it and says which), then a start from RAM. Programs know the board by fact 84 = 3 (`ferros_sys::komodo`).
  - **The panel** is a KM4 (Google's `panel-gs-km4.c`), 1344 by 2992 as husky's HK3 but its own part: two 672 by 34 slices (`ferros_dsc::KOMODO`). The display server takes it as it took akita's AK3B (`kept`): the bootloader's raster checked word by word and kept, only the blend changed ("modeset: 8 to 10 bpc in 24 ms", no word unlike), the panel sent its brightness, its sleep and its wake and none of HK3's scripts, 60 frame starts a second, DECON triggered on every TE. Its brightness law is Google's capability table, not measured. Its cutout, corners, white and tone are husky's until measured on its glass.
  - **The GPU**: Google's kernel for komodo has husky's power sequence and CMU words (cal-if/zuma, the same files), so `gpu_fresh` runs there as on husky: the GPU at its reset, both PLLs locked (G3D 890, G3DL2 900 MHz), the service up on `mali_csffw-r52p0.bin` from komodo's own vendor partition, "GPU compose ready: block A#512 MiB", "the deck's first frame composed on the GPU".
  - **Touch** is a Synaptics S3908 (TouchComm) on husky's SPI port and interrupt line, its reset on gpp1-1 and its rails in Google's order (kernel touch.rs; that pin is husky's left amplifier reset, so the `amp` switch is refused on komodo). payloads/touch syna.rs: "Synaptics S3908GA1B0-15.0 ... TouchComm version A#1, mode G#01", largest x A#13439 and y A#29919 (ten to a pixel, scaled), ten contacts, serving. No finger has been on it yet.
  - **On the glass by the display's own capture**: the attest screen, "This device is unbound. Present an identity to bind it to.", its mark and its keyboard. Nobody has looked at the glass itself yet.
- Seen by the owner the same day: the attest screen on the glass ("Looks great"), and the touch controller under a finger ("touch works too").
- Its WiFi (2026-12-16): a BCM4390 revision 5 (`b1`, chipid G#6005_4390, PCI 14E4:4438) in a USI G6BB V27 module, on husky's PCIe controller, pins and interrupt. Its files are on its own vendor partition (`fw_bcmdhd.bin_4390_b1`, `bcmdhd.cal_USI_G6BB_6327_V27`, the `4390_b1` CLM and transmit cap blobs), read thru the firmware slot, which komodo now takes as husky does (partfs.rs `firmware_slot`). payloads/pcie1 has its set (`SETS`). The firmware downloaded and booted at once and then answered no ioctl; why is in docs/WIFI.md ("The BCM4390"): this firmware wants the ring indices in host memory. With them given, on the device: "ver: wl0: ... version 27.10.1121.57.10", the CLM loaded (country US), `WLC_UP` 0, "no network to join: serving the network page". Not done: a scan seen, a join, an address. bt, nfc, sensors and the modem are not stored on it.
- The deck (2026-12-16, a 12 day run from RAM, `FERROS_PROBE=1049576`): the owner joined the network at the glass and minted a new identity there ("minted."); the log reads "identity unlocked", "identity bound: this device now opens only for it", and a capture of the glass shows the home screen with the clock's circle and the WiFi circle green. So the join, the address and the identity service ran on komodo; none of their own lines were read.
- Its randomness: `diag checklist` reads KOHI_TRNG G#40060001 (healthy, 32780 ones of 65536) and KOHI_JITTER G#3CDE0101 (the level 0 popcount failing, 31164 ones, under the floor of 32000; husky reads 32988), RNDR absent as on husky. The gather passes on the firmware TRNG alone ("a new device secret from KOHI now (A#1 healthy sources)"). Why the jitter is biased there is not measured. Owner, 2026-12-16: "I'm cool with the trng for now, we will add those in."
- Why it kept landing in Android: no seed in its slots, and the runs before this one were timed (2049 s).
- The seed, from RAM (2026-12-16; owner: "Start!"). Husky's seed runs on komodo unchanged: its board values (seed board.rs) are komodo's too, UFS at G#1320_0000, the watchdogs, the RAM log, the two key pins (read with no key pressed: G#154D_0084 = G#03, G#154D_00A4 = G#2D; the chord itself not tried). Built as husky's, signed with the development seed key, given komodo's own AVB footer, started by `fastboot boot`.
- Its first vault could not take a kernel: its only kernel was the early one with no GPU, which can never prove itself, and by the signer rule a vault whose only kernel is unproven takes no install (`ferros-bridge kernel`: "the signer is not the signer of a proven kernel this vault places"). On the owner's word ("Should be able to wipe the device, update whatever, ira should come back and the identity should be intact, no?") the partition was written again by tools/onevault-image with the 12 day kernel (61FC58064DD51D8C), and the seed started it from the vault: "every proof is in; the active kernel 61FC58064DD51D8C marked proven". The store went with the old vault, so the thirteen capsules were stored again.
- The identity came back as he said: the ira is derived from the hardware and the binding is found on the network, so komodo attested to the identity minted on it and refused another (docs/ATTEST-UI.md, "Pairing").
- Not in its slots yet. `diag devinfo` there: "DEVINFO magic DEVI major 3: slot a word G#00001302 (retries 2, flags G#13), slot b word G#00001E02 (retries 2, flags G#1E)". Husky's meanings for the flag bits (b0 unbootable, b1 successful, b2 active, b3 fastboot-ok) do not fit slot a's word, so komodo's record is not understood, and its write rule keeps every write inside the `ferros` partition. Before any slot write: the two words set against the bootloader's own report of each slot (`fastboot getvar`).
- The slot record is husky's after all (2026-12-16, later): the bootloader's own report (`fastboot getvar all`) says slot a unbootable, successful, not active and slot b bootable, successful, active, which is what the two words read by husky's bits; one more bit, set on both, is not understood. The line above was wrong.
- The seed in slot b (owner, 2026-12-16: "seed alone."): the image that ran from RAM, kept with its blake3 in the keys folder under komodo, `fastboot flash boot_b`, no hypervisor. Two starts from the slot, the second a restart asked over the cable: each "entered cold: the bootloader, then the seed, no hv", the vault's kernel 61FC58064DD51D8C proven before. Slot a is untouched and marked unbootable, why not known, so slot b is the one way in; Android's own boot image for slot b is in the keys folder and goes back on from fastboot.
- Its battery (2026-12-16, night): the gauge is the MAX77779's on hsi2c 6, the MAX77759's target and units with six words at other numbers (kernel hsi2c.rs `gauge`). Read on the device: "soc 96% temp 27.51 C vcell 4377 mV current 4 mA". The charger is left as the bootloader set it: its words are at other numbers than husky's and none is written.
- A kernel install over the cable ended the kernel twice there ("memory allocation of 7058880 bytes failed"): komodo's fixed heap regions are 18 MiB and the install holds the image twice. The install now grows the heap's window first (service.rs, kheap.rs `room`); the kernel with that fix was started from RAM, installed itself and was proven (DB6D8D4B1A691866).
- Its Bluetooth (2026-12-16, night): the BCM4390's Bluetooth core on husky's UART and power lines (the kernel's switch unchanged; HOST_WAKE is on gpa5-6 there and ferros does not read it). Its vendor partition has five patch files; with husky's name (BCM.hcd) the chip took the patch, launched it and answered nothing after, at either rate, for 8 s. Its own HAL's firmware_config.json names BCM_200.hcd (payloads/bt `FIRMWARE_KOMODO`), and with it: "patch: 5389 records in 2160 ms", "up: BCM4390B1 P24 G6BB_V27_KM4", serving. Not tried: a scan, a link, the beacon.
- The slot ran out of tries (2026-12-16, night). komodo's bootloader takes a try from the booted slot at every start until the slot is marked successful, and flashing boot_b had cleared the mark: the sixth start after the flash stopped in fastboot ("AB Decision: force ABL into fastboot", slot b's word G#1C00). komodo now marks its slot as husky does (main.rs; slot.rs takes its one more flag bit, G#10, as known and keeps it), and its write rule lets the slot record's one block be written beside the ferros partition (ferros_hal ufs `WRITE_BLOCK`: LU 3, block 6). Started from RAM the kernel marked slot b (G#1C01 to G#1E01), `diag slot word b 2 1E` put its tries back, and two bootloader starts and two of the kernel's own restarts later the word still reads G#1E02 in ferros and in `fastboot getvar`.
- `ferros-bridge reboot` on komodo is the kernel's own restart from its kept copy, with no bootloader and no seed (fact 31 = 7), as on husky; init does not start the sensors after one. A start thru the bootloader is `reboot fastboot`, then `fastboot reboot`.
- Its big core's clock: 3.105 GHz, the top of its cluster in Google's device tree, asked at the X3's hand-over as husky's 2.91 GHz is (x3.rs). `diag dvfs`: 3111 MHz measured against the bootloader's 1163. The clock policy is still off there: its little cluster's floor is 820 MHz, above what husky's rest and dark steps ask.
- Its sensors (2026-12-16, night): the AoC firmware (the same build as husky's, 29076032 bytes) and its registry scripts from its own vendor image and persist backup stored in its vault (tools/husky-aoc-fw.sh; five board scripts, two appended, seven calibrations), the board id its device tree gives (kernel aoc.rs, G#40802). On a start thru the bootloader: "AoC online after A#662 ms", "registry: board CDT G#86100 MLB A#0", "14 scripts loaded", 44 sensors listed, gravity (-0.199, 8.820, 4.291) m/s2 lying on the bench. Its light and proximity sensor is a TMD3733 where husky's is a TMD3719; it stays with the AoC's own driver there and is found by its own name (payloads/sensors main.rs): "first prox sample", "first light sample", proximity distance 5.0 with nothing over it. It lists no raw light sensor, so that block stays empty.
- The replacement unit (2026-12-30; the first went back 2026-12-27; owner: "seed it however you want", "Go!"). Stock CP1A.260505.005, unlocked that day, slot a the active one and slot b the unbootable one, the mirror of the first unit. The same steps in one sitting, each as written above: Magisk in `init_boot_a` (the image kept from the first unit, the same build), the factory partitions read out (732 MB), today's kernel (`FERROS_PROBE=1049576`) from RAM with nothing written (on the cable 19 s after `fastboot boot`, all seven ira sources read), tools/pixel-carve.sh `komodo 128` (the same `ferros` partition, A#26382843 blocks), a vault from tools/onevault-image with that kernel signed by the development seed key, the seed of 2026-12-16 from RAM, sixteen home capsules stored, a second start thru the seed ("this kernel (529E1B822E93EC3B) is the active one, proven"), then that seed in `boot_a`. A cold start from the slot: "entered cold: the bootloader, then the seed, no hv", on the cable 29 s after `fastboot reboot`, slot a's word G#1E02 before and after. Up as on the first unit: the panel, the GPU, touch, the attest screen, WiFi (no network named yet), Bluetooth's chip. Not stored, so not started: `modem`, `nfc`. The sensors process ended ("the AoC did not come online in 16 s"), not looked into. Android's own `boot.img` for slot a is the factory one in the device data folder. A Hologram eSIM profile downloaded that afternoon under Android was still on the chip after the unlock's wipe; whether it is there after `fastboot -w` was not read.
- The replacement's sensors and icons (2026-12-30, night). The sensors process ended at every start ("the AoC did not come online in 16 s") because nothing of the AoC was in the new vault. Stored as on the first unit: the AoC firmware from komodo's own vendor image (29076032 bytes, fourteen pieces `aoc.fw.0` on), the five board scripts and two appended ones from that image in the first unit's order (komodo_proto, komodo_common, komodo_dvt, komodo_evt_1_0, komodo_evt_1_1, append/motion_state, append/power), and this unit's own seven factory calibrations, read out of its persist backup (an F2FS image, each file's text found whole at its inode; no mount). A cold start after: "AoC online after A#5008 ms of waiting", "14 scripts loaded", 44 sensors, gravity subscribed, the first spectral light sample. The files are on Harbor under firmware/komodo-aoc-replacement, not in the repo. The icon decoder (std/icondec, stored as `icons`) was missing too, so every kist's circle was grey: the home there was stored from a list written by hand, where tools/production-capsules.sh has the set. Left out on purpose: `modem` and `nfc` (husky's parts), and `gps`, `audio`, `camera`, `torch`, which wait on parts not up on komodo.
- Next: slot a; the jitter source; komodo's clock table for its three clusters (the clock policy is still off there, and the handle proof takes 8.5 s on a big core at 1163 MHz); the path's repeater check asking the right bus.

