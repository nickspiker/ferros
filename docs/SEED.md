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
   - "try once" flag set → clear it (the seed's one write), go on
   - Flag already cleared and the kernel never proved itself →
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
  Tried once (the flag is cleared before the jump)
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
- No writes, but one: clearing the "try once" flag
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
Reads only      one exception: the "try once" flag (Execution Flow, step 7)
No allocator    no_std, no_alloc, static buffers
No keys         nothing sealed is read, nothing is decrypted

Dependencies:
  - BLAKE3 (no_std)
  - Ed25519 (no_std)
  - UFS: cold bring-up, READ, and the one write
  - Framebuffer write (error messages only)
```

Where the "try once" flag lives and how its write is made safe are not designed (ONE-VAULT.md, "Open, the owner's").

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
