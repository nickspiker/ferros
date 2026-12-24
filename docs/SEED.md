# SEED — ferros Trust Anchor
**Version:** Zil (0)
**Author:** Nick Spiker
**Principle:** Verify everything. Trust nothing. Be tiny.
**Glossary:** the TOKEN vocabulary (*mana*, *ihi*, *whakaira*, *ira*, *wairua*, the chip states) is defined in [GLOSSARY.md](GLOSSARY.md).
**Revised 2026-12-10** (owner: "do the rewrite to match"; and "the priority is the seed. Open questions for me so we can get that built. Everything rests on that."): the seed lives in the two boot slots and nowhere else, the kernel lives in the vault, the code budget is dropped, the seed makes one small write. The seed as specified here has never run on a device (docs/ONE-VAULT.md has the plan and what is still open).

---

## Purpose

The seed is the first code that runs after the bootloader hands off control. Its sole job is to establish the trust chain: verify its own integrity, find the kernel in the vault, verify the kernel's integrity, and jump. Nothing else.

The seed is the one fixed-size thing on storage (owner, 2026-11-23: "There's ONE fixed size element, the seed. the rest is all field. ALL OF IT"). It runs on every boot and on every restart.

The seed is the smallest possible trust anchor. It contains one driver, the UFS link's cold bring-up, because the bootloader leaves the flash powered off. It has no allocator, no keys, no display beyond error output, no USB, no power management. It never returns. How long it runs with the link brought up cold is not measured.

---

## Execution Flow

```
The bootloader loads the seed from the boot slot it chose
  ↓
0. Compute BLAKE3 of own binary
   - Hash from byte 0 to signature offset (known constant)
   - Signature lives at a fixed offset near or at end of binary
   ↓
1. Verify Ed25519 signature against embedded public key
   - Public key: 32 bytes, baked into .rodata
   - Signature: 64 bytes at known offset
   - If mismatch → display "SEED INTEGRITY FAILURE", halt
   ↓
2. Bring the UFS link up, cold
   - The bootloader leaves the flash powered off
   - Power, clocks, link, the device ready for READ
   ↓
3. Read the root ring
   - At the start of each half of the ferros partition
   - Its size is a board value the seed is built with
   - Binary search for the newest valid root entry (RING.md)
   - The entry names the spine's residence: `at`, and `was`
   ↓
4. Read the spine
   - Binary search the residence at `at` for the newest valid entry
   - Nothing valid there → the residence at `was`
   - The ring's size is the exponent in the root entry
   ↓
5. Read the kernel
   - The spine entry names the kernels: hash, signature, block runs
   - No index is walked: the runs are the kernel's blocks
   - Load the active kernel into staging DRAM
   ↓
6. Compute BLAKE3 of kernel binary, verify Ed25519 signature
   - Hash and signature from the spine entry
   - Same public key as seed self-verification
   - If mismatch → read the same blocks from the other half
   - If that also fails → display "KERNEL INTEGRITY FAILURE", halt
   ↓
7. An unproven kernel is tried once
   - Not named by the root ring's try-once mark → append the mark,
     a root entry naming this kernel as tried (the seed's one
     write), go on
   - Named by the mark and never proven →
     do not try it again: start the kernel before (from step 5)
   ↓
8. Jump to kernel entry point
   - Branch to staging address
   - Kernel takes over, never returns to seed
```

---

## Storage Layout

```
Boot slots (the device's own A/B):
  slot a:   Seed copy          (seed binary + signature)
  slot b:   Seed copy          (seed binary + signature)

The ferros partition (RING.md "Partition Layout"):
  half 0:   root ring copy 0, then the tract
  half 1:   root ring copy 1, then the tract
  In the tract, on both halves: the spine's residence, the active
  kernel, the kernel before
```

Two seed copies: the two boot slots. There are no seed copies in the ferros partition.
The two are independent copies, not the vault's mirror: the bootloader verifies the slot it boots.
Not yet measured: whether the bootloader falls back to the other slot when a slot marked good fails verification. (BOOT.md has the measured fallback from a slot that hangs before it is marked.)

Two kernels, each on both halves: the active one and the one before.
A kernel is an ordinary extent in the tract. The reap moves it; the spine entry always names where it is now.

Each seed copy is a contiguous block:
```
[seed binary: N bytes, 4KB-aligned]
[VSF signature document: see below]
[padding to 4KB alignment]
```

The kernel's hash and signature are in the spine entry (RING.md "Spine Entry Format").

---

## Signature Format

The seed's signature block is a minimal VSF document. All lengths are EWE-encoded. Type tags are standard VSF single-byte codes:

```
VSF document (flat, no sections):
  VsfType::hp(binary_hash)        ← 'h' 'p' [EWE len] [32 bytes BLAKE3]
  VsfType::ge(signature)          ← 'g' 'e' [EWE len] [64 bytes Ed25519 sig of hp]
  VsfType::ke(public_key)         ← 'k' 'e' [EWE len] [32 bytes Ed25519 pubkey]
  VsfType::u(binary_size)         ← 'u' [EWE encoded size]
```

The seed parses this with minimal logic — scan for 2-byte type tag, read EWE length, extract fixed-size payload. The type tags and EWE encoding ensure forward compatibility (new fields can be appended without breaking old seeds) while keeping the parser under 50 lines.

The seed's .rodata also contains the public key (for self-verification). The ke field in the signature document is for auditability — anyone can inspect the on-disk signature and see which key signed it.

The root entry and the spine entry are VSF documents too (RING.md), and the seed reads the fields it needs from each: `at`, `was` and `ring` from the root entry; the kernels' hashes, signatures and runs from the spine entry.

---

## Public Key Management

```
Developer key:
  Developer holds Ed25519 private key
  Public key embedded in seed .rodata at build time
  ferros-mkimg signs kernel binary during build
  ferros-mkimg signs seed binary during build

Owner override:
  Owner audits source, builds from source
  Reproducible build: BLAKE3 of binary matches developer-signed version
  Owner can generate own Ed25519 keypair
  Re-flash seed with owner's pubkey embedded
  Re-sign kernel with owner's private key
  Chain: owner → seed → kernel (full sovereignty)

Key rotation:
  New key → new seed flash (rare)
  New seed signs new kernel
  Old seed copies become invalid (signature check fails)
  Old kernel copies become invalid (wrong pubkey)
  The new kernel is a vault write, kept beside the kernel before
  The new seed goes to the boot slots one at a time:
    0. Write new seed to one slot
    1. Verify that slot
    2. Write new seed to the other slot
    3. Verify it
  Never both slots dirty at once.
```

Which kernel a slot's seed starts while the two slots hold seeds of different keys is not designed (ONE-VAULT.md, "Open, the owner's").

---

## Updates And Restarts

```
Kernel update:   a vault write. The new kernel is an extent in the
                 tract, named by the next spine entry, tried once.
                 The boot slots are not touched.

Seed update:     the only thing that touches the boot slots.
                 One slot written and verified, then the other.

Restart:         a jump to the seed. The seed verifies the kernel
                 from the vault every time, exactly as at a cold boot.
```

