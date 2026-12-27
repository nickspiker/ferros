# One vault: the implementation plan

Status: decided, 2026-12-10. Built since: the seed, which starts a kernel out of a host-made one vault on the Pro (SEED.md "As built"); the kernel's first hold of that vault ("The kernel opens the one vault, as built" below: it opens it, says what it holds and marks its own image proven; run on the Pro, "Measured on husky"); and the kernel's own store inside it ("The kernel's store in the one vault, as built": built and host-tested, not yet run on a device); and, 2026-12-11, a kernel update as a vault write ("A kernel update is a vault write, as built": built and host-tested, then run on the Pro with the restart thru the seed and both slots written, "Run on husky, 2026-12-11"). Everything else on the device still lives in the older regions of section 0. The plan is from 2026-11-23; the owner answered its decisions on 2026-12-10 ("the priority is the seed. Open questions for me so we can get that built. Everything rests on that.") and asked for the specs to be rewritten to match ("do the rewrite to match"). RING.md, SEED.md, VAULT_ROOT.md, VAULT.md and BOOT.md's storage parts now say the decided design; this document maps them to what is built, lists the steps that close the gap, and keeps what is still open. It invents no design: what the decisions do not settle and the specs do not say is in "Open, the owner's" at the end.

The owner, 2026-11-23: "There's ONE fixed size element, the seed. the rest is all field. ALL OF IT", and "It better run the seed. that was the whole fucking point. then EVERYTHING ELSE goes in the vault. Nothing special, that way it all rotates and levels properly. We do have a special write on one image only without verification for RAW video we need fast but that's it." The rule and its history: "Claude memories/storage_seed_only_fixed.md".

The specs, in force: RING.md (Zila), SEED.md, VAULT_ROOT.md, VAULT.md, BOOT.md; STORE.md and HOLD-API.md for the hold.

Units: a block is 4 KiB; 2^18 blocks are 1 GiB. Offsets are from the start of the ferros partition. "Built" means on forge 0cab9dc7 and manifestus 01f367f, where the table's rows were checked again on 2026-12-10.

## 0. What departs from the specs today

| Spec says | Built | Where | Carved by |
|---|---|---|---|
| The bootloader loads the seed; the seed verifies itself, finds the kernel in the vault, jumps (SEED.md "Execution Flow", "Android Integration"; BOOT.md "Dual Boot") | ABL loads the gate (the hv, Linux's Image, the ferros kernel with its vault capsule carried) and the hv jumps to the kernel, or on a production image the kernel alone with no hv; the seed never runs | BOOT.md "As built on husky", "The kernel's own kept copy"; HV.md; FLASHER.md "Production images" | 2026-10-22 on |
| The tract is the rest of each half of the partition (RING.md "Partition Layout", VAULT.md "Tract Capacity") | the vault process's tract is a 16 GiB window 4 GiB in, two 8 GiB copies | kernel/src/process.rs:5191 `WINDOWS`, payloads/vault/src/main.rs:106 `HALF` | b922919c, 684f8d3e |
| The ledger is a tenant of the vault, the flash log's lines ledger values (VAULT.md "What Lives In The Vault") | the flash log is a fixed ring of its own past 1 GiB, two copies of 2^14 blocks | kernel/src/flashlog.rs:26-30 | b4f52efd |
| One vault | the kernel's own vault (kvault) is a second vault in two fixed 256 MiB regions at 2 GiB, on a partition that holds no one vault; where it holds one the store is in it since 2026-12-10 ("The kernel's store in the one vault, as built") | kernel/src/kvault.rs `MIRROR_OFFSET`, `REGION_BLOCKS`, `open_in` | c00d0e80, 3a93cc7e |
| Extents live in the tract (VAULT.md "Extent", "Furrows") | RAW clips are extents in an area beside the vault: the kernel's window 12 GiB from 24 GiB in since 2026-12-10 (48 GiB before; cut to end below the partition's middle, where half 1 begins), the vault process's table still made over 48 GiB | process.rs `CLIPS_OFFSET`, `CLIPS_BLOCKS`, payloads/vault/src/main.rs `CLIPS_AREA` | 684f8d3e |
| (nothing) | (rawbench, a 32 GiB development area, removed 2026-12-10: it lay in half 1) | | 684f8d3e |
| The spine migrates, its residences from the tract's clean space (RING.md "Migrating Rings") | the spine is fixed at block 0 of each region, 2^8 entries (manifestus's host profile) | kvault.rs:413 `Vault::open`, payloads/vault/src/main.rs:1054 `open_lazy` | |
| The root ring is an append ring of per-board size, a copy at the start of each half (RING.md "The root ring") | manifestus's root ring is four fixed 4 KiB slots at block 0 (`ROOT_SLOTS`), slot = generation & 3, with a fixed band of residences after it; ferros opens neither | manifestus src/ring.rs:544-700, src/vault.rs:418 | |
| The kernel is an extent in the tract, its runs in the spine entry; two kernels kept (RING.md "Spine Entry Format", "Two Kernels") | the kernel is in the boot slot's image; manifestus's `SpineEntry` has no kernel field | BOOT.md "A/B updates"; manifestus src/ring.rs:30 | |
| DISCARD on 4 MiB-aligned spans the reap retired (RING.md "DISCARD Strategy") | never issued (`BlockDev::discard` exists, nothing calls it) | manifestus src/block.rs:48 | |

What follows the specs already: manifestus is the engine (VAULT.md "Engine Migration", done), with the two-cursor tract, the plow, the windowed reap, the fence, extents and furrows, the spine, write-verify-then-mirror with a cache flush per commit, and the migrating-ring code (`open_migrating`, the four-slot root ring, `migrate_ring` over a fixed band) built and tested but unused. The pre-boot log buffer is as BOOT.md says. A stem's ring search exists in ferros_seed and ferros_hal ring.rs, with tools/install writing ferros_layout's fixed table; the specs no longer have a stem.

## 1. Spec by spec

### RING.md "Partition Layout" and VAULT.md "Storage Layout"

- **The spec (rewritten 2026-12-10, decision 3):** the seed in the boot slots; the partition in two halves, each half starting with its copy of the root ring, the rest of each half the tract. Tract position p is block p of each half. No stem at a fixed block, no state ring, no ledger ring, no separate kernel vault, no flash-log ring, no clips area: all of those are vault content.
- **Built:** the fixed regions of section 0.
- **Steps:**
  - The one vault's two copies are the two halves of the partition, each half's length taken from the GPT at boot.
  - ferros_layout's fixed table is deleted once nothing reads it (tools/install, ferros_hal ring.rs, ferros_seed).

### RING.md "Migrating Rings" and "The root ring"

- **The wear tree, as specced:**
  - level 0: the root ring, an append ring of per-board size, a copy at the start of each half, appended once per migration;
  - level 1: the spine, 2^r entries (r per device, in the root entry; 2^8 on the Pro), migrating, written once per commit;
  - level 2: the tract, the rest of each half, written once per lap.
- **Built:** manifestus `open_migrating`, `RootEntry`, `read_root`/`append_root`, `migrate_ring` with the A/B ordering (manifestus src/vault.rs:418, :1222, src/ring.rs:544-700), over four fixed root slots and a fixed band of residences.
- **Departs:** ferros opens the host profile (spine at block 0, R = ∞).
- **Steps:**
  - The root ring becomes the append ring of decision 8: at least two erase blocks a copy, appended page after page, the newest entry found by the spine's binary search, its size a board value (the seed is built with it too).
  - manifestus takes residences from the tract's own clean space (decision 1): the next residence reserved at the moment the spine arrives in the current one, a retired residence handed back as clean space. The band goes.
  - Open the one vault with `open_migrating`, the exponent 8 on the Pro (decision 4).
  - The recovery scan (the newest spine entry found by reading the whole tract) as a tool's or the kernel's backstop, never the seed's.

### RING.md "Mirror Protocol" and BOOT.md "Mirror Media"

- **The spec:** two copies at identical block addresses, written first copy first, verified, then the second. On the Pixel, which has no SD slot, the two copies are the partition's two halves. The root ring is mirrored the same way.
- **Built:** manifestus's mirror, batched in runs (9ecc1ff), with a cache flush per commit (a0a7056e), over two fixed regions.
- **Step:** the mirror's two devices become the two halves.
- **Resync** (RING.md "Resync protocol") is manifestus's degraded-mirror path.

### RING.md "Two Kernels" and BOOT.md "Dual Boot (Pixel 8)"

- **The spec:** both boot slots hold the seed, two independent copies (decision 2). The kernel's A/B is in the vault: two kernels kept, the active one and the one before, their runs in the spine entry (decision 0); a kernel that has not proven itself is tried once (decision 7).
- **Built:** both slots hold the kernel's image (with the hv in a development gate, bare on production); the kernel's one writer of a boot slot, the slot's proving and the kept-copy restart (BOOT.md) are built around that.
- **Steps:**
  - Production: the boot image is the seed alone, signed with the owner's AVB key (decision 5).
  - Development: the gate carries the hv, Linux's Image and the seed in place of the kernel. On ferros's path the hv jumps to the seed, as it jumps to the kernel today.
    Built 2026-12-11, run on the Pro the same day, both slots written ("Run on husky, 2026-12-11"; SEED.md "Packed in the hv's gate"): tools/husky-hv.sh packs the signed seed, the gate starts it unchanged, a seed's halt sends the next boot to fastboot, and tools/husky-cold.sh writes both slots in its one order after asking that the vault holds an active, proven kernel.
  - A seed update writes one slot, verifies it, then the other (decision 9). A kernel update is a vault write.
  - A restart is a jump to the seed (decision 9).
    Built 2026-12-11, run on the Pro the same day ("Run on husky, 2026-12-11"; "A restart is a jump to the seed, as built", below): the hv keeps the seed on every build, the kernel's restart jumps to it with the watchdogs given 2^12 ticks first, and `ferros-bridge reload` is send, store, restart thru the seed.

### RING.md "DISCARD Strategy" and "Wear Distribution"

- **Steps (after the first genesis):**
  - When the reap retires a window, manifestus issues `discard` for every 4 MiB-aligned span the retirement completed, on both halves.
  - The UFS HAL gains UNMAP.
- **Wear** then follows the spec as it stands: strict rotation of the spine within a residence; the tract written once a lap; cold data moved by the reap once a lap (VAULT.md "The Reap").

### SEED.md

- **"Execution Flow":**
  - **Built:** ferros_seed (b503d534): self-check, a binary search of a stem at a fixed base, jump. It has never run on a device.
  - **Gap:** the seed brings the UFS link up cold (the bootloader leaves the flash powered off), reads the root ring, binary-searches the spine residence it names for the newest valid entry, reads the kernel by the runs that entry carries beside `kernel_hash` and `kernel_sig`, checks both, clears the "try once" flag for a kernel that has not proven itself, and jumps.
- **"Storage Layout":** the two boot slots are the seed's two copies; the partition copies at G#400 and G#800 are gone (tools/install was their only writer).
- **"Public Key Management":** key rotation on the boot slots, one slot then the other.
- **"What The Seed Is Held To":** the code budget is dropped (decision 6). ferros_seed today links an allocator (a 64 KiB bump heap, seed/src/main.rs:37, for the vsf crate's parsers), which the rule "no allocator" does not allow: see the open list.

### VAULT_ROOT.md

- **"Finding Most Recent Valid Block" and "Finding Oldest Block":** built as the ring binary search in manifestus, ferros_seed and ferros_hal.
- **Its open questions** are answered in it: N is per device (decision 4); the representative block and the mirror interaction are manifestus's (the ring's own search; the higher valid generation of the two copies wins, then resync).