---

## Failure Modes

```
Seed slot corrupt:
  The bootloader tries the other slot (its A/B mechanism)
  Not measured for a slot marked good that fails verification
  If both corrupt → fastboot recovery

Root ring copy unreadable:
  The seed reads the copy in the other half
  Both lost → display error, halt
  The recovery scan (RING.md "The root ring") finds the spine again;
  it is a tool's or the kernel's, never the seed's

Kernel corrupt on one half:
  Seed reads the same blocks from the other half
  Both halves corrupt → display error, halt
  User can re-flash via fastboot

A kernel that never proves itself:
  Tried once (the try-once mark is written before the jump)
  Not tried again: the seed starts the kernel before

Signature mismatch (tampering):
  Display "KERNEL NOT SIGNED BY EXPECTED KEY"
  Display pubkey fingerprint for user verification
  Halt — do not boot unsigned code
  User can override by re-flashing seed with new pubkey

Power loss during a seed update:
  One slot is written and verified before the other is touched:
  at least one valid copy always exists
  Worst case: one slot old seed, one slot new seed
```

---

## Reproducible Build Verification

```
Rust compiler is deterministic for a given:
  - Source tree hash
  - Compiler version
  - Target triple
  - Cargo.lock

Anyone can verify:
  1. Clone ferros repo at tagged commit
  2. Build with documented toolchain
  3. Compute BLAKE3 of output binary
  4. Compare with BLAKE3 in developer's signature
  5. Match → binary IS the source, provably
  6. Mismatch → binary was modified after build

This eliminates supply chain trust:
  You don't trust the developer
  You trust the source you audited
  The hash proves the binary matches that source
  The signature proves the developer built from that source
```

---

## What the Seed Does NOT Do

```
- No memory allocation (static buffers only)
- No keys (the kernel is code, not a secret; it is signed, not sealed)
- No writes, but one: the try-once mark, a root ring entry
- No index walk (root ring, spine, kernel runs; never the HAMT)
- No recovery scan (a tool's or the kernel's)
- No USB (no host communication needed)
- No display beyond error messages (uses ABL's splash FB)
- No power management (the UFS link's cold bring-up aside)
- No interrupt handling (linear execution)
- No SPMI/PMIC access, no clock configuration, beyond what the
  UFS link's cold bring-up needs
- No SD card init (only UFS, which the seed brings up cold)
- No capability system (that's the kernel's job)
- No ring memory (that's the kernel's job)
- No DTB parsing (kernel does this)
```

The seed is NOT a bootloader. It is a signature verification stub that happens to load a binary. The kernel is the bootloader — it scans the vault root, loads state, and starts the system.

---

## What The Seed Is Held To

The code budget (under 512 lines of Rust, under 16KB) is dropped (owner, 2026-12-10): the seed must bring the UFS link up cold, since the bootloader leaves the flash powered off, and that does not fit.

The seed is held instead to three things:

```
Reads only      one exception: the try-once mark (Execution Flow, step 7)
No allocator    no_std, no_alloc, static buffers
No keys         nothing sealed is read, nothing is decrypted

Dependencies:
  - BLAKE3 (no_std)
  - Ed25519 (no_std)
  - UFS: cold bring-up, READ, and the one write
  - Framebuffer write (error messages only)
```

The try-once mark is a root ring entry naming the kernel tried, written by the ring's own append (RING.md "Root entry format"; ONE-VAULT.md "The try-once mark, as built").

---

## Android Integration

```
The bootloader (ABL):
  Loads boot.img from boot_a or boot_b partition
  ABL verifies boot.img via AVB / vbmeta
  Unlocked: ABL displays orange "unlocked" nag screen (10s)
  ABL jumps to the image's entry point
  ABL leaves the UFS flash powered off

Production:
  The boot image is the seed, signed with the owner's AVB key
  Nothing else is in the slot: no hv, no kernel, no Linux Image
  A locked bootloader verifies it against that key on every boot

Development:
  The hv is a development thing; production has none
  The slot's image carries the hv, and on ferros's path the hv
  jumps to the seed

Seed:
  Runs in EL1 (same as normal kernel)
  ABL left DRAM configured, caches off
  ABL left splash framebuffer at G#E1000000
  The seed brings the UFS link up itself
```

---

## As built

Built 2026-12-10. **Every step below ran on husky the same day** ("Measured on husky" below): the seed, started from fastboot, read a signed kernel out of a vault on the ferros partition and started it, and that kernel came up whole (its own vault open, the kists running).
That run was with the MMU off. The seed's own map, the try-once mark's write and the labelled signatures, built after it the same day, ran on husky that afternoon ("Measured on husky, with the map on" below).

### What runs

```
seed/src/main.rs       the entry stub, the self-check, the order of the boot, the jump
seed/src/cold.rs       the flash, cold: the S2MPU fence, the DMA register, VCC, the link, the GPT
seed/src/map.rs        the seed's own identity map, the caches on, and all of it put back at the jump
seed/src/log.rs        lines into the pstore ring, the stage word, the entry words
seed/src/kill.rs       the kill chord, read where the seed waits
seed/src/board.rs      every board value, one file
crates/seedcore        the reader: root ring, spine, kernels, furrows (no allocator, host-tested)
crates/hal ufs.rs      the UFS driver the kernel's cold path uses, linked without its allocator features
tools/onevault-image   the first vault for the seed to read, as an image for fastboot (a host tool, below)
```

0. The bootloader loads the image at G#8008_0000, where the kernel is linked to run. The stub copies the seed to its own link address, G#8408_0000, with the MMU off, so the kernel can be read straight into the load address. Rust then turns the seed's own map on (below) and everything up to the jump runs under it.
1. The self-check: BLAKE3 of the copied image with the signature's 64 bytes taken as zero, Ed25519 under the built-in key over the labelled message for that hash ("What is signed" below). What `ferros-mkimg seed` signs.
2. The flash, cold, by the kernel's cold steps (kernel/src/cold_ufs.rs): the S2MPU fence for the UFS pages, the non-coherent DMA bits, VCC on, `full_init`, block 0, the GPT entry named `ferros` on LU 0. The two halves are that partition's length halved, rounded down.
3. The reader (crates/seedcore `boot`): the root ring at block 0 of a half, the spine at `at` from slot `since`, else at `was` from slot 0, the kernels of the newest spine entry, the choice, the furrows into the load address. Then, for an unproven kernel the root ring's mark does not name, the try-once mark is written ("The try-once mark" below).
4. The jump: everything the seed wrote thru the data cache written to DRAM and dropped, the MMU and the caches off, the translation registers and SCTLR as found, the TLB and the instruction cache invalidated, then `br` G#8008_0000 with the device tree in x0.

The kernel's signature is checked before a block of it is read: Ed25519 over the labelled message for the kernel's BLAKE3 hash ("What is signed" below), the hash the spine entry carries. The bytes are then read, counted against the size, and hashed against that hash. A kernel is the flat image linked at G#8008_0000, the bytes `ferros-mkimg sign-kernel` hashes.