### VAULT.md

- **"What Lives In The Vault":** the plan moves in everything VAULT.md lists:
  - **The kernel:** two kept, as extents (decision 0).
  - **The ledger:** the flash log's entries become vault values. The kernel keeps its pre-boot buffer as BOOT.md says until it holds the vault.
  - **Boot snapshots and capability state.**
  - **App data:** already the vault process's domains.
  - **kvault, folded in:** its names (init, sealed, capsules, the kernel's scopes) become domains of the one vault, as VAULT-OUT.md already plans.
- **"Storage Architecture", "The Plow", "The Reap", "The Rollback Fence":** built in manifestus. Since 2026-11-23 it also has:
  - the reap ahead at the idle edge (75da4c17);
  - full as TractFull with deletes still possible (06bafbc, 0eb4f80).
- **"Tract Capacity":** a half less its root ring copy.
- **"Extent" and "Furrows":** built. RAW clips join the tract (section 2).

### BOOT.md

- **"Boot Stages":** "seed verifies kernel, jumps", then Stage 2, the root ring and the spine scan. Today the kernel opens kvault, and the vault process opens its own vault.
- **Plan:** the kernel scans the one vault's spine. It holds the vault itself (writing its early ledger lines) until the vault process starts, then commits, closes it and hands it over: one engine at a time.
- **"Pre-Boot Log Buffer":** as built.
- **"Genesis Boot":** genesis writes root entry 0, the spine's first residence, the reservation of the next, and the kernel. Who runs it is in the open list.

### STORE.md and HOLD-API.md

Unchanged. The hold's items are vault values. A full vault answers `Error::Full` (174c79c5). A RAW clip's body is an extent (section 2).

## 2. RAW clips, the one special write (the owner's decision, 2026-11-23)

The owner: split across both rings, one half in each, with a custom marker recording the split; one copy, no read-back verify.

- **A clip is an extent value in the tract** (VAULT.md "Extent"). Recording reserves ceil(n/2) clean positions at the plow. The recorder writes the clip's first half to half 0's blocks at those positions and its second half to half 1's, straight to the flash: one copy, no read-back, no cache flush per frame.
- **The marker:** the clip's leaf is an ordinary extent leaf plus one field saying the extent is split. It is mirrored and verified like every leaf. Its runs name the positions once; the split field says that ring 0 holds bytes 0 to n/2 and ring 1 the rest.
- **Sealing:** at the clip's end, its leaf is committed with its length and BLAKE3, after the cache flush that takes every frame to the medium (the flush per commit, a0a7056e).
- **The reap:** a split extent's positions are live on both halves with different contents.
  - The reap moves it as a run, reading each half's part from its own ring and writing it to the same ring at the plow, again split, again one copy.
  - The move is an ordinary reap write, read back and compared (VAULT.md "The Reap": survivors are verified writes); only the recorder's own write skips the read-back.
  - Its BLAKE3 is checked once on the move.
- **Reads:** the mirror's read path gains "this position from this ring" for split extents (today it reads the first healthy copy).
- **A lost half** loses that half of every clip: the price of one copy, stated, not hidden.
- **manifestus:** extents move from the separate area (src/extent.rs, a table of stretches outside the tract) into the tract: reserve at the plow under a placeholder leaf, the split field, the reap's split move, the per-ring read.

## 3. The kernel's early boot

- The seed reads only what it needs: the root ring, the spine's newest entry, and the kernel by the runs that entry carries. It holds no keys and writes nothing but the try-once mark, a root ring entry (decision 7; "The try-once mark, as built"). The kernel is code, not a secret, and carries the owner's signature (SEED.md).
- The kernel reads the vault process's capsule, init and the USB rescue the same way. These are signed values, so they are readable before keys are held.
- Sealed values wait for the ira, as they do now.

## 4. RAM: the same rule

The owner, 2026-11-23: "if I open notepad and it requests 1mb ... then I go and open a video ... and it malloc's 4GB of RAM, it better work."
- **Today:** declared ceilings: each payload's heap size (`HEAP_BYTES` in 11 payloads, e.g. payloads/vault/src/main.rs:26 at 56 MiB, payloads/beamtest/src/main.rs:20), each arc's ceiling (`diag arcs` "ceiling"), and the kernel heap (kernel/src/main.rs:186, 12 MiB).
- **Plan, a separate step:** heaps grow by asking the kernel for frames as they use them (arcs already grow, as `diag arcs` "grew" counts show), up to physical memory, and the declared caps are removed. Its own plan follows once the storage steps are under way.

## 5. The build, and its order (the owner, 2026-12-10)

No migration. The Pro is to be unlocked and wiped and goes back to a development build (the owner: "I don't care about anything on it. Stills were for your tests."), so no old layout is moved: the one vault starts from a fresh genesis. Nothing here is built.

**Before the first genesis: everything that fixes where blocks live.**
0. Whole-partition halves: the mirror's two copies are the two halves, their length from the GPT at boot.
1. The root ring: the append ring of per-board size, a copy at the start of each half.
2. The migrating spine with tract residences: the next one reserved at arrival, retired ones back to the tract.
3. Kernel runs in the spine entry, two kernels kept, and the try-once flag; the seed that reads them, with its cold UFS bring-up.
4. The kernel's own vault folded in as domains.
5. The flash log as ledger values.
6. Clips as tract extents.

**After it:**
7. The split fast write for RAW clips (section 2).
8. DISCARD.
9. The RAM ceilings (section 4).

**At the desk, each part host-tested before a device sees it:**
- manifestus: whole-partition halves, the append root ring, `open_migrating` with tract residences, extents in the tract;
- the seed's root ring, spine and kernel read;
- the hv's jump to the seed (development);
- the kernel's sequential hold of the vault.

**Then:** the kernel into the vault, both boot slots given the image that runs the seed, and a cold boot runs the seed into the new vault. Every constant in section 0 is deleted with the code that reads it, ferros_layout's fixed table among them.

## The decisions, as answered (the owner, 2026-12-10)

0. **The kernel lives in the vault.** The spine entry carries the kernel's block runs beside `kernel_hash` and `kernel_sig`; the seed reads root ring, spine, kernel and walks no index; the kernel is an ordinary extent the reap moves. Two kernels are kept, the active one and the one before.
1. **Spine residences come from the tract's own clean space now** (RING.md's "endgame"), no fixed band. The next residence is reserved at the moment the spine arrives in the current one, so a migration is never refused for want of a clean run. Retired residences go back to the tract as clean space.
2. **The seed's two copies are the device's two boot slots.** The partition copies at G#400 and G#800 are gone. The two are independent copies (the bootloader verifies the slot it boots), not the vault's mirror. Not yet measured: whether the bootloader falls back when a slot marked good fails verification.
3. **The layout:** the seed (boot slots); then the partition in two halves, each half starting with its copy of the root ring, the rest of each half the tract. Tract position p is block p of each half. RING.md's "Partition Layout" and VAULT.md's "Storage Layout" are rewritten to it.
4. **The spine ring's entry count is per device,** recorded as an exponent in the root entry. The Pro (UFS, managed flash) uses 2^8. 65536 was weighed and dropped: only the last K generations are restorable (the rollback fence; the engine's K is 4 today), managed flash levels itself, and 2^8 already outlasts the device by RING.md's own formula. On raw NAND a residence is a whole number of erase blocks, so the exponent is chosen from the erase block at genesis (for example 2^10 or more with 4 MiB erase blocks and 4 KiB pages).
5. **On production the bootloader loads the seed as the boot image,** signed with the owner's AVB key; nothing else is in the slot. The hv is a development thing; production has none.
6. **SEED.md's code budget (under 512 lines, under 16 KiB) is dropped:** the seed must bring the UFS link up cold, since the bootloader leaves the flash powered off. The seed is held instead to: reads only (but see 7), no allocator, no keys.
7. **Fallback from a bad kernel:** the seed makes exactly one small write, clearing a "try once" flag before it jumps to a kernel that has not proven itself; a kernel that never proves itself is then not tried again and the seed starts the kernel before.
8. **The root ring** (the owner: "assume we have fixed NAND please", and of this design, "Ding! I think that's the last piece"): mirrored, one copy at the start of each half. An append ring of per-board size, not four fixed 4 KiB slots: at least two erase blocks a copy; entries appended page after page into an erased block; when it fills, writing moves to the other block and the first is erased, so one block always holds the newest entry intact; the newest entry found by the same binary search the spine uses; its size a board value the seed is built with; on managed flash (the Pro) the smallest size serves. Only the newest root entry points at the live spine. A recovery scan is the backstop for losing both copies, and stays out of the seed.
9. **A restart is a jump to the seed,** which verifies the kernel from the vault every time; kernel updates are vault writes; only a seed update touches the boot slots (one slot written and verified, then the other).
10. **No migration:** the Pro is unlocked, wiped and back on a development build; the one vault starts from a fresh genesis.

RAW clips' one-copy split write (section 2) stands as written, with clips as extents in the tract; it is not one of the first genesis's must-haves.

## The try-once mark, as built (2026-12-10)