Every block is read from half 0, and from half 1 only where half 0's copy does not read or does not seal.

### Size

```
ELF                          284,024 bytes
.text                         69,852 bytes
.rodata                       12,864 bytes (4,096 of them the erased page the mark compares against)
copied by the stub           131,072 bytes (to the start of .bss)
flat image, .bss included    409,680 bytes
.bss                         278,608 bytes: the fence table 128 KiB, the UFS buffers 38 KiB, the map's eight tables 32 KiB (in the room the fence table's alignment left), two scratch blocks
boot image (LZ4, unsigned)    61,440 bytes
stack                             64 KiB, above one guard page the map leaves unmapped
```

It links blake3 (pure), ed25519-compact, ferros_seedcore, ferros_hal (and thru it ferros_glass, tatau, ferros_layout). No allocator: the binary has no global allocator and the `alloc` crate is not in its graph.

### What it reports

A stage word at G#FD60_0878, and lines in the pstore ring (G#FD3F_F000), both read after a warm reset (tools/husky-pstore.sh). No panel output: the "display" lines above are not built.

```
G#5EED_00E0   the first instruction ran
G#5EED_00E1   the copy is done, running at the link address
G#5EED_0001   Rust entered
G#5EED_0011   the seed's map is on, MMU and caches (or was not made: the first line says which)
G#5EED_0002   the self-check passed
G#5EED_0021   the flash: the S2MPU fence is next
G#5EED_0022   the fence is set
G#5EED_0023   the device's power is on, the link's startup is next
G#5EED_0027   the same, in place of G#23: the device's power was found on, cut for 1/64 s, then put on again ("The flash found powered" below)
G#5EED_0024   `full_init` returned
G#5EED_0025   block 0 reads
G#5EED_0026   the partition table names the ferros partition
G#5EED_0003   the flash answers and the ferros partition is found
G#5EED_0004   a kernel is in the load address, verified
G#5EED_0005   the jump is next: the caches are about to be written out and turned off
G#5EED_0006   the MMU and the caches are off and the registers are as found; the next instruction is the branch to the kernel
G#5EED_00F1   SEED INTEGRITY FAILURE
G#5EED_00F2   STORAGE FAILURE (the line names the step)
G#5EED_00F3   NO KERNEL TO START (the line names the reason)
G#5EED_00FF   a panic
G#5EED_DEAD   a vector was taken: the syndrome at G#FD60_0868, the address at G#FD60_0870
```

An SError the seed takes itself is no stage: its syndrome is kept at G#FD60_0860, G#5EED_A000 above it.

A halt word the hv's gate has acted on has bit A#32 set, so it reads G#1_5EED_00F1 to G#1_5EED_00FF or G#1_5EED_DEAD ("Packed in the hv's gate" below): the gate found it at the boot after the halt and went to fastboot.

The time of every stage is kept too: A#12 words from G#FD60_0800, in the order passed, the stage number in the top byte and the counter (CNTPCT, 24.576 MHz on husky) below it. A boot that starts a kernel passes exactly A#12 (1, G#11, 2, G#21 to G#26, 3, 4, 5), so the words are full: stage 6 is the stage word alone, with no time, and another timed stage needs a word found for it first.