The owner: "add the try once mark". The design as decided: before starting an unproven kernel the seed appends an entry "tried kernel <hash>" to the root ring; the kernel marks itself proven by a commit (the engine's `prove_kernel`); a kernel that is tried and unproven is passed over for the one before.
Built in manifestus (`RootEntry::tried`, `append_tried`, `Vault::try_once_mark`), in crates/seedcore (mark.rs: `marked`, `record`, the `Writes` trait) and in the seed (seed/src/cold.rs `Writes for Disk`). Host-tested; **the seed's write has not run on a device**. RING.md "Root entry format" has the record.

The choices made where the decision left the shape open, each the smallest that fits the root ring's entry format, **for the owner to confirm**:

0. **The record is a field of an ordinary root entry, not a new kind of entry.** The mark's entry is the newest root entry again (same `at`, `was`, `since`, `next`, `stay`, geometry) with `tried(hb)` added, so the newest root entry always still points at the live spine and no reader needs a second kind of block.
1. **The mark names the hash and nothing else.** It counts only while it names the active kernel and that kernel is unproven.
2. **Its time is the entry before's**, copied: the seed has no clock.
3. **Later root entries carry it forward** (a spine move does not forget a trial).
4. **Activating the kernel the mark names drops the mark** (one root append by the engine): that is how a kernel that was tried and given up on is tried again, the same bytes included. Without it, a tried kernel could never be retried.
5. **Half 0 must take the write or the mark is not recorded; half 1 failing leaves the mark on half 0 alone** and the boot goes on (the engine's mirror rule: the first copy must hold, a failed second copy is dropped). The seed reads half 0 first, so it finds the mark; if half 0's page later goes bad, half 1's older entry is read and the kernel is tried once more.
6. **A mark that cannot be written:** the kernel before is started instead when there is one, and the only kernel there is starts all the same (seedcore `after_unrecorded_mark`, a policy function of its own).
7. **The only kernel there is, unproven, is marked too** (one write, at its first boot) and started at every boot after: there is nothing to pass it over for.
8. **A power cut during the write** leaves the mark or no mark, never a broken ring; no mark means one more trial. So "once" is "once, or twice across a power cut in the few milliseconds of the write".
9. **Each write is flushed (SYNCHRONIZE CACHE), read back and compared, and tried twice**, as the engine's own verified write is.

What marks a kernel proven: the kernel itself, built 2026-12-10 and not yet run on a device ("The kernel opens the one vault, as built" below). Until that has run on a device, an unproven kernel with one before it is started once and then passed over at every boot until it is activated again from outside. Open item 1 below (what proves a kernel) is answered only by the smallest choice, for the owner to confirm.

## The kernel opens the one vault, as built (2026-12-10)

The first stage of moving the kernel onto the one vault. Built and host-tested (crates/onevault tests/hold.rs, over vaults made by tools/onevault-image's library); **not yet run on a device**.

- **Where:** crates/onevault (ferros_onevault: no_std, nothing of the device in it), kernel/src/onevault.rs (the flash, the running image's pieces, the log), kernel/src/proving.rs (the call), kernel/src/main.rs (the boot's call, before the kernel's own vault opens).
- **The devices:** each half of the `ferros` partition is one device of the engine's mirror (`HalfDev`), placed by the seed's own halving (ferros_seedcore `half_blocks`, `half_first`) on the partition `ufs_device::locate` found. The root ring's geometry is the seed's board value, from the seed's own file (seed/src/board.rs `ROOT_GEOMETRY`).
- **At boot:** the partition is first read as the seed reads it (ferros_seedcore `find_root`, `find_spine`: reads only). With no root entry, or a root entry with no spine entry, the kernel says so in one line and goes on as before. With both, the engine opens the vault (`Vault::open_migrating`) and one line says the root entry's and the spine entry's generations and the kernels (active and before: hash prefix, size, proven or not, the root entry's tried mark). The vault is then let go: nothing is held open between the boot and the proof.
- **No vault is made.** The engine's open is given a spine exponent of 0, which it refuses before it writes a block wherever it would run a genesis; the host test holds that to zero blocks written on a partition of random bytes, of zeros, and of a genesis cut short.
- **The proof:** the kernel hashes its own flat image (below) and compares it with the spine entry's kernels. Where it is the active kernel and unproven, the engine's `prove_kernel` is called once the boot's three proofs are in (BOOT.md "The slot proves itself": the GPU's first job, the first frame on the panel, the attest screen's process), in the service loop's same pass that marks the boot slot, and also on a boot whose slot is not proving itself (a boot the seed started runs from a slot marked long ago). A kernel that is the one before, or one the vault does not hold (a development gate's, a reload), proves nothing and says so in one line.
- **The running image's hash:** BLAKE3 over three pieces that together are the flat image `ferros-mkimg sign-kernel` hashes (tools/mkimg `elf_to_flat`: the ELF's loaded bytes from `_start` to `__bss_end`, zeros wherever the file has no byte): the text and read-only data as they run (`_start` to `__data_start`); .data as the loader left it (`__data_snap`, which `_entry` fills before the first write); and zeros for the rest (`__data_end` to `__bss_end`: the linker's gap and .bss). Checked on the host against a built kernel: the flat image is exactly `__bss_end - _start` bytes and every byte of it from `__data_end` on is zero.
- **The older regions stay live and are guarded.** `OLD_LAYOUT` (crates/onevault, the one table: tools/onevault-image checks images against it and holds its numbers to the kernel's sources) lists them; a one-vault write that would land in one the kernel still writes (the old text log, the flash log's rings, kvault's two regions, the vault process's window, the clips window) is refused with a line, on development and production builds alike. Half 1 is clear of all of them on both boards since the clips window was cut to 12 GiB and the rawbench window removed (process.rs holds the clips window below the smallest partition's middle at build time). Half 0's tract runs into the old text log 1 GiB in: the guard refuses there, long before which the flash log is due to move in.

The choices made, each the smallest that fits, **for the owner to confirm**:

0. **What proves a kernel in the vault is what proves a boot slot** (the three proofs), and nothing more. Open item 1 is otherwise unanswered.
1. **The vault's proof does not wait on the boot slot's proving:** it is made whenever the three proofs are in and the running image is the unproven active kernel.
2. **One try a boot.** A proof whose commit fails is said, and the next boot proves itself again (by then the seed has passed the kernel over, if there is one before it, so the kernel that then runs is the one before and proves nothing: the kernel that failed its commit needs activating again from outside).
3. **The vault is opened twice a boot** (at boot, and again for the proof) and held open by nothing in between: one engine at a time needs no hand-over yet. Each open's time is in its line. SUPERSEDED the same day: one open a boot, held by the kernel's store ("The kernel's store in the one vault, as built").
4. **The clips window is 12 GiB** (3 x 2^20 blocks from 24 GiB in), the largest power-of-two multiple that ends below the middle of akita's partition. The vault process's extent table is still made over 48 GiB (payloads/vault `CLIPS_AREA`; the engine refuses a table recorded over another area size), so a clip the table places past the window's end is refused by the kernel. A device that holds clips past 12 GiB loses reach of them. The area's own size is the owner's to set, with the engine's table.
5. **rawbench's window is gone,** and with it SYS_BLOCK's op bit 2 (the queued commands it alone ran on); std/rawbench's flash jobs have no window to run on, and ferros_hal's `run_queued` has no caller.
6. **A kernel built with a linker script that keeps no first values of .data** (aarch64.ld, aarch64-shim.ld) cannot take its image's hash and proves nothing.

### Measured on husky, 2026-12-10

The kernel of forge f32bf4eb (image hash 1C308E640815E521, A#6622456 bytes), signed with the throwaway bring-up key into a host-made vault, flashed to the ferros partition, and started three times.

- **By a reload (not the vault's kernel):** the vault opened in 2 ms, the image hashed in 10 ms, and the kernel said its image is not one the vault holds and proved nothing.
- **By the seed, first boot:** opened in 16 ms, hashed in 35 ms, said "the vault's active kernel, unproven". The three proofs were in 2.8 s after the open, and the mark was written in 5 ms: spine entry 2 became 3, the root entry stayed at 1.
- **By the seed, second boot:** the seed wrote no mark (root entry still 1), and the kernel said "proven before; nothing to prove".

Not measured: a proof whose commit fails, a vault with a kernel before, and a boot where the proofs never come.
The log lines are kept with the device's data, outside this repository.

## The kernel's store in the one vault, as built (2026-12-10)

Stage 4 of section 5: "the kernel's own vault folded in as domains". Built and host-tested (crates/onevault tests/store.rs, over vaults made by tools/onevault-image's library); **not run on a device**. No engine change: manifestus is as it was.

- **Where:** kernel/src/kvault.rs (`Dev`, `Held`, `open_in`, `one_vault`), kernel/src/onevault.rs (`Found`, `boot`, `prove`), kernel/src/vault_boot.rs (`vault_probe`), kernel/src/main.rs, kernel/src/proving.rs, kernel/src/service.rs (`vault fresh yes`), crates/onevault (`open_over`; `describe` and `prove` over any two devices).
- **When the partition holds a one vault** (the seed's reader finds a root entry and a spine entry, ferros_onevault `holds`), the kernel's store is in it: every value the store keeps is a value of the one vault, on the partition's two halves. The two regions at 2 GiB are neither read nor written.
- **When it holds none,** the store is on its two regions exactly as before (`KVault::open`), the staged transition the boot lines already had ("the older regions as before"). There is no other path: no vault is made by the kernel, and nothing is copied either way.
- **One open a boot, one holder.** The boot opens the vault once (onevault.rs `boot`, the engine's eager `open_migrating` as before, 2 ms to 16 ms on the Pro with a kernel alone in it), says its lines, and hands the open engine to the store (kvault.rs `open_in`), which holds it until the power goes. The proof is made thru the store's engine under the vault's lock (process.rs `VAULT`), in the service loop's same pass as before. So the boot's lines, the store and the proof are one engine and there is never a second on the vault. Why not an open per use: the store is used all boot long by the service loop and by other cores' syscalls, and a second open beside it would be a second engine whose commits the first knows nothing of.
- **With no ira this boot** there is no store (as before), the boot's open is let go, and the proof opens the vault for itself as the first stage did; nothing else is on it then.
- **How the store's names are kept apart: by their keys, which is what a domain is in the specs.** VAULT-OUT.md "The domains": a domain is a key the kernel derives (the device domain "from the ira (as the device class today)", the person's common area from "the identity key (as the identity class today)"), and the engine's key space is flat (VAULT.md: manifestus is non-enumerable by design). The store's two classes are those two domains already: a device-class name's address is BLAKE3 keyed by a key derived from the ira, an identity-class name's by a key held for the unlocked person, and a kernel's place in the index is the engine's own derivation (`kernel_key`: BLAKE3 derive_key under "manifestus 2026-12-10 kernel" of the image's hash), as an extent's tombstone is. Nothing in the store lists or walks the vault's keys (it keeps its own lists of names), so it reads, writes and removes only addresses it derived. The store's sealing, keys, contexts, names, classes and lists are unchanged, byte for byte.
- **No migration** (decision 10): a one vault that has never held the store holds an empty one. The first boot writes the genesis value there (vault_boot.rs, as on a blank pair of regions) and finds no `init`, so it brings up only the USB process, where the kernel carries one (service.rs `start_home`), for the bridge to store the shell again. The older regions' values are left where they are, unread.
- **A one vault the engine refuses to open** (the seed's reader finds it, the open fails): the kernel says so and has **no store this boot** (`KvError::OneVaultShut`). It never opens the older regions beside a one vault.
- **The guard holds as it did** (ferros_onevault `HalfDev`, `OLD_LAYOUT` unchanged): the store's devices are the same guarded halves, inside the store's own device type, which adds the vault lock's check and the block counts `diag kv selftest` prints.
- **`diag "vault fresh yes"`** (development builds) is refused where the store is in the one vault: this kernel cannot start that store over, and zeroing the ledger and the vault process beside a kept store would leave the bound mark and the seals without what they speak of.
- **`diag kv selftest`** in the one vault re-reads its appended blocks thru the engine's mirror and steps over the runs held for the spine's residences.

### What the seed reads is not disturbed

The store writes only by the engine's `put` and `delete`. Host-tested with the seed's own reader (ferros_seedcore `boot`, the pinned key, every byte held to the hash and the signature):
- after the store's first values, in two classes, beside an active kernel and the one before, and after the proof made by the same engine;
- every sixteenth write of a run that takes the plow six laps round a small tract, with a spine of 2^3 entries moving residence every second rotation (a root ring entry each move) and the reap moving the kernels' furrows;
- with the power cut after every block of an overwrite, a value in pieces and a removal (A#324 cut points): the seed starts the kernel, the engine opens, the untouched value is whole, each touched value is the old one or the new one, and the same writes then run to their end.

### Where the store's writes end today: the old text log, 1 GiB in

Half 0's tract runs into the old text log at partition block 2^18, which the kernel still writes, and the guard refuses the write that would land there. The tract is a log: the plow only moves forward, and the reap that would bring it round runs only when the tract is full (16 million blocks on the Pro), so **the store meets that block after 1 GiB of writes in all, counted from the host-made vault's first block, however little it holds**.
- **How soon:** a small value's set moves the plow 4 blocks while the store is small (the value, the names list, and the index's path for each), so about 2^16 small sets; a capsule moves it by its own size, so about 70 system sets of 14 MB, or 117 capsules of 8 MiB (measured on the host, tests/store.rs `the_stores_writes_end_at_the_old_text_log`, a partition of the Pro's size).
- **What happens then,** as measured on the host: the write fails (the guard's line is in the log), no block of a live region is written, and half 1 is not dropped. **For the rest of that boot the engine also fails every read**, values committed long before included ("unsealed block at tract lba ..."): its index in RAM is left naming blocks the refused write never landed. This is the engine's behaviour at any first-copy write error, on the older regions too, and is the engine's to mend; nothing here hides it.
- **At the next boot** the seed starts the kernel, the engine opens, and everything committed before the refusal reads whole; a few more small writes fit below the block (10 in the test), then every write and every removal is refused again, and that boot's engine is again unreadable from there.
- **What moves it:** stage 5 (the flash log as ledger values) takes the old text log and the flash log's rings out of `OLD_LAYOUT`; the store's own two regions at 2 GiB come next (below); then the vault process's window at 4 GiB (stage 7) and the clips window at 24 GiB (stage 6). A fresh host-made vault starts the count again.

### Found on the way

- **The engine after a refused or failed first-copy write** (above): reads fail on that engine until it is opened again.
- **The Linux handoff build does not compile** (`FERROS_SHIM_HANDOFF=1`: 29 errors in census.rs, partfs.rs, platform.rs, proving.rs, service.rs, session.rs, system.rs, update.rs, for `crate::slot`, `crate::restart` and others configured out). It was so before this change, which touches shim.rs only to give `vault_probe` its new argument; that build looks for no one vault and keeps the store on its regions.

The choices made, each the smallest that fits, **for the owner to confirm**:

0. **Domains are keys, with no engine change.** The store's device class and identity class are VAULT-OUT.md's device domain and person's common area, apart from each other and from the kernels by their derived addresses alone. If a domain is to be more than its key in the engine (a prefix, a tree of its own, something a tool can list or drop whole), that is a design the specs do not have.
1. **The store holds the one vault open for the whole boot**, and the proof goes thru it. The plan's hand-over to the vault process (section 1 "BOOT.md": the kernel commits, closes and hands the vault over) is stage 7's and is not built: the vault process keeps its own window.
2. **The eager open, as before.** It walks the whole index before the store is used, as the store's open on its regions always has; its time will grow with what the store holds (2 ms to 16 ms measured with a kernel alone). The engine's lazy open (`open_migrating_lazy`) would return at once and pay the walk at the first write; it is not used.
3. **A one vault the engine refuses means no store that boot**, never the older regions beside it. The device then has no `init` to start and comes up with the USB process alone, where the kernel carries one.
4. **An empty store at the first boot on a one vault** (decision 10 applied to the store): every capsule, the seals, the device's settings, the bound mark, the kept seed and the kept tags are absent there until stored again, and the older regions keep the old ones unread. On the Pro as it stands (a host-made vault flashed beside the older regions) the first boot of this kernel has no shell until the bridge stores one.
5. **The 1 GiB end of the store's writes is accepted for now** and waits for stage 5. The other ways are the owner's: stage 5 first; or the engine told of runs it must step over (the embedder's holds, as residences and extents are held), which is an engine design the specs do not have.
6. **The store's two older regions stay in `OLD_LAYOUT` as written today.** On a partition that holds a one vault this kernel no longer writes them, except the install door's carve and the fresh start, which zero them. Taking them out of the guard moves the next end from 2 GiB to 4 GiB once stage 5 is done; it needs those two zeroings held off a one vault first.
7. **`vault fresh yes` is refused on a one vault** (development builds only), where it could have zeroed everything but the store.
8. **The Linux handoff build** (if it is mended) keeps the store on its regions and looks for no one vault.

Not built: the hand-over to the vault process; any move of the old values; a kernel update as a vault write (built on the host since: "A kernel update is a vault write, as built"); the store's regions and constants deleted (they serve a partition with no one vault). Not tested on the host: the kernel's own code path (kvault.rs's sealing over the new devices, the lock, the boot's order), which compiles for the device and runs only there; the host tests hold the engine, the guard, the seed's reader and the store's value shapes (its envelope document, its names list, values in pieces).

### Measured on husky, 2026-12-10

The kernel of forge d3248fe4, hot-reloaded onto the Pro (so not the vault's kernel, and nothing proved), over the host-made vault that already held a proven kernel.

- **First boot:** the vault opened in 2 ms and the store in it at once, generation 3, empty; the kernel wrote its genesis value.
- **The development set stored over USB:** 21 programs, each stored and answered with its object's hash; the spine went from entry 3 to entry 88.
- **Second boot:** the vault opened in 8 ms with 5371 live blocks, the programs started by their plain names from the store, and the gpu, display and attest proofs came in.

Not measured: an identity unlocked into this store (the person's handle was not typed), a boot started by the seed with the store in use, the write that meets the old text log 1 GiB in, and a restart from the boot slots (which still hold a kernel that keeps its store on the old regions).

## A kernel update is a vault write, as built (2026-12-11)

Decisions 0, 7 and 9: the kernel lives in the vault, two are kept, a new one is tried once, and a kernel update is a vault write. **Built and host-tested, then run on the Pro ("Run on husky, 2026-12-11").** No engine change: the engine's `store_kernel`, `activate_kernel` and `prove_kernel` are as they were, and the seed reads what they write.

- **Where:** crates/onevault (`install`, `signer_known`, `room`, `reach`, `kernels_words`), kernel/src/onevault.rs (`install`, `status`, `host_proved`), kernel/src/service.rs (the `KERNEL` command), kernel/src/proving.rs (the host's proof), crates/cable (`caps::KERNEL`), tools/ferros-bridge src/kernel.rs (`kernel`).
- **The install, in order, nothing written before every check has passed** (ferros_onevault `install`):
  0. The image has bytes.
  1. Its BLAKE3 is taken.
  2. The signature is checked as the seed checks it: `ferros_seedcore::signed` under the kernel's label, the one check there is.
  3. The signer rule (below).
  4. Room (below).
  5. The engine stores the kernel (`store_kernel`, one commit): a value no spine entry places yet.
  6. The engine activates it (`activate_kernel`): one spine entry makes it the active kernel, unproven. A proven active kernel becomes the one before, and the one before that is removed by a second commit. An unproven active kernel is removed, and the proven one before it stays. A try-once mark naming the new kernel is dropped by one root entry first.
- **The signer rule** (the owner, 2026-12-11, confirmed as briefed): a kernel is taken only from the signer of a proven kernel the newest spine entry places. It is checked, not recorded: the public key sent with the kernel must verify that proven kernel's stored signature over its hash. No key is built into the kernel and the seed is unchanged. One function, `signer_known`. What follows from it: a vault whose only kernel has not proven itself takes no install until it has.
- **Room:** the one vault still shares the partition with the older layout's live regions, and the guard's refusal in the middle of the engine's work is what an install must never meet. `reach` bounds how far past the plow an install can go (the kernel's furrows four times over for the store and a rewrite at each of three commits, the index paths, every held run, the residences a spine move reserves), and `room` holds that stretch, the root ring and every held run clear of every live region on both halves, and holds the tract to its first quarter, where the engine's reap is shown not to run (the proof is `room`'s comment). Where no live region shares a block with the vault at all, nothing is asked and a full tract is the engine's own refusal. The bound is generous: a kernel of 6700001 bytes moved the plow 1709 blocks on the host against a bound of 9453, so an install is refused within about 37 MB of the old text log, where the kernel alone would need 7 MB.
- **Over the cable, development builds** (`caps::KERNEL`): the flat image is staged by RELOAD's Write, which holds it to its hash; `Exec [signature 64][signer 32]` installs it thru the store's one vault under the vault's lock, as the proof is made; `Read` answers the kernels in one line (`kernels_words`) and where the running kernel stands. Refused in words where the kernel has no store or the store is on the older regions. Nothing jumps: the seed starts the kernel at the next start. The restart thru the seed (decision 9) is not built; a later Exec after this one is all it adds here.
- **The host's proof, development builds** (the owner, 2026-12-11): a development kernel is marked proven in the vault only once the boot's three proofs are in and it has answered a host over the cable, so a kernel that starts and cannot take another never becomes the one to fall back to. Chosen: the first `KERNEL Read` (`ferros-bridge kernel status`) that reaches the store's vault. Why that and not a command of its own: it comes thru the door a kernel update comes thru (the cable, the service loop, the vault's lock, the store's engine), it writes nothing itself, and it is what a person asks a new kernel anyway. Production builds wait for the three proofs alone, as before, and the boot slot's own proving is unchanged.
- **The bridge:** `ferros-bridge kernel <kernel.elf> --key <secret .key.vsf>` flattens the ELF as `ferros-mkimg sign-kernel` does (held on the host to mkimg's own flat image of a built kernel, byte for byte), signs the labelled message, runs the seed's check, sends and installs; `kernel <kernel.signed> --pub <public key>` sends a package's own signature; `kernel status`. The key is read at the path given, used once, wiped, never printed. The dead `install` verb and `caps::INSTALL`, which no kernel answered, are deleted.

### Host-tested (crates/onevault tests/install.rs)

Over vaults of the Pro's shape made by tools/onevault-image's library and flashed, the seed's own reader (`ferros_seedcore::boot`, the pinned key) saying each start:
- an installed kernel is started once and marked tried; a second start with no proof made starts the one before; a proof made keeps the new one;
- the power cut after every block of an install (90 cut points each, onto a proven active kernel with one before and onto an unproven one): the seed starts the old kernel or the new, whole, never neither, never the old again once the new has landed, and the install then runs to its end;
- a wrong signature (a flipped bit, another kernel's, one over the bare hash, zeros, a key that is no key) and a kernel of no bytes write no block;
- an unknown signer writes no block; a vault whose only kernel is unproven takes none, its own signer's included, until it is proven;
- an install onto an unproven active kernel keeps the proven one before and removes the unproven one;
- the same kernel installed twice writes nothing; again after a failed trial, one root entry drops the mark and the seed tries it once more; the kernel before installed swaps the two back;
- the room refusal writes no block and leaves every read whole on the same engine. Beside it, with no check, the engine's own store of a kernel that does not fit meets the guard in the middle: where the region is on half 1 the engine **drops that half and goes on with one copy**, saying only the guard's line.

### Not run on a device, and to be measured there

- The time to send the image (6.7 MB over the cable) and the time of the install under the vault's lock, which the kernel's line and the bridge both print. On the host an install of that size writes 3422 blocks to the two halves in two spine entries, each read back.
- The watchdog (1 s, kernel/src/platform.rs `WDT_COUNT`) is fed by the flash's own commands, every 2^6 of them (at most 2^11 blocks between feeds). Before the first command of the store lie the image's BLAKE3 twice and each furrow's seal, about three passes over the image (one pass measured 35 ms on the Pro at boot), and two signature checks; no timer was added. `diag wdt`'s longest gap after an install is the number.
- The kernel heap: the engine stages every furrow of the kernel (the image's size again) before its commit writes them.
- The spine and root generations before and after, the seed's lines at the next start (the new kernel started and marked, its hash), the kernel's own line that its image is the vault's active one, and the proof's line after `kernel status`.
- A restart with no `kernel status` asked: the seed must start the kernel before.
- Other cores' calls into the store wait on the vault's lock for the whole install.

The choices made, each the smallest that fits, **for the owner to confirm**:

0. **The check of room is a bound worked out here from the engine's source, not an answer the engine gives.** It restates the engine's own numbers (the reap's quarter, the put reserve, the index's levels, the fence depth). An engine call that says how far a write can reach would replace it.
1. **An install of the active kernel again** is taken, writes nothing, and drops a try-once mark that names it: that is how a kernel that was tried and passed over is tried once more. **An install of the kernel before** swaps the two back by the engine's rule; its stored signature stays the one it was activated with.
2. **A vault left on one half** (degraded) still takes an install, on the half it has.
3. **`.signed` packages carry no public key**, so the bridge asks for one (`--pub`) or for the secret key's path.
4. **The host's proof is per boot and held in RAM**: a kernel that was not asked before it restarts is passed over by the seed at its second start.

## A restart is a jump to the seed, as built (2026-12-11)

Decision 9's other half, on husky under the hv's gate: **built and host-checked, then run on the Pro ("Run on husky, 2026-12-11").** The owner, 2026-12-11: a restart is a jump to the seed, which verifies the kernel from the vault every time; `reload` becomes send the kernel, store it in the vault, restart thru the seed; the straight-into-RAM jump stays under another name for development.

### Every way a running kernel restarts

| The way | Before | Now |
|---|---|---|
| Power + volume up (restart.rs `restart`) | the hv's kept image where the hv kept one (only `FERROS_HV_CORE` builds, and then a kernel), else the kernel's own kept copy, else the bootloader | the same order; the hv keeps on every build and what it keeps is the seed |
| The cable's `reboot` and a fleet session's restart (restart.rs `asked`) | the kernel's own kept copy under its conditions, else the bootloader; never the hv's kept image | the hv's kept seed first (`seed_refusal`), then the kernel's own kept copy under its own conditions, then the bootloader |
| `reload` (RELOAD's Exec) | the staged kernel started straight from RAM | unchanged in the kernel; the bridge calls it `ram-reload`, and `reload` is the cable's restart after a `kernel` install |
| `reboot fastboot`, recovery, the choice of Android, the restart into a written boot slot, a failed proof | the bootloader | the bootloader, unchanged |
| A panic, a fault, the watchdog, the killswitch | a reset, or the power cut | unchanged |
| A process's restart | no kernel restart | unchanged |

### What tells the kernel the kept image is a seed

- **The hv keeps the packed image on every build** (hv/src/main.rs, the gate's ferros path). It was `FERROS_HV_CORE` builds alone. That flag is the hv's own core (an A510 taken from Android, the keys routed to it, the chords under Android, the jump from Android), which is still off by default and untouched; on the gate's path to ferros its one effect was this keep, three copies into the hv's own reservation and one record.
- **The record's magic is "FERROSK1"** (it was "FERROSKP"): an hv that writes it writes or zeroes the record at every boot to ferros, so a record an older `FERROS_HV_CORE` build left in DRAM is not taken for this boot's. A kernel under an hv from before finds no record and restarts as it did with no hv.
- **The seed's stage word** (the report page, G#FD60_0878) is read by the kernel at its entry with the MMU off, all sixteen words of the block (platform.rs `seed_report_read`); the kernel writes nothing there. The kept image is a seed only where the word reads G#5EED_0006 whole, the value the seed writes last before it jumps to a kernel (`seed_started`).
- **The gate sets bit A#33 of that word as it starts the packed image** (hv/src/gate.rs `start_ferros`), which a seed's first write clears. A word a seed left in DRAM on an earlier boot, under a gate that then started a kernel directly, reads with the bit and is not taken.
- A kernel started by `ram-reload` from a kernel the seed started still reads G#5EED_0006, rightly: the hv's kept image is still that seed.

### The hand-over

restart.rs `restart_from`, the path the chord's restart thru the hv's kept image has always taken, with one change for a seed.

- **The watchdog.** The kernel's window is 750 ticks of 1.333 ms, 1 s (platform.rs `WDT_COUNT`); the seed runs about 0.88 s and feeds nothing. Before the stub the kernel writes 2^12 ticks, 5.46 s, to both cluster watchdogs' counters once (`handover_stamp_seed`, `SEED_WDT_COUNT`); WTCON is not touched, so the watchdog stays armed and a seed or a kernel that hangs is reset by it.
  - The sum, from the last feed to the new kernel's first: 0.08 s of hand-over after the feed (caches off, the copies, the stub), 0.88 s of seed (0.82 of it the kernel's read and check), 0.016 s of the kernel's own cut of the flash's rail, 0.32 s to its first feed: **1.30 s**.
  - A fall back to the kernel before reads a second kernel: 2.12 s.
  - 5.46 s is 2.5 times the worst and 4.2 times the plain case. The counter holds 2^16 ticks, 87 s, so a bigger kernel has room; the seed's read grows with the kernel's size and this count must be looked at again when it does.
  - The hv's jump from Android arms the same count (hv/src/main.rs `JUMP_WDT_COUNT`, 750 before), as its kept image is the seed too.
- **What the seed is entered with**, checked against what it assumes (SEED.md "Entry"), nothing else changed:
  - EL2, HCR_EL2 as the bootloader left it (E2H clear), the MMU and the data cache off, the kernel's window cleaned first (cachemap.rs `off_for_handover`). The seed builds its own map only from exactly this state.
  - Interrupts: the kernel masks IRQs before the stub and the seed's first instructions mask all four.
  - x0: the hv's kept device tree (the bootloader's, its initrd range pointed at G#8004_0000), with the bootconfig copied back there, below the load address, where the seed writes nothing.
  - The image: the hv's kept copy of the packed seed, 131,072 signed bytes, copied by the stub to G#8008_0000; the seed then copies itself to G#8408_0000 as from a bootloader.
  - The report block: the seed's alone, never written by the kernel, so the seed's words are its own.
  - The S2MPU: the kernel denies hsi1, hsi2 and misc before the stub; the seed writes its own fence for hsi2 over that, as it does over the hv's deny-all at a cold boot.
  - The flash's rail is left on, so the seed takes its "found powered" path and cuts it for 1/64 s before the link (stage G#27 in its timeline in place of G#23).
  - Nothing acknowledged is unflushed: every vault commit and every flash log block flushes the device's cache before it returns, and the restart runs on the service loop, between calls. No sync was added.
  - The gate's mark is rewritten with answer 7, and the hand-over stamp says kind `S`, so the new kernel takes the path a jump takes (the display's whole modeset; the flash too until 2026-12-11, see the next line) and says "restart thru the seed" (platform.rs `entered`).
- **The seed's link, as this slice left it** (changed since, built and not run on a device: "The kernel adopts the seed's UFS link, as built" below). A cold boot thru the seed handed the kernel a live link, which it adopted by its reload path. A restart thru the seed is a jump by the gate's mark, and the kernel cut the rail and brought the link up again: about 65 ms (1/64 s of cut, 4 ms of settle, the link's bring-up), not measured.

### What the kernel says

- At every boot, one line in the flash log: "boot: <which way this kernel was entered>; seed: <stage word, each stage's milliseconds from the seed's first, the flash found powered or off, the time from its last stage to this kernel's read>", or why no seed started this kernel. The same two lines end `diag boot`.
- "restart: <who>: thru the seed: a jump to the hv's kept seed ..." before the hand-over, and at the next boot "restart: this boot is a restart thru the seed: A#n us from the hand-over's stamp ..." against the count.
- Where a restart goes thru the bootloader the line says why there was no jump to the seed and why not the kernel's own kept copy.

### The bridge

- `ferros-bridge reload <kernel.elf | kernel.signed> [--key <secret .key.vsf>] [--pub <public key>]` (no `--key`: the path in `FERROS_SEED_KEY`). In order, each step's time printed:
  0. `KERNEL Read [1]`: the device says whether a restart asked for now is a jump to the seed onto its one vault (status 1 yes, 2 no with the reason). A no, a kernel from before the question, or a production build: refused in words, nothing sent, nothing changed, the older commands named.
  1. The image sent and staged (RELOAD's Write).
  2. Stored (KERNEL's Exec, the `kernel` verb's path and every check of it).
  3. The restart asked (REBOOT's Exec).
  4. The device attached again (the host's attach event, begun before step 3; 2^6 s at most).
  5. `KERNEL Read [2]`: the running kernel's image hash and standing, typed, held to the kernel sent; then `kernel status`, which is also the host's proof the new kernel waits for.
- `ferros-bridge ram-reload <kernel>`: what `reload` was. Development kernels only; a production kernel has no such door.
- `ferros-bridge reboot`: the device is asked which way it goes and its words are printed, then the restart is sent whatever it says. `reboot fastboot`, `diag android` and `diag "android here"` are as they were.

### Host-checked

- ferros-bridge's tests (22 passing): the typed answer held to the kernel sent (the sent kernel as the active one is the only yes; the kernel before, another kernel, a refusal in words, a short answer and none are each a no in their own words), and the restart question's own status.
- Built: the kernel (release) for development and `FERROS_PRODUCTION`, the hv plain and with `FERROS_HV_CORE=1 FERROS_HV_UFS=1`, the seed, the bridge.
- **No jump to the seed from a running kernel has been made.** The watchdog's sum is from the seed's measured stages and the kernel's measured boot, not from a measured restart.

### To be run on a device, in order

A development Pro whose slots hold the seed's gate (built by tools/husky-hv.sh after 2026-12-11, so the hv keeps the seed and the gate sets its bit) and whose vault holds an active, proven kernel built after this.

0. `ferros-bridge diag boot`: the last two lines. Expect "entered cold: the bootloader, the hv's gate, then the seed" and the seed's timeline ending in G#5EED_0006. Stop if the stage word is anything else: the kernel will not jump to the seed, and says why.
1. `ferros-bridge kernel status`: "active kernel ... proven", "this kernel (...) is the active one, proven".
2. `ferros-bridge reboot`: it prints "restart: thru the seed: ...". The device comes back with no bootloader screen. `ferros-bridge diag boot` then says "entered by a restart thru the seed: ..." and a new timeline with G#27 in it (the flash found powered); `diag log` has "restart: this boot is a restart thru the seed: A#n us ... against a count of A#4096 ticks". **Stop if the device came back thru the bootloader** (the bootloader's screen, about 40 s): the watchdog ended the jump; the stage word and the pstore line say where.
3. The same by power + volume up.
4. `ferros-bridge reload <new kernel> --key <key>`: steps 0 to 5 with their times; expect "the seed started the kernel just sent; it is unproven ..." and, from `kernel status`, "this answer was the proof it waited for" or "... when the boot's own proofs are in".
5. `ferros-bridge kernel status` again: "proven".
6. **The fall back.** `ferros-bridge kernel <another kernel> --key <key>` (stored, not restarted), then power + volume up twice without asking `kernel status` in between. The first restart starts the new kernel (the seed's line "marked tried"); it is not asked, so it stays unproven. The second: the seed's line "a boot before this one tried kernel", and `kernel status` says "this kernel (...) is the one before". This is the path that reads two kernels inside the 5.46 s.
7. `ferros-bridge ram-reload <kernel>`, then `ferros-bridge reboot`: the restart is still thru the seed and starts the vault's kernel, not the one from RAM.
8. `ferros-bridge reboot fastboot`: fastboot, as before.

Stop and keep the device as it is where: a restart ends in fastboot with no word asked (the seed halted: G#5EED_00F1, F2, F3 or FF in the stage word, and the gate sent that boot there once); the bootloader's screen appears after a plain restart; `kernel status` names a kernel that was neither sent nor the one before.

### What can go wrong, and what holds it

- **The seed or the new kernel hangs after the jump:** the watchdog, armed throughout, resets in at most 5.46 s; the bootloader starts the slot's gate and seed from the flash. Nothing was written by the restart.
- **The seed finds no kernel it may start** (both tried, or neither signed): it halts with F3, the watchdog resets, the gate sends that one boot to fastboot, and the boot after starts the seed again. The vault is not written by any of this but for the try-once mark.
- **The seed's copy lies inside the kernel's old framebuffer** (G#8408_0000, in G#8400_0000 to G#8600_0000). The kernel stops every process and denies the bus masters before the stub; a write that still landed there would corrupt the running seed. The seed's self-check covers the copy before it trusts it (F1), and its vectors say G#5EED_DEAD on a fault; both end in the watchdog's reset.
- **A kernel bigger than today's** lengthens the seed's read: the count is 5.46 s against 2.12 s worst today.
- **The install is cut by power:** the engine's own guarantee, host-tested: the old kernel or the new, whole.
- **A vault that cannot be read after a restart:** the restart itself writes nothing to the flash; the seed writes only the root entry's mark. The rail is cut and the link brought up whole by the seed, as at a cold boot with the rail found on.

### The choices made, for the owner to confirm

0. **2^12 ticks, by one write before the stub**, in place of the seed feeding the watchdogs. The seed is unchanged. A seed that feeds would bound each stage on its own.
1. **The hv's jump from Android arms 2^12 ticks too**, where the owner's 2026-11-05 tuning had brought it to 750.
2. **The cable's and the fleet's restart still go thru the bootloader** where a boot slot was written or switched this session or a recovery request waits, as the kernel's own kept copy does. The chord's restart checks neither, as before.
3. **"FERROSK1":** an hv built before today keeps nothing a kernel built after today takes. akita's hv must be rebuilt with its kernel, or its chord restart goes thru the bootloader.
4. **A production hv's gate answers 7**, the kernel's own answer for a restart. A kernel started cold by such a gate takes the jumped path; the hand-over stamp tells the two apart in the words only. Not changed here.
5. **No sync before the jump:** nothing acknowledged is unflushed, and a shutdown step in the restart is what the killswitch rule refuses.
6. **CLAUDE.md's build lines** still give `ferros-bridge -- reload <kernel>` with no key; with `FERROS_SEED_KEY` set it is the new reload, without it the bridge asks for a key.

## Run on husky, 2026-12-11: the boot from the slots is the gate, the seed, the vault's kernel

Everything in "A kernel update is a vault write" and "A restart is a jump to the seed" above has now run on the Pro, and both boot slots hold the hv's gate with the signed seed packed in (kept as /mnt/Harbor/Android/husky/images/seed_forge_047c3f92_dirty_5f20649d.img; slot a written and booted first, slot b after). No kernel is in a slot. The bring-up key was retired the same day (owner: "Retire the bringup key please."): a development seed key was made with `ferros-mkimg keygen`, the kernel (8F3146FA7B767212, unchanged) signed with it into a new host-made vault (`ferros-onevault-image make`, flashed to the ferros partition, which emptied the store), the seed signed with it and packed in the gate, the gate started once from RAM so the kernel proved itself, the development programs stored again from their kept capsules, and both slots written (kept as /mnt/Harbor/Android/husky/images/seed_forge_4a293936_dirty_19fef7ba.img). The seed in the slots no longer takes anything the bring-up key signed, the earlier kept image seed_forge_047c3f92_dirty_5f20649d.img among it. One thing met on the way: a wish for fastboot kept by a jumped session is taken by the next kernel that boots, and when a seed in the slots halts in between (here the older seed, on the new vault's kernel) no boot is counted, so the first boot from the new slot took the wish and went to fastboot once more; `fastboot reboot` after it was a plain boot.

- **A kernel update.** `ferros-bridge kernel` could not send the flat image whole (6753672 bytes, 4263304 of them zeros at its end, against 6 MiB a command and a staging slot of 5767168 bytes): the bridge now sends up to the last byte that is not zero (2412901 bytes) and the kernel builds the whole image on its heap (commit 047c3f92). Sent and staged in 169 to 175 ms; installed in 92 to 151 ms under the vault's lock, the plow moving 1723 to 1725 blocks; the kernel's heap peaked at 16226068 of 23068672 bytes.
- **Cold, the seed started by `fastboot boot` of the gate** (nothing in a slot): 852 to 872 ms from the seed's first stage to its jump, the flash found off, the UFS link up in about 40 ms and the kernel read and verified in 784 to 804 ms.
- **Cold, from a slot:** 365 ms from the seed's first stage to its jump (link up by +52 ms, the kernel read and verified by +365 ms), the flash found off; the kernel read the seed's page 272 ms after. `diag boot`: "entered cold: the bootloader, the hv's gate, then the seed". Why the read is 313 ms from a slot and about 800 ms after `fastboot boot` is not known.
- **A restart thru the seed** (`ferros-bridge reboot`): the seed's stages 152 to 238 ms with the flash found powered and cut first (stage G#27); 530728 us from the old kernel's last watchdog pet to the new kernel's first, against the count of 4096 ticks (5.46 s); the device on USB again 2.7 s after the command.
- **`ferros-bridge reload`** end to end 1656 ms: send and store 227 ms, the device attached again 1364 ms after the restart was asked, then the typed answer and `kernel status`.
- **The fall back.** A second kernel (DC14BAB6E680A8D2) was installed and left unproven on purpose: the first restart ran it, marked tried; the second restart, with no proof made, started the kernel before (8F3146FA7B767212). The root entry's mark still names DC14BAB6E680A8D2.
- **The door to fastboot from a jumped session** did not open while the slots held the older kernel, and this cost the first try at the slots: a session entered by a jump keeps the wish in the vault and makes a plain reset (service.rs, the REBOOT Exec), and the slots' older kernel, on the older store, never read it, so the device came up in that older ferros. Read in the flash log: "reboot fastboot: a jumped session, the wish kept in the vault for the next boot, then a plain reset" (b102), then "a wish for mode G#FC from b102 dropped (this is b104)". With the seed in the slots the cold boot is the vault's kernel on the same store and takes the wish: run after the slots were written, fastboot 69 s after the command (b107 kept it, b108 "resetting into it from this cold boot"). From a cold session the door is the EL3 stamp and the watchdogs, as before.
- **Not explained:** the seed's SError word reads G#FFFDFFFFFFFFFFFD on a cold boot (G#FFFFFFFFFFFFFFF1 was read after a restart), not zero. The seed's text lines have not been decoded.

Still open from the lists above: the flash log as ledger values (stage 5), and the remaining fixed regions. The kernel adopting the seed's UFS link (C3; the owner, 2026-12-11: "adopt the USF, don't see why not") is built and not run on a device, next.

## The kernel adopts the seed's UFS link, as built (2026-12-11)

**Built, not run on a device.** kernel/src/cold_ufs.rs `bring_up`, `adopt_seed`, `path_line`; kernel/src/platform.rs `seed_handed_over`; crates/hal/src/ufs.rs `list_state`, `own_lists`, `adopt_lists`, `nop_within`. The seed and the hv are not changed.

### What was there before

- The kernel's bring-up already adopted a link it found up, by one rule made for a reload into RAM: not a jump (the gate's answer 6 or 7), the rail on, HCE and the four ready bits of HCS set. Then the transfer list rebased and block 0 read. Nothing else was checked, the task management list's base was left where it pointed, and no line said which path ran.
- So a cold boot thru a development gate and the seed took that path (by the code; no log line of the 2026-12-11 run says it), with the task management list's base still in the seed's memory.
- Every entry the gate answers 7 for cut the rail and brought the link up cold a second time: a restart thru the seed, and every boot under a production hv's gate. So did a jump from Android thru the seed (answer 6). In each the seed had already cut the rail itself (its stage G#27) or found it off, and brought the link up from nothing.

### What the seed leaves, against what the kernel needs

The seed's bring-up is seed/src/cold.rs `bring_up`: the same `full_init` (crates/hal/src/ufs.rs) the kernel's cold path runs, then single commands, each waited for.

| | The seed leaves | The kernel needs | The adoption |
|---|---|---|---|
| The rail (gpp0-1) | on (cold.rs, the write before its 1/256 s settle) | on | read, held to on |
| The host controller | enabled, never reset after `full_init` (HCE 1) | enabled | read, held to HCE bit 0 |
| HCS | device present, both lists ready, UIC ready | the same | read, held to its low four bits |
| The link | HS-G4, series B, FAST mode both ways, the lanes the link found (`full_init` steps 15 and 16). `full_init` goes on at PWM-G1 when the power mode change fails, and the seed takes that as up (cold.rs: a failure is a failed step with a failed NOP) | the fast mode: an adopted slow link would stay slow all session | PA_PWRMODE, PA_TXGEAR, PA_RXGEAR read by DME_GET, held to G#11, 4, 4; PA_HSSERIES read and said |
| Hibernate | never: the seed has no idle path, and nothing in it calls `h8_enter_if_idle` | awake, as the kernel's own statics say at entry (`H8_ON` false) | none needed; the NOP proves an awake link |
| The transfer request list | based in the seed's `.bss.dma.ufs`, running, its doorbell empty (every command is waited for) | based in the kernel's own | both doorbells read, held to empty; stopped, rebased, started |
| The task management list | based in the seed's memory, running, never rung | based in the kernel's own (never rung there either) | the same stop, rebase, start |
| Interrupt status and enables | IS as the last command left it; IE G#470 (`full_init`), no line unmasked at the GIC by the seed | the same: the kernel's driver waits on IS itself | IS read, held to no fatal bit (A#11, A#16, A#17, A#18), then cleared whole; IE read and said, not written |
| The vendor block | as `full_init` wrote it: PRDT entry sizes, the nexus words, FORCE_HCS G#DC0, the forced clock stops clear, the refclk and reset pins muxed | the same values, from the same function | not written |
| The device | fDeviceInit done; LU 0's power-on UNIT ATTENTION taken by the seed's reads of block 0; the other LUs' still waiting, as after the kernel's own cold path | the same | block 0 read, up to four tries as the cold path |
| The device's write cache | flushed: the seed's one write (the try-once mark) ends in SYNCHRONIZE CACHE (cold.rs `Writes::flush`) | nothing unflushed it does not know of | none needed |
| Power-on write protect (fPowerOnWPEn) | not set by the seed; clear after the seed's or the bootloader's power cycle | set, on a boot whose `x0` is a device tree and whose store opened | main.rs sets it after the vault opens, whichever path brought the link up: unchanged |
| The device's descriptors and geometry | not read | not read at boot either: the partition is found by its GPT name (ufs_device.rs `locate`), and `diag` reads descriptors when asked | none |
| The DMA made non-coherent (sysreg +G#710) | written | written | written again, the same bits |
| The HSI2 S2MPU | on, VID 0 admitted to the seed's UFS pages alone | the kernel's UFS pages and its DMA pool | the kernel's own fence written first (s2mpu.rs `fence`), with both doorbells empty |
| The PRDT stride | not learned (the seed moves a block a command) | learned by the kernel's own probe later (`probe_prdt_stride`) | none |

**The lists move with no host reset.** UFSHCI lets a list's base be written while its run-stop bit is 0, and a list be stopped while its doorbell is empty. The transfer list's move is `init_transfer_list`, which has run on the Pro at every reload into RAM and at every cold boot thru the seed so far. The task management list's move on a live link has not run on a device: `full_init` writes that base once, after a host reset. If this controller does not take it (a run-stop bit or a base reads back other than written), the adoption is refused and says so, and the answer is then a host reset, which is the cold path.

### The steps

`bring_up`, where `seed_handed_over` says the seed's jump entered this very kernel: the stage word G#5EED_0006 whole, not a reload into RAM, not a restart from the kernel's own kept copy. Those two still read the word the session's seed left, and find the link of the kernel before them, which may be in hibernate; they take the older rule as before.

0. The kernel's fence for HSI2, and the non-coherent DMA bits: as on every path.
1. Read, nothing written: gpp0's DAT, HCE, HCS, IS, IE, both lists' bases, doorbells and run-stop bits. The rail on, HCE set, the four ready bits, both doorbells empty, no fatal bit in IS.
2. The power mode and both gears by DME_GET, as `diag "ufs link"` reads them on a running link.
3. Both lists stopped, rebased to the kernel's memory, IS cleared, both started; then read back: the run-stop bits 0 after the stop, the bases as written, the run-stop bits 1, HCS still ready.
4. The watchdogs fed, then a NOP OUT on the kernel's list with a deadline of 128 ms. It proves the controller fetches the kernel's descriptor thru the kernel's fence and the device answers.
5. The watchdogs fed, then block 0 of LU 0 read as the protective MBR.

The first check that fails is the refusal. Nothing is adopted in part: the rail is cut for 1/64 s and the cold path runs (`full_init` over a live link with no cut lost a command minutes later, 2026-10-23). A boot started with no seed (the rescue gate, `ram-reload`, the kernel's own kept copy, a gate that packs a kernel) takes the paths it took.

Not changed: the vault's open, the partition's search, the power-on write protect, the slot's mark, the link's hibernate on idle.

### What the kernel says

- One line in the flash log at every boot, right after "flash log init", and the same line as the last of `diag boot`:
  - "ufs: the seed's link adopted, no reset and no cut, the lists moved to this kernel's memory: A#n us for the fence, the checks, the move, the NOP and block 0's read; as read: ..." with every word read;
  - "ufs: the seed's link NOT adopted: <the check that failed> ...; the rail cut for 1/64 s and the link brought up cold, A#n us in all; as read: ...";
  - or which of the paths with no seed ran, and its time.
- The pstore console, before the flash log is up: "ferros: UFS: the seed started this kernel: adopting its link", then "the seed's link adopted" or "NOT adopted: ...". A reset between the two names the adoption as where the boot stopped.
- The exit report (`diag`), beside COLD_UFS_MS and COLD_VAULT_MS, in hex as they are: UFS_PATH (0 cold, 1 the seed's link adopted, 2 refused then cold, 3 the link of the kernel before adopted, 4 a jump with no seed, cut then cold, 5 a link found up that did not answer), UFS_ADOPT_REFUSED (0, or the check: 1 the rail, 2 HCE, 3 HCS, 4 a doorbell, 5 a fatal IS bit, 6 the power mode or gears, 7 the lists' move, 8 the NOP, 9 block 0), UFS_ADOPT_US, UFS_BRING_UP_US.

### What it should save, to be measured

- A restart thru the seed, a boot under a production hv's gate, a jump from Android thru the seed: the kernel's own cut (1/64 s), its settle (4 ms) and its `full_init` (the seed's whole flash stage is 47 to 52 ms; the kernel's own is not on record apart from "45 ms" at the jump), about 65 ms, less the adoption's own cost (four DME_GETs, a NOP, one read).
- A cold boot thru a development gate: nothing, or a little less than nothing. It adopted already; it now also reads the link's mode and sends a NOP.
- The seed's own cut and bring-up on a restart are not touched by this (below).

### To be run on the Pro, in order

0. Cold from a slot. `ferros-bridge diag boot`: the last line reads "ufs: the seed's link adopted ...". In it: power mode G#11, gears G#4 G#4, the first pair of bases (the seed's, in G#84xx_xxxx) differing from the pair after "the move" (the kernel's), "run bits after the stop G#0 G#0", "run bits G#1 G#1", NOP G#2000, block 0 G#0. `ferros-bridge diag`: UFS_PATH=1, UFS_ADOPT_REFUSED=0, COLD_UFS_MS and UFS_BRING_UP_US against the boots before; UFS_POWER_ON_WP=1.
1. **Stop if the line says "NOT adopted":** it names the check and holds every word read. Check 7 (the lists' move) is the answer to whether this controller rebases its task management list on a live link.
2. `ferros-bridge diag "ufs link"`: tx and rx gear A#4, power mode G#11, as before this change.
3. Leave it idle a minute, then `ferros-bridge diag "ufs h8"`: entries and exits counting, failures 0, lost commands 0. The link's first hibernate after an adoption is here. Again after ten minutes of use: lost commands still 0 (the 2026-10-23 failure showed minutes in).
4. `ferros-bridge reboot` (a restart thru the seed). `diag boot`: "entered by a restart thru the seed", the seed's timeline with G#27, and "ufs: the seed's link adopted ...". `diag log`: the pet-to-pet line against 530728 us of 2026-12-11. `diag`: UFS_PATH=1, UFS_POWER_ON_WP_BEFORE=0 (the seed's cut cleared the flag), UFS_POWER_ON_WP=1.
5. `ferros-bridge ram-reload <kernel>`: "ufs: no seed handed this kernel its link: the link of the kernel before adopted" (UFS_PATH=3), as it always did.
6. `ferros-bridge kernel status` and a stow or a `kernel` install after each of 0 and 4: the vault reads and writes on the adopted link.

If a boot stops in the adoption (a lost read is waited 4 s, past the watchdog's second), the reset goes thru the bootloader, and the pstore console of that boot ends on "adopting its link".

### The other direction, for the owner: the seed adopting the kernel's link at a restart

Today the kernel hands over with the rail on, and the seed cuts it for 1/64 s and brings the link up from nothing (its stage G#27). Not changed here.

- **What it would take.**
  - In the seed (seed/src/cold.rs, about forty lines on the HAL's `list_state` and `adopt_lists`): the same reads, the same move to the seed's lists, a NOP, block 0. So a new seed, signed, written to both slots.
  - A word from the kernel that the link is ferros's own, since the rail alone cannot tell a kernel's link from Android's at the hv's jump, and Android's is never adopted (the jump is a killswitch). The hand-over stamp's kind `S` is such a word; the seed reads nothing of the kind today.
  - In the kernel's hand-over (restart.rs `restart_from`): the link out of hibernate first (the seed's HAL assumes an awake link), every core's UFS work ended with nothing in a doorbell, and the eight queued slots of `run_queued` quiet.
- **What it would save.** The seed's cut (15.6 ms), its settle (3.9 ms) and its `full_init` (about 40 ms): about 60 ms of a restart measured at 531 ms pet to pet, with the seed's read and check of the kernel, the larger part, unchanged.
- **What it would cost.**
  - The cut is what makes a restart a clean start for the flash: the device is power cycled, so nothing a misbehaving kernel left in the controller or the device survives (a stuck command, a vendor word, the inline crypto configuration, a power mode). With adoption the trust anchor runs on a controller state it did not make, and checks only the words it reads.
  - fPowerOnWPEn would stay set across a restart, where today the seed's cut clears it and the next kernel sets it again. That is tighter, not looser, but it is a change: the bootloader's LUs would stay read-only until a real reset.
  - A restart is also how a session with a sick link recovers; an adopting seed would need the cut as its refusal path anyway.
- **The choices:** (a) leave the cut, as built; (b) the seed adopts on the kernel's word, with the cut as its refusal path, in the next seed that is signed for another reason; (c) the same, and the kernel's word carried in the seed's report block. This document's writer would take (a): 60 ms against a new seed in both slots and a weaker clean start.

### Found on the way

- `seed_started` is true for the whole session, so a kernel restarted from the kernel's own kept copy with no hv, or reloaded into RAM, reads the seed's word too. Anything that means "the seed just ran" must ask `seed_handed_over`.
- The reload rule's fall thru is still there: a link found up with no seed and no jump that does not answer gets `full_init` with no cut, the case measured to lose a command minutes later. It now has its own line (UFS_PATH=5). Not changed, since no path of today's boot reaches it; a cut there is one line.
- The seed is not changed in source, and its instructions are the same, but two of the HAL's functions change places in its image (the HAL gained functions the seed does not call): a seed built after this is other bytes of the same length, and is signed again as every build is. The seed in the slots is untouched.
- A lost command in the adoption's block 0 read, or in any path's, is waited 4 s by the HAL, past the watchdog's second: it ends in a reset, not a line. Only the NOP has a deadline of its own here.


## The engine's lazy migrating open and extents in the tract, as built (2026-12-10)

Built in manifestus and host-tested there; **ferros does not use either yet** (the vault process still opens the host profile and keeps its clips in the area beside the vault, payloads/vault `CLIPS_AREA`), and neither has run on a device.

- **The lazy open of the migrating profile** (`Vault::open_migrating_lazy`, manifestus 1101d01): the root ring, the head, an unfinished move and the held residences are dealt with before it returns; the walk that finds what is live is the caller's to step (`settle_step`), and every write finishes it first. Same guarantees as `open_migrating`, tested with the power cut at every write (manifestus tests/migrating_lazy.rs).
- **Extents in the tract** (manifestus src/vault/extents.rs, tests/tract_extent.rs), **mirrored only**: `extent_reserve(name, owner, blocks, now)`, `extent_write(name, at_block, blocks)`, `extent_read`, `extent_seal(name, bytes, hash, now)`, `extent_remove`, `extent_remove_owner`, `extent`, `extents`, `extent_room`, `extent_blocks`, `extent_tend`. The calls take what the vault process's handler takes of the old table today (a name, an owner tag, a block inside the extent, a length and a BLAKE3 at the seal).
- **How it differs from section 2's plan,** each for the owner to confirm:
  0. **The reap respects an extent, it does not move it.** An extent's run is a held run of the tract, as a spine residence is: the plow steps over it and the reap passes over it unread. Section 2 has the reap move a clip as a run with its BLAKE3 checked on the move. Held, a standing extent's blocks are never rewritten (no wear spent on moving gigabytes, and nothing reads a writer's raw bytes as if they were the vault's blocks), but they are not wear-rotated either, and the room between long-lived extents is in pieces: a reservation needs one run of consecutive blocks.
     - **Decided 2026-12-27, the owner: the reap moves it.** "We do need the plow to rotate everything otherwise we'll end up with a fragmentation nightmare." So section 2 stands: a sealed clip is moved as a run at the plow, read back and compared, its BLAKE3 checked once on the move. A clip still being recorded is held until its seal. The plow stops at it until then (the owner, the same day: "I think the plow reaching an active clip could be stopped until it's done."); it must also be killswitch ready ("and it has to be killswitch ready"): a power cut at any write leaves a state a committed leaf describes, with no shutdown step. The move of a standing extent is not built (item 4).
     - **The move is in place when the clip is larger than the free room** (the owner, the same day: "if we have a 100GB clip and 110GB free we'll need to rotate it in place so it will have a moving gap until it's all shifted. likely 10GB ish chunks."). The clip shifts a piece at a time into the free room ahead of it, and the room it leaves is the gap the next piece moves into. A piece is as large as the free room is at that moment, not a set size.
     - **What that asks of the leaf (not designed yet, a design owed):** while a clip is part moved it is not one run, so its leaf names more than one run, or one run and where the gap stands. Each piece is written, read back and compared, the leaf committed with the new place, and only then is the piece's old room given up, so a power cut at any write leaves every byte of the clip in a place a committed leaf names. The built leaf (`manifestus.raw`) holds one run.
     - **Settled with the owner the same day** (asked as a list, answered "The rest of your items are the way I'd build them"): the rollback fence holds for a shifted piece too, so a vacated piece is not written over until every generation the fence covers names the new place, and a rollback never finds a hole; the leaf stays a schema of its own and names a list of runs; a removed clip's blocks wait for the fence (item 2). The order of work: the reap's move with the in-place shift (manifestus, host tested with the power cut at every write), then the vault process's clips onto tract extents, then the one-copy split write.
     - **Open, the owner's ("Tricky design choice"):** how a recording takes its room. One run reserved up front holds the free room against every other writer until the seal; a clip grown at the plow as it is written is cut into pieces by every small write that lands meanwhile.
  1. **The leaf is a schema of its own** (`manifestus.raw`: key, name, owner, one run, length, BLAKE3 once sealed, time), not an extent leaf with one more field: an extent leaf's runs name furrows, sealed block by block, and these name raw blocks.
  2. **A removed extent's run waits for the rollback fence.** Its leaf becomes a tombstone and the run stays held until every generation the fence covers has the removal (the head nine generations past the one the removal was written for); then the next write's commit gives it back. The same for the tail a seal cuts off.
  3. **A reserve may reap, commit and grow** the tract to find its run, and says `TractFull` when it cannot.
  4. **Not built:** the one-copy split write, the split field, the per-ring read (section 2); raw NAND for extents (a run is not erased before it is written); a move of a standing extent.
- **For the kernel's grant** (`extent_give(first, blocks)`): a tract extent's `first` is a tract position, so its device blocks are `tract_base() + first` on each copy.

## Clips in the tract: the two-ended write and the clip's move (design, 2026-12-27; not built)

The owner's decisions of 2026-12-27, in his words:
- "Hardcoding a section for clips is not a good idea."
- "We do need the plow to rotate everything otherwise we'll end up with a fragmentation nightmare."
- "if we have a 100GB clip and 110GB free we'll need to rotate it in place so it will have a moving gap until it's all shifted."
- "and it has to be killswitch ready."
- "I think the plow reaching an active clip could be stopped until it's done."
- Of the two-ended write: "that was an idea I just had too". Of a second clip opened while one records: "Refuse with a clear line."

What started it: husky, 2026-12-27. The old clips area's table said 48 GiB, the kernel's window onto it had been 12 GiB since 2026-12-10, the hold offered 47.9 GiB, and a four hour recording stopped at 71 minutes with nothing said.

This section replaces the as-built behaviour of "The engine's lazy migrating open and extents in the tract" where the two differ (the reap stepping over an extent, one run a leaf, the whole run reserved up front).

### 0. The two ends

The clean stretch of the tract runs from the plow forward to the fence limit (the last FENCE_K generations still name blocks past it).
- **The front** is the plow. While a clip is open it belongs to the clip, which grows forward from it as one run.
- **The back** is the fence limit. While a clip is open every other append (values, leaves, the index, a commit's own blocks) is placed there, each one below the last, its own blocks in rising order.
- **How the engine sees a back write:** the reap cursor steps back by the write's blocks and the write lands in the room that reopens. The clean stretch is still exactly plow to reap at every instant, so the lap guard and the clean invariant hold unchanged, and a vault opened after a cut derives the same edge from what is live (`derive_reap`).
- **The fence:** a generation written during a recording records the lowered reap, so the fence limit follows the back down. Nothing below the old fence limit is named by any restorable generation, so a write from either end is safe under a rollback to any of them.
- **The meet:** the two ends meet only when the vault is full. A back write that would pass the clip's claim is refused (`TractFull`). A clip's claim that would pass the back, or enter the put reserve (the sixteenth kept so a full vault can still remove), is refused, and the recording ends and is sealed with what it has, saying so.
- **No reap while a clip is open.** The first thing it would meet is the values just written at the back. The clean stretch only shrinks during a recording.
- **One open clip.** A second open is refused: "a clip is already being recorded".

### 1. A clip's life

- **Open:** the clip takes the plow (on an erase block's edge), claims its first step, and its leaf is committed: the name, the owner, the run, open. The run is held from that moment.
- **Grow:** the leaf names blocks before bytes land in them, so a cut never leaves written bytes outside a committed leaf. The recorder asks for the next step before it needs it (a call, not a poll), the claim grows by a step in one commit, and the kernel's grant grows with it. The recorder writes straight to the flash inside the claim; the vault is not in the path of the bytes.
- **Seal:** after the cache flush, the leaf is committed with the length and the BLAKE3. The plow moves to the clip's end. The unused part of the last step becomes a tombstoned run that waits for the fence, as a removed clip's does. Appends go back to the plow and the reap runs again.
- **Found open after a cut:** as today's recoverer does: the frame chain is walked, the last frames' samples checked, the closing generation written, the clip sealed there.
- **The recording space the hold reports:** the clean stretch under the fence, less the put reserve. It is read at the moment it is asked for and both ends lower it.

### 2. The reap meets a sealed clip

The plow rotates everything. A sealed clip's run is no longer passed over: when the reap reaches it, the clip moves. (A spine residence stays held as before. An open clip stops the reap, section 0.)

- **A piece** is as many of the clip's next blocks as the clean stretch takes at that moment (less the room a commit and the reap's own window need). A clip smaller than the room moves in one piece.
- **One piece, in order:** read the piece from the clip's old place; append it at the plow as a held run; read it back and compare; commit the leaf, which now names the piece's new run. In cursor terms the reap retires the piece's blocks and the plow appends them, so the clean stretch is the same size after as before: the gap has moved on by one piece.
- **The fence for the room a piece left:** it is not written over until every generation the fence covers names the piece's new place. The engine slides the fence with heartbeat commits (as a commit already may), so a piece costs its copy and about FENCE_K small commits. A rollback to any covered generation finds every byte where that generation's leaf says.
- **The leaf names a list of runs,** in the clip's own order. Between two pieces other appends land at the plow as usual, so a clip moved in pieces can end in as many runs as it had pieces. A later move into room larger than the clip joins them again.
- **No hash of the whole clip, and none checked on the move** (the owner, 2026-12-27: "for RAW video I think we just inform the user that it's not checked or duped so you get what you get, otherwise it gets really spendy"). The hash a clip's leaf carries is of its closing generation alone, as the recorder's seal and the vault's recoverer record it today; the engine does not read frames. A move's proof is its own read back and compare, a piece at a time: the copy is what was read. Each frame carries its own hash in the clip's chain, and whoever reads the clip checks those.
- **The person is told:** RAW video is one copy and unchecked by the vault. Where it is said (the recorder's page, the item's card) is not designed yet.
- **A cut at any write:** the leaf of the head generation names, for every block of the clip, a place that holds it. A piece appended but not committed is clean space again at the next open. The move goes on from the leaf.
- **Reads during a move** go by the committed leaf's runs.

### 3. What changes in manifestus

0. Appends placed at the back while a clip is open, and every use of the reap cursor audited for the step back (the spine entry's checks, the fence, the open's derivation, the grow).
1. `manifestus.raw`: a list of runs; open, sealed; no reader kept for the one-run form (nothing on a device holds one).
2. Open, grow by a step, seal; the second open's refusal; the meet's refusals.
3. The reap's move of a sealed extent, by pieces, with the fence's wait.
4. Tests, each with the power cut at every write and a rollback to every covered generation: open, grow, a back write, the meet, seal, a whole move, a move in pieces, a move resumed.

Then ferros: the vault process's clips on these calls, the old area, its table and the kernel's `clips` window gone, the kernel's grant by tract position on both halves.

### 4. One copy, block by block (the owner, 2026-12-27)

Asked whether the one-copy write goes in from the start or after a mirrored first cut: "interleve maybe so the first vault carries even numbered blocks and second carries odd number? Whatever you think". It goes in from the start, his way, and it replaces section 2's split by halves of the clip:
- A clip's block 2k is at position k of half 0 and its block 2k + 1 at position k of half 1. A clip of n blocks takes ceil(n / 2) positions.
- Why this and not the first half of the clip on one ring and the rest on the other: a clip grows, and its middle is not known until its seal. Block by block, both halves fill at the same rate, a claim is the same positions on both, and the leaf needs no split point: its schema says the runs are one copy, interleaved.
- A write of blocks becomes two runs, one a half; a read the same. A clip never has a mirrored form, so there is nothing to migrate.
- The clip's move (section 2 above) reads each half's blocks from that half and writes them to the same half at the plow, read back and compared.
- A lost half loses every clip whole (by halves it would have kept each clip's first half): the price of one copy, stated.

Also settled that day:
- The claim's step starts at one erase block and doubles whenever more than half of it was used by the time its commit landed ("acceptable").
- A clip moved in pieces may end in several runs ("runs, yes").
- The put reserve stays out of the recording space ("Agreed").

### 5. Not in this design

- Raw NAND: the back steps down an erase block at a time and fills each forward, and a clip's run is erased before it is written. Not built for extents.

## Open, the owner's

What the decisions above do not settle and the specs do not say. Nothing below is in the specs as fact.

0. **The "try once" flag:** ANSWERED 2026-12-10 (the owner: "add the try once mark") and built: a root ring entry naming the kernel tried. "The try-once mark, as built" below has it, with the choices left for the owner to confirm.
1. **What proves a kernel,** and what records the proof where the seed can read it (the three proofs of BOOT.md "The slot proves itself", or others). Built with the three proofs and the engine's `prove_kernel` as the smallest choice ("The kernel opens the one vault, as built"); the owner's answer is still wanted.
2. **K, the fence depth:** whether the engine's 4 is the owner's choice or a placeholder.
3. **The spine entry's new fields:** their names and forms for the kernel's runs and for the second kernel; how `active_slot` and the try-once flag relate; how the kernel's byte length is given (a size beside the runs, or a hash over whole blocks); whether a kernel's extent also carries SEED.md's signature document.
4. **How the reserved next residence is recorded** (a field of the root entry, or a reservation inside the vault), so that it survives a crash and the plow never writes into it.
5. **What the reap does when its window reaches the spine's current residence or the reserved one** (a migration then, or the residence stepped over).
6. **R, the rotations per residence:** RING.md says R ≈ P/E for raw NAND; the Pro's value on managed flash is not given.
7. **The Pro's root ring size in blocks** ("the smallest size serves"): the seed is built with the number.
8. **What tract positions count from:** the first block of the half (the root ring's blocks never being positions) or the first block after the root ring; and the same for the root entry's `at` and `was`.
9. **The root ring's block change, written out as steps,** and the rule for a ring of more than two erase blocks. ("One block always holds the newest entry intact" implies the new entry is verified in the other block before the first is erased; the specs state only the invariant.)
10. **Whether the seed reads both copies of the root ring and of the spine on every boot,** the higher generation winning (RING.md's read protocol), or the second copy only when the first fails (the boot read path's rule: the mirror only on a failure).
11. **A kernel that fails verification on both halves:** the seed halts (SEED.md, as before), or goes to the kernel before.
12. **Key rotation with the kernel in the vault:** which kernel each slot's seed starts while the two slots hold seeds of different keys.
13. **A kernel rollback floor** kept in the spine, which the seed would refuse to go below (FLASHER.md "(c)" lists it as needed; not among the decisions).
14. **Who writes the first genesis** (the install tool or door, or a kernel a development gate carries), since the seed can start only a kernel that is already in a vault.
15. **Where a restart finds the seed to jump to** (a copy kept in RAM from the boot, or read again from the boot slot), and what becomes of the kernel's own kept copy (BOOT.md, d482c79a).
    Under an hv it is the hv's kept copy ("A restart is a jump to the seed, as built"). On a bare production boot, where the slot's image is the seed alone and there is no hv, nothing keeps the seed yet: the kernel's own kept copy would have to become a kept seed. Open.
16. **Whether the kernel adopts the UFS link the seed brought up** or brings it up again. ANSWERED 2026-12-11 (the owner: "adopt the UFS, don't see why not") and built, not run on a device: "The kernel adopts the seed's UFS link, as built". Whether the seed adopts the kernel's link at a restart is open, the choices there.
17. **The seed's heap as built** (64 KiB, for the vsf crate's parsers) against "no allocator": the seed reads root and spine entries, which are VSF documents.
18. **A device with a second medium (an SD card):** its layout under the two-halves design is not specified; no such target exists.
19. **To measure, not to decide:**
    - whether the bootloader falls back when a slot marked good fails verification;
    - whether the bootloader runs an image as small as the seed alone (BOOT.md "Tensor G3 ABL facts": a 12 KB image was decompressed and never ran, 2026-03-31, the threshold unknown);
    - how long the seed runs with the UFS link brought up cold;
    - raw NAND's erase-block size, bad blocks and ECC: no such target exists yet.