The seed's sixteen words are one block, G#FD60_0800 to G#FD60_0880 (seed/src/board.rs `REPORT_BLOCK`: the times, the SError word, the two crash words, the stage word), which nothing else in the tree writes, but for the gate's one bit in the stage word; board.rs lists the whole page's users. Until 2026-12-10 they were at G#FD60_0F58 to G#FD60_0FD8, which the hv writes too: the stage word was the hv's stage trail (hv/src/main.rs `STAGE_TRAIL`), the crash words the hv's own trap words, and the times and the SError word lay in the hv's suspend trail (`SUSP`, sixteen words from G#FD60_0F40). The measurements below were read at the old addresses. The move has not run on a device.

### The kill chord and the entry words

Built 2026-12-12, **built, not run on a device**, after the first jump from Android into the seed stopped with the screen held about 45 s and the kill chord dead (HV.md "The jump into the seed" has what the hv's part of that was and the reads to make).

- **The SIMD registers.** The seed's Rust uses them from its first function on (the build target has them; about 1,580 such instructions). The stub now clears CPTR_EL2.TFP at EL2 in the regime without VHE before Rust runs, and keeps the value it found. Until now the seed took it on trust from whoever entered it: the bootloader and a kernel's restart leave it clear, and the hv's own core, which the jump from Android enters on, had a value nothing in ferros wrote.
- **The kill chord** (seed/src/kill.rs). Volume up + volume down is PSCI SYSTEM_OFF while the seed runs. The seed takes no interrupts, so the two pins (gpa4 pin 1, gpa6 pin 2, the always-on bank, read only) are read where it waits: once a block read or written, in the rail's settle waits, between the steps of the flash's bring-up, in every halt, and in the crash vector's loop. A halt was a `wfe` that nothing woke; it is now that read until the watchdog resets.
  - One condition: both pins reading pressed count only once they have been read in another state since the seed started. The bootloader hands the pins over reading pressed until something makes them pulled-up inputs (the hv's first build fired on it, 2026-10-17), and a seed started with them so would cut the power at every boot. A key held from before does not block the chord: power + volume up is still down as the jump enters the seed, and the chord counts when volume down joins.
  - The pins are not set up by the seed. Every way into it today has made them readable: the hv's gate arms them, a kernel and Android run them as interrupt pins. A seed started by the bootloader with no hv before it would read them pressed and never count the chord: the pins' setup is owed with that path.
  - Not covered: a wait inside the UFS driver (a command never answered is given up after 4 s) and a register access that never returns. The watchdog ends those. Covering them takes the keys as interrupts, as the kernel's killswitch has them (the two lines routed to this core, the interface up, a vector that reads the pins), which is the GIC brought up from whatever state another system left: not built, the owner's to ask for.
  - An SError left waiting is taken before the firmware call, as before any other (`take_serror`).
- **What bounds a seed that hangs.** The seed arms and feeds no watchdog. After the hv's jump and after a kernel's restart the cluster watchdogs run a count of 2^12 ticks, 5.46 s, armed by the one that entered it; after the bootloader the bootloader's own, about 100 s ("Measured on husky"). The entry words below say what the seed found them at.
- **The entry words,** sixteen u64 from G#FD60_0880, after the stage word, in the same page (board.rs `ENTRY`; log.rs `entry`, `word`), each written anew by every run:

```
0    the counter (CNTPCT) at the seed's first instruction
1    MPIDR_EL1: the core it runs on (G#..0300 is the hv's core, after a jump from Android)
2    SCTLR_EL2 as found            3    HCR_EL2 as found
4    CPTR_EL2 as found, before TFP (bit A#10) was cleared
5    DAIF as the stub left it, PAN (bit A#22) and the level (bits 3:2) as found
6    cluster 0's watchdog as found: WTCON low, WTCNT high      7    cluster 1's
8    gpp0 as found: CON low, DAT high (DAT bit 1 is the flash's rail)
9    full_init: its steps low, its failed step high
10   full_init: its NOP status low, its link startup tries high
11   commands the driver gave up waiting for, written at a halt and before the jump to a kernel
12 to 15   not used
```

  `ferros-bridge read FD600800 100` reads the stage times, the stage word and these in one go. Nothing in the tree reads them: the kernel still takes the first sixteen words alone.
- **The seed's size:** the bytes the stub copies and the signature covers are 131,072 as before; the text grew by 476 bytes to 69,852, the read-only data by 128 to 12,864, .bss by 16.

### The flash found powered

Built 2026-12-11, **built, not run on a device**. seed/src/cold.rs `bring_up`.

The bootloader leaves the UFS device's VCC off (gpp0 DAT bit 1 clear), and a boot from it is as it was: the rail on, 1/256 s, `full_init`, stage G#23.
Where the seed finds the rail on, something before it powered the device and its link may be live: a kernel that restarts by a jump to the seed, or an hv's jump. Nothing of that link is adopted. The rail is driven low for 1/64 s, then the same cold power-on runs, and the stage is G#27 in place of G#23, with the line "the device's VCC was found on ... cut for 1/64 s".
The rule and the time are the kernel's, measured (kernel/src/cold_ufs.rs `bring_up`): `full_init` on a live link with no cut came up, served the first reads and lost a command minutes later, every time (2026-10-23); with VCC off for 1/64 s first it brought the disk up on every jump from Android (2026-11-03, 2026-11-04).
What it does not do is the kernel's other path, the adoption of a link found up on a reload: the seed never adopts.
The other way round is built, not run on a device (2026-12-11): the kernel the seed starts adopts the seed's link, with no cut and no reset, after reading that it is as the seed leaves it (kernel/src/cold_ufs.rs `adopt_seed`; ONE-VAULT.md "The kernel adopts the seed's UFS link, as built", which also has what the seed adopting the kernel's link at a restart would take, a choice for the owner).

### What the seed leaves of the flash at its jump

Read from the code (seed/src/cold.rs `bring_up`, crates/hal/src/ufs.rs `full_init`), **not read on a device**; the kernel's adoption reads each word and says what it found.

- The device's VCC on (gpp0-1 an output, high).
- The host controller enabled and not reset since `full_init`; HCS with the device present, both lists ready, UIC ready.
- The link in HS-G4, series B, FAST mode both ways, unless `full_init`'s power mode change failed: then PWM-G1, which the seed takes as up. Never in hibernate: the seed has no idle path.
- Both request lists based in the seed's own `.bss.dma.ufs` and running, nothing in either doorbell: every command the seed sends is waited for, the try-once write and its SYNCHRONIZE CACHE among them.
- IE G#470 as `full_init` writes it; no interrupt line unmasked. IS as the last command left it.
- The device: fDeviceInit done, LU 0's power-on UNIT ATTENTION taken, the other LUs' not; fPowerOnWPEn not set; no descriptor read.
- The HSI2 S2MPU on, VID 0 admitted to the seed's UFS pages alone; the UFS DMA non-coherent.
- The kernel must not go on with the lists where they are: those pages are outside the kernel's fence and are memory the kernel gives out. It moves both lists to its own, the link kept.
A boot that passes G#27 passes it in G#23's place, so the stage times stay A#12 words.

### Packed in the hv's gate

Built 2026-12-11 (owner: "Just making sure we got the seed built and that's the only thing that's wrapped in the bootloader key", and "We need to get the full boot legit as specified in the engineering docs"). **Built, and in both of the Pro's slots since 2026-12-11 (ONE-VAULT.md "Run on husky, 2026-12-11").** ONE-VAULT.md decisions 2, 5 and 9: on this development device the boot slots hold the hv's gate with the Linux Image Android needs and the seed, the same image in both; the kernel is in the vault.

- **`ferros-mkimg seed <seed.elf> --key <key> --flat -o seed.bin`** writes the signed seed as the gate packs it, in place of a boot image: its bytes from the first to `__bss_start` (131,072 today), the range the signature covers and nothing after it. The image is held to the seed's own self-check on the host before it is written (`seed_self_check`, the same verifier), with or without `--flat`.
- **`tools/husky-hv.sh` packs the seed by default** (`ferros-mkimg gate --ferros seed.bin`, into target/hv/boot_a_hv.img), signed with the key at `FERROS_SEED_KEY`. `--unsigned-seed` packs a development seed with no key (target/hv/unsigned_seed_hv.img) and `--rescue` packs a kernel as every gate did before (target/hv/rescue_hv.img, a RAM kernel that opens the same vault): neither is ever written to a slot.
- **The gate needs no change to start it** (hv/src/gate.rs `start_ferros`): it copies the packed bytes to G#8008_0000 and enters them at EL2 with the bootloader's device tree in x0, which is how the bootloader enters a boot image. Before the gate the hv has changed no EL2 register (it copies itself, zeroes its .bss, arms two key pins and writes its own report words), so the seed finds the MMU off and HCR_EL2 as the bootloader left them, the state its map is built for. The seed's stub copies itself from there to G#8408_0000 as it does after the bootloader.
- **Where things lie:** the blob is loaded from G#8008_0000 and ends at G#8262_1000 with today's Image (the seed packed at G#8260_1000); the seed's own place, G#8408_0000 up to its stack's top at G#840F_6000, is past it and below the ramdisks at G#8600_0000. A kernel read into the room at G#8008_0000 writes over the blob, the hv's first copy and the Linux Image included, as the gate's own copy of a kernel always did: the hv runs from its reservation by then, and Android is only ever started by a reset, which loads the blob again.
- **The gate's mark** ("GATEFORR" and how it was answered, in the hv's own page) is still set before the jump, and the seed leaves it alone, so the kernel the seed starts reads it as a kernel the gate started did.
- **The watchdog:** the gate's path to ferros writes neither cluster watchdog (only the development chooser screen feeds them), so the seed runs on the bootloader's own arm, about 60 s (BOOT.md "Tensor G3 ABL facts"; the reset came about 100 s after the seed's start when it halted, above). The seed takes 0.88 s. A cold boot thru the gate into the seed is inside that window with nothing petted.
- **A restart by a jump to the seed is given its own window** (built 2026-12-11 and run on the Pro, 530728 us measured against the 5.46 s; ONE-VAULT.md "A restart is a jump to the seed, as built"). The kernel's window is 1 s (kernel/src/platform.rs `WDT_COUNT`) and the seed alone takes 0.88 s, so the kernel writes 2^12 ticks, 5.46 s, to both watchdogs' counters once before its hand-over stub (`SEED_WDT_COUNT`: 1.30 s from that feed to the new kernel's first, 2.12 s where the seed falls back to the kernel before), and the hv's jump from Android arms the same count. The seed still feeds nothing and the watchdog stays armed.
- **The hv keeps the packed image for a restart on every build** (hv/src/main.rs `hvcore::keep`; since 2026-12-11, where it was `FERROS_HV_CORE=1` builds alone). What it keeps is the seed (131,072 bytes, far under the 12 MiB it has room for), and both users of the kept image enter the seed: the kernel's restart (kernel/src/restart.rs `hv`, `asked`) and, on a `FERROS_HV_CORE` build, the hv's jump from Android. Both enter it with the flash powered and the link live, which is what "The flash found powered" above is for.
- **The stage word has two bits that are the gate's** (seed/src/board.rs `REPORT_BLOCK`): bit A#32, a halt word acted on, and bit A#33, set as the gate starts the packed image and cleared by the seed's first write. The kernel reads the block at its entry and takes the hv's kept image for a seed only where the word reads G#5EED_0006 whole (kernel/src/platform.rs `seed_started`); it says the seed's stages and their times in the flash log's "boot:" line and in `diag boot`.

**A seed that halts sends the next boot to fastboot** (hv/src/gate.rs `seed_halted`, `unless_seed_halted`). A halt leaves its word (G#5EED_00F1, F2, F3, FF, or G#5EED_DEAD) and waits for the watchdog; the reset starts the same slot, and the gate, before it would start the packed image, finds the word, sets bit A#32 in it and goes to the bootloader's fastboot (the path `no_ferros` takes), where the panel says fastboot and a host can act. Once: the boot after that starts the seed again, and a word for Android or recovery is honoured first as on any boot. The halt's code stays readable under the bit. The seed's lines do not survive (the bootloader starts the pstore ring anew), so the word and the stage times are what a halt leaves.
- A seed that stops without a halt word (a hang at some stage, ended by the watchdog) is started again at the next boot as before: only the halt words are acted on. Whether an unfinished stage should count is the owner's.
- From the halt to fastboot the panel shows the bootloader's own picture and nothing else, for as long as the bootloader's watchdog takes (about 100 s measured from a halt) and the reset after it.

**`tools/husky-cold.sh`** (script only, not run):
- refuses `FERROS_ONE_SLOT` and `FERROS_BOTH_AT_ONCE`: every deploy writes the booting slot, boots it, and writes the other only once ferros has come up from it;
- refuses to write `rescue_*`, `unsigned_*` and `ram_*` images to a slot;
- asks the running ferros before its first write (`ferros-bridge kernel status`) and goes on only when the answer says "active kernel <hash> of A#<n> bytes, proven" and not "DEGRADED"; no answer, another answer, or a bridge without the verb refuses. A gate kept from before the seed (`boot_*` in the kept images) carries its own kernel and goes back on unasked: it is the way back.
- `--boot <image>` signs an image as a slot's would be and starts it from RAM with `fastboot boot`, writing nothing: the first trial of a seed's gate, and the only way a rescue gate runs.
- its freshness check holds the packed seed newer than the seed's build, and the gate newer than the packed seed; a seed's gate is kept as `seed_*`.

### Measured on husky, 2026-12-10

The seed was started from fastboot (`fastboot boot`), on the unlocked Pro, with pKVM disabled, and read after the watchdog's reset from the development gate (`ferros-bridge read G#FD600F60 80`).

- **`fastboot boot` takes a whole signed partition image and nothing less.** The bare boot image (`ferros-mkimg boot` or `seed`, with or without `--pad 16`) answers "Booting OKAY" and the device is back in fastboot four seconds later with nothing run; the development kernel alone does the same. The same image inside a 64 MiB partition image with its footer (`ferros-mkimg avb-footer`, the AVB key) starts. So the image's size was never the question on this path.
- **The watchdog's reset keeps DRAM**, the report page with it. Only the resets of the refused images above left it decayed.
- **Step 0** passes: the copy, the link address G#8408_0000, Rust entered at EL2.
- **Step 1** passes, 0.42 s. The first run stopped in it with an alignment fault (syndrome G#9600_0021) at the read of the built-in key: a volatile read of a whole byte array is compiled to 8-byte loads whatever the target's strict alignment says, and with the MMU off an unaligned load faults. The key is now read a byte at a time.
- **Step 2** passes: the fence 8 ms, `full_init` 45 ms with all its steps done (G#1FFFE), block 0, the partition table. The bootloader's ramdisk sits at G#8600_0000 and the device tree at G#8A00_0000, clear of the seed's copy.
- **Step 3** passes and is far too slow: a signed kernel of 6,884,560 bytes, written by `ferros-onevault-image` and flashed to the partition, was found, verified and read into the load address in **40.5 s**, about 170 KiB a second. Data is uncached with the MMU off. The seed needs its own identity map with the caches on: built since, not run ("The seed's own map" below).
- **Step 4** passes once a waiting SError is taken first: the kernel answered on USB 56 s after `fastboot boot`, 41 s of that the read above.
- **The flash's bring-up leaves an SError waiting at the core** (ISR_EL1.A; syndrome G#BE00_0011, an error answer to some access). None waits before the fence, after it, or after the device's power; one waits by the end of `full_init`'s device-init step (step G#E). What answers with the error is not found. The seed runs with SErrors masked, so it waits, and it poisons every call into EL3 after it (kernel/src/platform.rs `take_serror`): a PSCI_VERSION call returned G#1_0001 before the link's startup and never returned after it, and the kernel started with the SError waiting stopped after its line "cache map on", where its first firmware call is (the big core's start).
- The seed now takes it, after the bring-up and again before the jump (main.rs `take_serror`): SErrors unmasked for one instruction, the vector keeps the syndrome in the report page (then G#FD60_0F58, now G#FD60_0860) and returns. At EL2 that needs HCR_EL2.AMO set for the instruction: the bootloader leaves it clear, which routes a physical SError below EL2, and one routed below the running level is never taken, unmasked or not (the first build unmasked alone and nothing came).
- The kernel the seed started logged one stall at its boot: core A#8 silent 510 ms, interrupts masked. Not looked into, and not compared with a boot from the bootloader.
- With no vault on the partition the seed halts as built: stage G#F3, NO KERNEL TO START.

### Measured on husky, with the map on, 2026-12-10

The same start (`fastboot boot` of the signed partition image), the seed at forge after its map, the try-once mark and the labels, signed with a bring-up key, the vault image made by `ferros-onevault-image` with one unproven kernel.

- **ferros answers on USB 16 s after `fastboot boot`**, as it does when the bootloader starts the kernel itself.
- **The seed takes 0.88 s from its first stage to the jump**: the map on 20 ms in, the self-check under 1 ms more, the flash 47 ms, the kernel found, read and verified in 0.82 s (it was 40.5 s with the MMU off), the try-once write inside that.
- **The first build of the map's jump went to the wrong address**: an undefined instruction at G#8071_0D00, the end of the kernel's bytes. The block walked the cache lines in an operand that held the load address, the compiler had put the jump's target in the same register, and so the jump went where the walk ended. The walks now count in registers of their own and every operand is a named register (map.rs `off_and_jump`).
- **The try-once mark is written**: "this kernel is unproven and untried: marked tried, root entry G#1" on the first boot, and on the next boot of the same vault "a boot before this one tried kernel E645E197686DDBF3", the lone kernel started again as built.
- **No SError waits with the map on.** The one the MMU-off runs always found after `full_init`'s device-init step did not come in two runs. So what answered with an error is something the driver does only where memory is not mapped as memory; not found further.
- **The seed's lines are read from the pstore ring** when the kernel it started is the one asked (`ferros-bridge read G#FD3FF000 10000`): no bootloader has run in between to start the ring anew.
- The stall at the kernel's boot (core A#8 silent about 510 ms, interrupts masked) is the kernel's own: the bootloader's start of the same kernel without the hv logs it too, and the development gate's boots do not.

### Where the text above departs from what is built

- "Runs in EL1, caches off": on husky with pKVM disabled the image is entered at EL2, and there the seed runs under its own map with the MMU and both caches on, all put back before the jump ("The seed's own map" below). At EL1 it makes no map and changes nothing, and no path enters it at EL1 today.
- "Splash framebuffer at G#E1000000" and every "display" line: nothing is drawn.
- Execution Flow steps 5 and 6: the signature is checked first, then the bytes are read once, straight into the load address, with no staging copy.
- Step 7, the try-once mark: built 2026-12-10 after the run above, host-tested, and its write ran on husky the same day ("The try-once mark" below).
- A seed built with an all-zero key and signature checks no signature, its own or a kernel's, and says so in its first line. `ferros-mkimg seed` puts the key and the signature in.

### The seed's own map

Built 2026-12-10, after the run above. **Not run on a device.** seed/src/map.rs; the kernel's map (kernel/src/cachemap.rs) is the nearest working code for this SoC and the register values are its non-VHE ones.

An identity map (virtual = physical) at EL2 stage 1, 4 KiB granule, 39-bit addresses, with SCTLR_EL2's M, C and I set from the start of Rust to the jump. Eight tables, static in .bss, no allocator. What is mapped, and nothing else is:

```
G#8000_0000 to the seed    the kernel's room: Normal write-back, read and write, never executable
the seed's text            Normal write-back, read-only, executable
the seed's .rodata         Normal write-back, read-only, never executable
the seed's .data, .bss     Normal write-back, read and write, never executable
.bss.dma.ufs (A#10 pages)  Normal NON-cacheable: the UFS driver's descriptors, UPIUs and its one data block
one page below the stack   unmapped: a stack that overruns faults
the stack (64 KiB)         Normal write-back
G#FD3F_F000, 2 MiB         the pstore ring: Normal NON-cacheable, its pages alone
G#FD60_0000, one page      the report page: Normal NON-cacheable
G#1080_0000, 2 MiB         Device: gpp0
G#1300_0000, 2 MiB         Device: the HSI2 clock unit, system register, gph5, S2MPU
G#1320_0000, 2 MiB         Device: UFS, its vendor registers, M-PHY, UniPro
```

An access anywhere else is a translation fault: stage G#5EED_DEAD with the syndrome and the address in the two words below it.

The choices in it:

- **The UFS driver's pages are non-cacheable, as the kernel maps them** (cachemap.rs keeps `.bss.dma` uncached "so DMA never needs cache maintenance"). The driver's own cache upkeep round every command (crates/hal/src/mmio.rs `cache_clean`, `cache_invalidate`) still runs and does nothing there. It is the configuration the kernel has run this driver in. The kernel's bytes are never DMA'd into the load address: each block lands in the driver's data block and is copied out, once, into cached memory, where the hashing happens.
- **The pstore ring and the report page are non-cacheable**, not cacheable: both must be in DRAM at a reset the seed does not see coming (the watchdog's), and the crash vector stores there with no cache upkeep.
- **The fence table is cached** and written out to DRAM before the S2MPU is pointed at it (cold.rs already did: `cache_clean`).
- **Stale lines.** Before the map goes on, every data cache line over the seed is dropped (`dc ivac`, as the kernel does over its window): the stub's copy went to DRAM under the cache. The kernel's room is not swept whole (64 MiB of lines: the kernel measured about 235 ms for 26 MiB): the reader says how many bytes it is about to fill (seedcore `Event::Filling`) and those lines are dropped then.
- **Before the jump** one block of assembly, which touches no memory, the stack included: `dc civac` over the load address for as many bytes as any kernel of this boot filled (a refused one's remains too), over the seed from its first byte to the guard page, and over the stack; then SCTLR_EL2, TTBR0_EL2, TCR_EL2 and MAIR_EL2 as found, `tlbi alle2`, `ic iallu`, the stage word 6, the branch. Why the seed's own lines too: a dirty line left in a cache that is off would be written to DRAM when the kernel's map evicts it, over whatever the kernel keeps there by then.
- **Where it fits:** EL2, HCR_EL2.E2H clear, the MMU off as found. That is how the bootloader enters on husky. **At EL1, or under VHE, or with the MMU already on, no map is made and nothing is changed**: the seed runs as it was measured above, MMU off and slow, and its first line says "NO MAP OF ITS OWN HERE". No path enters that way today; an EL1 map is not built.
- The seed's text is read-only so that SCTLR's WXN, whatever a bootloader leaves it, cannot take the seed's own code away.

What to measure on the device to prove it (the stage times, now at G#FD60_0800):

- Stage G#11 is new, between 1 and 2: the tables and the sweep of the seed's own lines. Expect milliseconds.
- **Stage 2 less stage G#11, the self-check: 0.42 s before.** It hashes 128 KiB and checks one signature; it should fall to a few tens of milliseconds.
- Stages G#21 to G#26 are register work and the link's own waits (fence 8 ms, `full_init` 45 ms before): expect them little changed.
- **Stage 4 less stage 3, the kernel read and verified: 40.5 s before.** Expect about a second or under for the same kernel; the line "starting ... after ms" says the whole.
- Stage 5 to the kernel's first line now holds the write-out of the kernel's bytes (about 108,000 lines for 6.9 MB).
- The first line must say "its own map is on, MMU and caches".
- A failure: G#5EED_0001 and no further, or G#5EED_DEAD right after 1, is the map's turn-on (the syndrome and address say which access; a translation fault at a register's address means board.rs `DEVICE_BLOCKS` misses a block). G#5EED_DEAD later with a data abort's syndrome names an address the map lacks. Stage 5 and never 6 is the write-out or the turn-off. Stage 6 and no kernel line is the kernel's entry after the seed. A kernel that starts and then misbehaves in memory near G#8408_0000 points at the write-out of the seed's own lines.
- A kernel refused for its hash ("its bytes do not hash to its hash") that read well before points at stale lines in the room.

### What is signed

Owner, 2026-12-10: "Yes on the label". A ferros signature on a seed or a kernel is never over a bare hash. The bytes signed are:

```
label            English, ASCII, the version word last
one zero byte    ends the label (no label holds one)
32 bytes         BLAKE3 of the thing signed

a seed     "ferros seed zil"   + G#00 + BLAKE3(_start..__bss_start, the signature's 64 bytes as zero)   A#48 bytes
a kernel   "ferros kernel zil" + G#00 + BLAKE3(the flat kernel image)                                  A#50 bytes
```

- One definition, `ferros_seedcore::message` with `SEED_LABEL` and `KERNEL_LABEL`, and one check, `ferros_seedcore::signed`: `ferros-mkimg seed` and `sign-kernel` sign with it, the seed's self-check and its kernel check verify with it, `ferros-onevault-image` checks a kernel with it before it writes an image.
- So a kernel's signature is not a signature on a seed with the same hash, nor the other way, and neither is a signature on 32 bytes signed for any other purpose under the same key.
- "zil" is the form's version, in the signed bytes: a later form takes the next word, and a seed checks the one form it was built for.
- **There is no reader for the old form.** A seed or kernel signed over the bare hash (everything signed before this) does not verify: sign it again with this ferros-mkimg. The `.signed` package's layout is unchanged (`[flat][size][hash][sig][FERROSIG]`), so tools that only carry the signature (ferros-install, ferros-bridge) are unchanged.
- A development seed with no key built in checks no signature, so an unsigned seed still starts a kernel signed either way or not at all.
- The label and the zero-byte separator are a choice **for the owner to confirm** (the decision was the label; its spelling was left open).
- Not changed, and not kernel signatures: the release document's signature (tools/flash release.rs, ferros_kist::update), AVB's RSA signature on the boot image (tools/mkimg avb.rs), kist and capsule signatures.

### A production seed

Owner, 2026-12-10: "Also yes on the 0". A seed built with `FERROS_PRODUCTION` set (seed/build.rs and crates/seedcore/build.rs: cfg `ferros_production`, as the kernel's build.rs takes it) has no unsigned path:

```
FERROS_PRODUCTION=1 cargo build -p ferros_seed --target aarch64-unknown-none --release
ferros-mkimg seed <seed.elf> --key <secret> -o seed.img
```

- **In the seed:** `Own::Unsigned` and `Trust::Unsigned` are not compiled. A key of all zeros is refused by name at the self-check, whatever the signature's bytes: "SEED INTEGRITY FAILURE", stage word G#5EED_00F1, halt. Every kernel is held to the built-in key.
- **In ferros-mkimg:** a production seed carries the symbol `FERROS_SEED_PRODUCTION` (kept by the linker script). `ferros-mkimg seed` finds it and refuses to make the image without `--key`, or with a public key of all zeros; it says "Production seed" when it finds it. Nothing is written on a refusal.
- **A development seed is as before:** key and signature both zero is the unsigned development seed, which says so in its first lines and checks no signature.
- seedcore takes the cfg only in the bare-metal build, so the host tools and tests read development vaults whatever the environment holds.
- Checked on the host: the production ELF holds the symbol and not the unsigned line's text; mkimg refused it with no key and made it with a scratch key. **The production seed's halt on a zero key has not run on a device** (an image with a zero key can only be made by patching one by hand, mkimg will not).
- Not built: no production script builds a seed yet (tools/akita-production.sh and tools/production-capsules.sh build the kernel and capsules); the one that comes to build it sets `FERROS_PRODUCTION=1` as above.

### The try-once mark

Built 2026-12-10 (owner: "add the try once mark"). Host-tested against the engine, and the write ran on husky the same day ("Measured on husky, with the map on"). The record and its rules: RING.md "Root entry format"; the choices left for the owner to confirm: ONE-VAULT.md "The try-once mark, as built".

- The reader takes the mark from the root entry it already read: `tried` equal to the active kernel's hash is "tried".
- For an unproven active kernel that is not named, after the kernel is whole and verified in the load address, the reader makes the next root entry from the newest one's own bytes (crates/seedcore mark.rs `marked`: no allocator, no VSF encoder but a name, an unsigned and a 32-byte hash) and writes it (`record`): the page its generation names, erased first where it begins an erase block (on the Pro's smallest geometry every page does), half 0 then half 1, each write flushed, read back, compared, tried twice.
- The entry is byte for byte what the engine's `append_tried` makes (crates/seedcore tests/mark.rs holds the two together, with a power cut at every write).
- On the device the write is `Writes for Disk` (seed/src/cold.rs): WRITE(10) of one block from the UFS driver's data block, then SYNCHRONIZE CACHE, by crates/hal/src/ufs.rs. The S2MPU fence already let the controller read and write the driver's pages.
- With the smallest geometry the seed writes, at most, one zero page and one entry to page 0 or 1 of each half: four block writes, four flushes, four reads back.
- The lines: "marked tried, root entry G#..." when it is written; "a boot before this one tried kernel ..." when the root entry carries one; "THE TRY-ONCE MARK COULD NOT BE WRITTEN" when half 0 refuses (the kernel before is then started when there is one).
- No stage of its own (the stage times' words are full): the write is inside stage 3 to stage 4.
- **The kernel proves itself, built 2026-12-10 and not yet run on a device** (ONE-VAULT.md "The kernel opens the one vault, as built"): a kernel that finds its own image is the vault's active one, unproven, marks it proven with the engine's `prove_kernel` once the boot's three proofs are in. A kernel from before that build proves nothing: an unproven kernel with one before it is started once and then passed over at every boot, until it is activated again (`ferros-onevault-image make` anew). A vault with one kernel starts it at every boot.

### Unproven on a device

- The seed's own map, all of it (above).
- The try-once mark's write: the first write this seed makes to the flash (above).

- The seed's link address G#8408_0000 and the 64 MiB of room below it for a kernel.
- That ABL starts the seed from a flashed boot slot (started so far by `fastboot boot` alone).
- The seed started by the hv's gate ("Packed in the hv's gate"), the gate's turn to fastboot on a halt word, and the flash found powered (stage G#27).
- The seed entered by the hv's jump from a running Android: the first try stopped (2026-12-12), where is not known. The kill chord's reads, the CPTR_EL2 write in the stub, the entry words and the always-on pin bank in the seed's map ("The kill chord and the entry words").
- The stage words' addresses being free.
- The seed against the bootloader's watchdog, which it does not pet: the reset came about 100 s after the seed's start on every run.
- The S2MPU fence written by the seed, where the kernel's own is written later by the kernel.
- The root ring's geometry for the Pro (board.rs has the engine's smallest; ONE-VAULT.md open item 7).
- An odd partition length (the Pro's is odd): the last block belongs to neither half. The halving is one function (crates/seedcore `half_blocks`, `half_first`) that the seed and the image tool below both call.
- Nothing on a device writes a vault this seed reads: the kernel opening the one vault with `open_migrating` and storing a kernel into it are unbuilt (ONE-VAULT.md). The first vault comes from the host, as an image (below).
- The kernel started by the seed instead of the hv or ABL: it finds the UFS link up and fenced. Run on the Pro 2026-12-11 by the kernel's older reload rule (the transfer list rebased, nothing checked); the adoption that reads the seed's state, moves both lists and says which path ran is built, not run on a device ("The flash found powered" above).

### The first vault for the seed to read

`tools/onevault-image` (`ferros-onevault-image`), built 2026-12-10, host only, not run against a device. A development bring-up tool for step 3 of the order below, for an unlocked development device. It is not the installer's genesis: who writes the first genesis on a production install is still open (ONE-VAULT.md "Open, the owner's", item 14).

What it does:

0. Halves the partition with the seed's own function (an odd length rounded down, the last block in neither half).
1. Runs the engine itself (manifestus `Vault::open_migrating` on a mirror of two devices in RAM, then `store_kernel`, `activate_kernel` and, where asked, `prove_kernel`). The root ring's geometry is the seed's board value (seed/src/board.rs `ROOT_GEOMETRY`, the file itself compiled into the tool); the spine ring is 2^8 entries unless told otherwise; the residency defaults to 2^11 rotations, a placeholder until the owner gives the Pro's (ONE-VAULT.md open item 6).
2. Writes an Android sparse image covering the whole partition: every block the engine wrote is a raw chunk at its place, the blocks it erased as raw zeros (an older layout's bytes left in a ring slot would be read as a damaged entry), and everything else is don't-care, so the flash touches the named blocks and no others. An image larger than `--max-download` is cut into several files.
3. Reads the image back over a partition of random bytes, standing for whatever was there, runs the seed's reader (`ferros_seedcore::boot`) on it twice, the second boot over what the first wrote (the try-once mark, kept in RAM), says which blocks the seed would write, and writes no file unless a kernel starts both times.

The commands, on the host, with the device in fastboot:

```
fastboot getvar partition-size:ferros
    (bytes, in hex; the block count is that over 4096: G#1FFFFFB000 bytes is 33554427 blocks)
ferros-mkimg sign-kernel ferros_kernel --key <development key> -o kernel.signed
ferros-onevault-image make --blocks 33554427 --signed kernel.signed --pubkey <ferros.pub> -o onevault.img
fastboot flash ferros onevault.img
ferros-onevault-image check onevault.img --blocks 33554427 --pubkey <ferros.pub>
```

`--pubkey` is the 32 bytes the seed is built with: with it the signatures are checked as the seed checks them, without it the read back checks none and says so. A kernel may also be given as `--kernel <flat image> --sig <64 bytes>`. The cases of the seed's choice: `--proven` marks the kernel proven; `--before-signed <package>` (or `--before` with `--before-sig`) stores a second kernel first and proves it, so it is "the one before", and the active one is then left unproven or, with `--proven`, proven. `check` reads any such image back and prints what the seed would start: which kernel, its hash and size, the root and spine generations.

What a default image writes, for one kernel of 6,884,560 bytes on a partition of 33554427 blocks (each half 16777213 blocks, block 33554426 in neither):

```
half 0   bytes G#0 to G#102000                 the root ring (2 blocks) and the spine's residence (256 blocks)
         bytes G#202000 to G#8DD000            the kernel's furrows, its leaf, the index (1755 blocks)
half 1   bytes G#FFFFFD000 to G#10000FF000     the same blocks of the second half
         bytes G#10001FF000 to G#10008DA000
```

16,490,496 bytes in all. The 256 blocks between the two runs of each half are the residence reserved for the spine's next move, which nothing has written yet. The tool prints these ranges for the image it makes.

The older layout is still what today's development kernel writes (ONE-VAULT.md section 0), so the tool holds each written range against it and refuses to make the image, unless `--force`, where a range lies inside a region that kernel still writes:

```
bytes G#0 to G#100000                the old ferros_vault file (256 blocks): only a Linux handoff build opens it (kernel/src/shim.rs); not refused
bytes G#40000000 to G#44000000       the old text log (kernel/src/flashlog.rs OLD_OFFSET, OLD_BLOCKS)
bytes G#44000000 to G#4C000000       the flash log's ring, two copies (flashlog.rs OFFSET, HALF)
bytes G#80000000 to G#A0000000       the kernel's own vault, two regions (kernel/src/kvault.rs MIRROR_OFFSET, REGION_BLOCKS)
bytes G#100000000 to G#500000000     the vault process's window (kernel/src/process.rs WINDOWS `vault`)
bytes G#600000000 to G#900000000     the clips window (process.rs CLIPS_OFFSET, CLIPS_BLOCKS)
```

Half 0's blocks lie in the old ferros_vault file's place and nowhere else. **Half 1 begins at the partition's middle, which is past every region of the older layout on both boards** (64 GiB in on the Pro, 38.8 GiB in on akita) since 2026-12-10: the clips window was 24 GiB to 72 GiB and the development rawbench window 72 GiB to 104 GiB, both over the middle, so an image was refused there without `--force`; the clips window now ends 36 GiB in and rawbench's is gone (kernel/src/process.rs, which holds the clips window below the smallest partition's middle at build time). A kernel from before that change still writes clips and rawbench's bytes over half 1. The table is one, crates/onevault `OLD_LAYOUT`: the kernel refuses its own one-vault writes by it too.

### The order to prove it on the Pro

A development device, unlocked, with the hv gate kept in /mnt/Harbor/Android/husky/images to go back to. Steps 0 to 6 were written for a boot image of the seed alone; since 2026-12-11 the image is the hv's gate with the seed packed ("Packed in the hv's gate"), first started from RAM (`tools/husky-cold.sh --boot`, nothing written), and only then written by tools/husky-cold.sh, the booting slot first and the other once ferros has come up from it: a seed that dies on the booting slot leaves the other slot's build for ABL to fall back to, where the stage word is read.

0. **The image is entered.** Expect G#5EED_00F3 and the line "no root entry on either half" (the partition holds no such vault yet). Nothing at all, with the stage word unchanged: ABL did not enter the image; pad it. G#5EED_00E0 and no further: the copy or the link address. G#5EED_DEAD: a fault; the two words name it.
1. **The self-check**, with a seed signed by a development key. G#5EED_00F1 means the signed range and the copied range disagree.
2. **The flash.** G#5EED_00F2 with the failed step: fence, link (the `full_init` step and NOP status), block 0, the table, the partition.
3. **A vault to read**: a genesis and a signed kernel stored and activated on the ferros partition's two halves, flashed as an image from `ferros-onevault-image` ("The first vault for the seed to read", below). Expect stage 4, then 5.
4. **The kernel runs** from the seed's jump. Stage 5 and no kernel line: the kernel's entry after a seed (the link already up, the fence already written).
5. **The failures**, each made on purpose: a kernel block spoiled on half 0 (the line "bad on half 0, served by half 1"), on both (the kernel before starts), an unsigned kernel (F3, "NOT SIGNED BY THE EXPECTED KEY").
6. **The try-once mark**: a vault with two kernels, the active one unproven (`--before-signed`). First boot: the line "marked tried, root entry", the active kernel starts. Reset: the line "a boot before this one tried kernel", the kernel before starts. `ferros-onevault-image check` says the same of the image before it is flashed.
7. Both slots, then the restart thru the seed (built 2026-12-11, both done on the Pro that day (ONE-VAULT.md "Run on husky, 2026-12-11")): ONE-VAULT.md "A restart is a jump to the seed, as built", "To be run on a device, in order".
