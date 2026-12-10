# RING — ferros Ring Specification
**Version:** Zila (1)
**Author:** Nick Spiker
**Principle:** The ring is the index. Binary search finds the head. VSF is the format.
**Revised 2026-12-10** (owner: "do the rewrite to match"): the one-vault layout. The seed in the boot slots is the only fixed-size thing; the partition is two halves, each a root ring copy and then the tract; the spine's residences, the kernels and everything else are tract content. The stem, the state ring, the ledger ring and the fixed spine region are gone. Nothing of this is built yet (docs/ONE-VAULT.md has the plan and what is still open).

---

## What The Ring Is

A ring is a power-of-two array of generation-numbered entries on persistent
storage. Binary search finds the most recent valid entry in O(log2 N)
reads. Rings are the foundation of all ferros persistent state.

```
Instances:
  Root ring   where the spine lives now   per-board size      start of each half, two copies
  Spine       vault root ring             2^r entries         a residence in the tract, migrating
                                          (r in the root entry; the Pro: 2^8 = 1MB)
```

The spine is the primary example. It stores committed vault state.

```
Given:    a ring of N entries on persistent storage
Find:     the most recent valid entry (highest generation)
Method:   binary search on generation numbers — O(log2 N) reads
Fallback: previous entry always findable via prev_hash chain

Root ring points to: the spine's current residence, and the one before
Spine points to:     current HAMT root, plow position, ledger head,
                     the kernel (hash, signature, block runs)
```

The ring does not store objects, enforce capabilities, manage
namespaces, or know what its entries mean. It finds the most
recent valid one. That is all.

There is no kernel ring. The kernel is an ordinary extent in the tract,
and the spine entry names its blocks (see Spine Entry Format).

The seed reads the root ring, then the spine, then the kernel the
newest spine entry names. It walks no index.
The kernel scans the root ring and the spine again after the seed jumps.
See SEED.md and BOOT.md for the full trust model.

---

## Ring Structure

The vault root is a ring of N entries, where N is a power of two.
Each entry is one 4KB block — the natural write unit
for both UFS (4KB logical block) and SD card (4KB aligned for FTL
efficiency).

```
Ring layout (N = 2^8 = 256 entries = 1MB, the Pro):

┌────┬────┬────┬────┬────┬ ─ ─ ─ ─ ─ ─ ─ ─ ─ ┬─────┬─────┐
│  0 │  1 │  2 │  3 │  4 │                     │ 254 │ 255 │
└────┴────┴────┴────┴────┴ ─ ─ ─ ─ ─ ─ ─ ─ ─ ┴─────┴─────┘
 4KB  4KB  4KB  4KB  4KB                         4KB   4KB

Each entry: one 4KB block, one VSF document
Write position: generation % N
Wraps: after N writes, overwrites oldest entry
Binary search: 8 reads to find newest (log2 256 = 8)
```

**N is per device.** It is recorded as an exponent in the root entry
(`ring`, see Root entry format), chosen at genesis, the same at every
residence.

```
The Pro (UFS, managed flash):   N = 2^8
  Only the last K generations are restorable (the rollback fence,
  VAULT.md), so a longer ring buys no history.
  Managed flash levels itself underneath.
  2^8 already outlasts the device (The wear tree, below).
  65536 was weighed and dropped (owner, 2026-12-10).

Raw NAND:                       N chosen from the erase block at genesis
  A residence is a whole number of erase blocks.
  Example: 4MB erase blocks, 4KB pages → 2^10 or more.
  No such target exists yet: erase-block size, bad blocks and ECC
  are unmeasured.
```

---

## Unified Block Addressing

Both UFS and SD are addressed with the same block numbers. One
block = 4KB on both media. The SD card's 512-byte sector size is
abstracted away — each 4KB block write translates to 8 consecutive
SD sectors. Same block number, same offset, zero translation math.

```
Block = 4KB on both media

UFS: block N = LBA N (4KB logical blocks, native)
SD:  block N = sector N×8 thru N×8+7 (8 × 512-byte sectors)

Same block numbers, same layout, same code path.
```

On a device with one medium (the Pixel: UFS only, BOOT.md "Mirror
Media") the two copies are the two halves of the ferros partition,
and the same rule holds between them:

```
Block p of half 0  ↔  block p of half 1

Same block numbers within each half, same layout, same code path.
```

---

## GPT Partition Type

ferros uses a single GPT partition per device. It is two halves of
equal length, the length read from the GPT at boot. Each half starts
with its copy of the root ring; the rest of each half is the tract.
Nothing else sits at a fixed offset: no sub-partitions, no filesystem,
no allocation table, no stem, no state ring, no ledger ring, no
region of any preset size. The seed is not in the partition; it is
in the device's boot slots.

The partition type GUID is deterministic: BLAKE3("ferros")
truncated to 128 bits.

```
BLAKE3("ferros") → a0b51225-61c5-0f5a-ffe7-1b644f9ca954

Derivation:
  echo -n "ferros" | b3sum | head -c 32
  → a0b5122561c50f5affe71b644f9ca954
  → a0b51225-61c5-0f5a-ffe7-1b644f9ca954 (standard GUID formatting)

Anyone can verify:  the type GUID is not random, not assigned by
any registry. It is the BLAKE3 hash of the ASCII string "ferros".
```

Each ferros partition instance also carries a unique GUID (the
per-partition identity). These are random 128-bit values generated
at partition creation time — standard GPT behavior.

---

## Partition Layout

One fixed-size thing: the seed. The rest is all field.

```
Boot slots (the device's own A/B):
  slot a      the seed            one copy
  slot b      the seed            one copy
  Two independent copies. The bootloader verifies the slot it boots.
  Not the vault's mirror. See SEED.md.

The ferros partition, two halves of equal length (from the GPT at boot):

  half 0                                    half 1
┌───────────┬────────────────────────┐    ┌───────────┬────────────────────────┐
│ root ring │         tract          │    │ root ring │         tract          │
│  copy 0   │                        │    │  copy 1   │                        │
└───────────┴────────────────────────┘    └───────────┴────────────────────────┘
 board value  the rest of the half         board value  the rest of the half

Root ring:  an append ring, the same size in each half, a board value
            the seed is built with (see The root ring).
Tract:      tract position p is block p of each half.
            Every committed block is on both halves, write-verified
            (see Mirror Protocol).
```

What used to have a place of its own is tract content now, found
from the spine like everything else:

```
The spine          a residence in the tract's own clean space, named by
                   the newest root entry (see Migrating Rings)
The kernel         two kept, the active one and the one before, ordinary
                   extents; their block runs in the spine entry
State              cap tables, process snapshots, display state:
                   vault objects under the HAMT root
The ledger         ledger values; the flash log's lines among them
The kernel's own   its names (init, sealed, capsules, its scopes) are
store              domains of the one vault
RAW clips          extents in the tract
```

No stem at a fixed block, no state ring, no ledger ring, no separate
kernel vault, no flash-log ring, no clips area.

SD card: no target with a second medium exists today (the FP5 is
dropped), and this layout is not specified for one.

The seed carries its VSF signature document:
```
[binary: N bytes, 4KB-aligned]
[VSF signature: hp + ge + ke + u (see SEED.md)]
[padding to 4KB alignment]
```
The kernel's hash and signature are in the spine entry that names it.

---

## Spine Entry Format (VSF Document)

Every spine entry is a complete VSF document, serialized per
the VSF specification. All integers use EWE encoding — from the
kernel, from day zero. All hashes use the precise VSF type codes
from vsf_type.rs.

```
RÅ<hp(entry_hash)>
  [gen(u{generation})]               EWE, monotonic
  [prev_hash(hp{hash})]              previous entry provenance
                                     genesis: hp([0u8;32])
  [hamt_root(h{hash} u{lba})]       HAMT root node (hash + physical location)
  [plow(u{total})]                   tract append head (monotone total)
  [reap(u{total})]                   tract cleaning head (monotone total)
                                     rollback fence input — see VAULT.md
  [ledger_head(hp{hash})]            ledger chain head provenance
  [kernel_hash(hb{hash})]            kernel rolling hash (BLAKE3)
  [kernel_sig(ge{sig})]              kernel Ed25519 signature
  [the kernel's block runs]          (start, count) pairs in the tract,
                                     as an extent leaf's (VAULT.md "Extent")
  [eagle_time(ei{t})]                physics-bounded timestamp

Remainder of 4KB block: zeroed (reserved for future fields)
```

**The kernel lives in the vault** (owner, 2026-12-10). The entry carries
the kernel's block runs beside `kernel_hash` and `kernel_sig`, so the
seed reads root ring, spine, kernel and walks no index. The kernel is
an ordinary extent: the reap moves it like any other value, and the
commit that moves it writes the new runs. Two kernels are kept, the
active one and the one before, and the entry names both, each with its
hash, its signature and its runs (see Two Kernels). The field names for
the runs and for the second kernel are not fixed yet (ONE-VAULT.md,
"Open, the owner's").

**Heartbeat generations.** A heartbeat is an entry that re-asserts the
head's state — same root, same reap, same geometry — under a new
generation number. It exists to slide older entries out of the K-entry
rollback window when the tract is too tight to flush the index (the
fence needs generations; generations need tract writes; heartbeats
break the cycle from the ring region, which the fence never covers).
A heartbeat must copy the HEAD's values verbatim: recording in-flight
cursors would raise the fence past what the committed root survives.

Cap table, process snapshots, and display state are vault objects
reachable thru the HAMT root — not separate spine fields.

**EWE in the kernel:**

```
The kernel includes a minimal EWE encoder/decoder (~80 lines, no_std).
Same code as VSF, same wire format, same type tags.
No fixed-width integers anywhere on disk.
No ceilings. No migrations. No "we'll do it properly later."

Generation counter example:
  Generation 0-255:        u3 [1 byte]   = 2 bytes total
  Generation 256-65535:    u4 [2 bytes]  = 3 bytes total
  Generation 2^32+:        u5 [4 bytes]  = 5 bytes total
  Generation never:        hits a ceiling

Cost: 1 byte overhead per field for the size marker.
      20 fields × 1 byte = 20 bytes per 4KB entry = 0.5% overhead.
```

**VSF type reference (from vsf_type.rs):**
```
hp  BLAKE3 provenance hash — immutable content identity, 32 bytes
hb  BLAKE3 rolling hash — current state hash, 32 bytes
ge  Ed25519 signature — 64 bytes
ke  Ed25519 public key — 32 bytes
u   EWE unsigned integer — variable width, no ceiling
d   dictionary key — field names, schema identifiers (validate_name-checked)
e   Eagle Time — physics-bounded timestamp
```

---

## Binary Search

The ring is ordered by generation number (monotonically increasing,
wrapping). Binary search finds the highest valid generation in
O(log2 N) reads.

```
Finding the most recent valid entry:

  The ring has N = 2^r entries (r = 8 on the Pro).
  Generations increase monotonically and wrap: the ring always
  contains entries spanning a range of N consecutive generations
  (or fewer if < N writes have occurred).

  The "seam" is where the newest entry is adjacent to the oldest
  (the wrap point). Binary search locates this seam.

Algorithm:
  1. Read entry at position 0 and position N/2
  2. Compare generation numbers
  3. The half containing the higher generation has the seam
     (or the higher generation IS the newest)
  4. Subdivide that half, repeat
  5. After log2(N) reads: found the newest entry

  N = 2^8 → 8 reads to find newest entry
  Each read: one 4KB block
  Total boot I/O for the spine scan: 8 × 4KB = 32KB

Validation at each read:
  VsfType::hp(BLAKE3, entry_hash) valid?
    Yes → entry is usable, compare generation
    No  → entry is corrupt, treat as empty

Edge cases:
  All entries empty (first boot):
    Binary search finds no valid entries → genesis (pre-genesis ring)
    First commit: generation 0 → slot 0. Math straight across, no
    offset, no reserved generation — the first lap fills slots
    0, 1, 2, ... N-1 in order. prev_hash of generation 0 is
    hp([0u8;32]).
    Empty is a verification state, not a generation number: no magic,
    no valid hp → fails verification → sorts below every valid entry
    (None < Some(0)). A zeroed block "could" claim anything — it
    wouldn't verify.

  Sparse ring (< N entries written):
    Empty slots have no valid VSF header → treated as empty
    Binary search still works — empty sorts below every valid
    generation (None < Some(0)); no generation number is reserved

  Single corrupt entry:
    Skipped during search
    prev_hash chain finds previous valid entry
```

The root ring is searched the same way (see The root ring).

---

## DISCARD Strategy

Both UFS and SD have Flash Translation Layers that handle erase
internally. We never erase directly. But DISCARD (TRIM) tells the
FTL "this region is no longer in use, you can reclaim it."

```
UFS erase block: 4MB (1 allocation unit = 1 segment)
SD erase:        FTL handles it (ERASE_BLK_EN=1)

No ring has a region of its own to discard: a spine residence is
tract space, and a retired residence goes back to the tract as
clean space.

DISCARD pattern:
  As the reap retires tract space past each 4MB-aligned boundary:
    DISCARD the 4MB span the retirement completed, on both halves
    FTL reclaims the underlying NAND pages
    Always 4MB-aligned to match UFS erase blocks

  No DISCARD during normal writes — only on spans wholly retired
  Sequential appends within each 4MB segment are FTL-optimal

Not built: nothing issues DISCARD today. It follows the first
genesis (ONE-VAULT.md).
```

---

## Mirror Protocol

Both copies carry identical rings and identical tract blocks at
identical block addresses: UFS and SD where a device has two media,
the partition's two halves where it has one (the Pixel). The root
ring is mirrored the same way, one copy at the start of each half.
Mirroring provides redundancy: either copy alone contains the
complete boot state. Below, "UFS" is the first copy and "SD" the
second.

```
Write protocol (write-verify-then-mirror):
  1. Construct new VSF entry (generation N+1)
  2. Write to UFS at block (ring_base + generation % ring_size)
     ring_base = the spine's current residence
  3. Read back from UFS, BLAKE3 verify
  4. If verify fails → retry or mark UFS position bad, do not proceed
  5. UFS verified → write to SD at same block address
  6. Read back from SD, BLAKE3 verify
  7. If SD verify fails → UFS still has it, SD marked degraded
  8. Both verified → generation N+1 committed on both media

  Never write to the second device until the first is verified.
  A generation is "committed" when at least one device holds
  a verified copy.

Read protocol (boot):
  1. Binary search on UFS ring → generation_ufs
  2. Binary search on SD ring → generation_sd
  3. Use max(generation_ufs, generation_sd)
  4. If equal: use UFS (faster)

Resync protocol (after boot):
  If UFS and SD generations differ:
    Copy entries from higher to lower until equal
    Write-verify each copied entry
    Normal operation resumes
  If one device is missing (SD removed):
    Boot from UFS only
    When SD inserted: full ring copy from UFS to SD
    Write-verify every copied entry

Device replacement:
  Remove SD → system runs on UFS only
  Insert new SD → full ring copy from UFS, then normal mirror
  UFS dies → boot from SD, buy new device, SD has everything
```

RAW clips are the one exception to the mirror: one copy, split across
both halves, no read-back (ONE-VAULT.md section 2).

---

## Two Kernels (A/B in the vault)

The boot slots hold the seed, not the kernel (SEED.md). The kernel's
A/B lives in the vault: two kernels are kept, the active one and the
one before.

```
Kernel update flow:
  0. Write the new kernel into the tract as an extent
     (write-verify-then-mirror, like every value)
  1. Commit a spine entry naming it as the active kernel, unproven,
     and the kernel that was active as the one before
  2. Restart → a jump to the seed (SEED.md)
  3. The seed finds the active kernel unproven and not named by the
     root ring's try-once mark: it appends the mark, a root entry
     naming that kernel as tried (the seed's one write; see Root entry
     format), then jumps to it
  4. The kernel proves itself (a commit that marks it proven): it
     stays the active kernel, and the mark no longer matters
  5. It never proves itself: at the next start the seed finds it
     unproven and named by the mark, does not try it again, and starts
     the kernel before

A kernel update is a vault write. The bootloader and the boot slots
are not involved. Only a seed update touches the boot slots.

Slot metadata in the spine entry:
  VsfType::d("active_slot")  → VsfType::u(0 or 1)    which of the two is active
```

The try-once mark is a root ring entry (Root entry format, below). A
kernel's proof is the spine entry's `kproven`, set by a commit
(the engine's `prove_kernel`); what a kernel must have done before it
makes that commit is not designed (ONE-VAULT.md, "Open, the owner's").

---

## Migrating Rings

A fixed ring region is the one place in a design like this where wear
concentrates: on RAW NAND — no FTL, cells are addresses — a fixed
region pins physical silicon. And a fixed region is a preset size on
storage, which the founding rule forbids. So the spine has no fixed
place on any device. One more level of the same idea removes it: a
ring that records where the ring is.

### The wear tree

```
Level 0   root ring     per-board size, start of each half   appended once per MIGRATION
Level 1   spine ring    N = 2^r slots, residence in tract    written once per COMMIT
Level 2   tract         rest of each half                    written once per LAP (reap)
```

Each level writes ~1/(slots × residency) as often as the level below, so the
tree converges immediately. The law: every level multiplies total endurance by
(slots × P/E).

```
Fixed residency R rotations per residence, then migrate:

  spine slot wear per residence:  R          ≤ P/E
  root writes:                    rotations / R
  root budget (S entries a lap):  S × P/E migrations

  total commits ≤ S × P/E × R × N,  R ≤ P/E
                ≤ S × N × P/E²

  S = 4, N = 2^8, P/E = 3000:  ~9.2 × 10⁹ commits — about 290 years at 1/second.
  (S = 4 is the count the fixed four slots had; a root ring of two
   erase blocks holds more.)
```

NOT geometric residency (1 rotation, then 2, then 4… to save root writes):
that schedule makes residence k absorb 2^k rotations, slamming the final
residence into the cell limit at 2^log2(P/E) total rotations — it recreates the
hotspot at the end of the sequence. Fixed residency at R ≈ P/E is strictly
better; the squaring already ends the conversation, and the root ring's own
rotation cubes it if anyone ever asks.

### The root ring

The root ring is the one structure in the partition with a known
place: the start of each half. It is mirrored, one copy a half. It is
an append ring of per-board size, not four fixed 4KB slots (owner,
2026-12-10: "assume we have fixed NAND please").

```
One copy (two erase blocks, the least a copy may be):

  erase block 0                        erase block 1
┌────┬────┬────┬────┬ ─ ─ ┬────┐     ┌────┬────┬────┬────┬ ─ ─ ┬────┐
│ g  │g+1 │g+2 │    │     │    │     │    │    │    │    │     │    │
└────┴────┴────┴────┴ ─ ─ ┴────┘     └────┴────┴────┴────┴ ─ ─ ┴────┘
  appended page after page              erased, waiting

Size:     at least two erase blocks a copy; a board value
Write:    each entry is appended to the next page of an erased block
Full:     when a block fills, writing moves to the other block and
          the first is erased
Always:   one block holds the newest entry intact
Find:     the newest entry by the same binary search the spine uses
          (an erased page is empty, and empty sorts below every
          valid generation)
```

Why not four fixed slots:

```
Raw NAND cannot rewrite a page in place.
Four adjacent 4KB slots share one erase block: rewriting one erases
  the newest valid entry with it.
The same cells would take every erase.
A fixed address that goes bad cannot be remapped.
```

The ring's size is a board value the seed is built with: the seed must
know it before it reads anything. On managed flash (the Pro) the
smallest size serves.

Only the newest root entry points at the live spine. The older entries
are not copies of it and are not a fallback.

Losing both copies of the root ring is not losing the vault. Spine
entries describe themselves, so a tool or the kernel can find the
newest by reading the whole tract: the recovery scan. It is the
backstop, and it stays out of the seed.

Raw NAND's erase-block size, bad blocks and ECC are unmeasured: no
such target exists yet.

### Root entry format

```
RÅ<hp(entry_hash)>
  [gen(u{root_generation})]        EWE, monotonic, appended in order
  [prev(hp{hash})]                 previous root entry's body hash
  [ring(u{log2})]                  spine ring exponent, per device
  [at(u{block})]                   CURRENT spine residence base
  [was(u{block})]                  PREVIOUS spine residence base
  [since(u{generation})]           spine generation at arrival (residency counter)
  [time(e{t})]
  [tried(hb{hash})]                the try-once mark: the kernel a boot tried, unproven
                                   (written only when there is one; always last)
```

As built the entry also carries the root ring's own geometry (`erase`,
`blocks`), the rotations a residence serves (`stay`) and, when one is
reserved, the next residence (`next`): manifestus src/ring.rs
`RootEntry`.

**The try-once mark** (owner, 2026-12-10: "add the try once mark";
built the same day, in the engine, the seed's reader and the seed; the
seed's write has not run on a device). Before the seed starts a kernel
that has not proven itself, it appends a root entry that is the newest
root entry again, with `tried` naming that kernel's hash. A boot that
finds the active kernel unproven and named by the newest root entry's
`tried` passes it over for the kernel before (see Two Kernels).

```
Where:     the root ring, by the ring's own append: the next page,
           its erase block erased first when the page is the block's
           first, a page that does not read erased passed over;
           both halves, half 0 first, each write flushed, read back
           and compared
What:      the newest entry's every pair as it stands (its time too:
           the seed has no clock), a new generation, `prev` chained to
           the entry before, `tried` last
Torn:      the entry before is intact at every step (the page written
           is never its page, the block erased never its block), so a
           cut leaves either the mark or no mark; no mark means the
           kernel is tried once more
Carried:   every later root entry (a move of the spine, a reservation)
           carries `tried` forward as it stands
Read:      it says something only while it names the ACTIVE kernel and
           that kernel is unproven; naming any other kernel it is
           history
Dropped:   activating the kernel it names (again, or anew) appends a
           root entry without it: that kernel is to be tried again
Wear:      one root append per unproven kernel started, not per boot
```

The choices in this that the decisions did not spell out, for the
owner to confirm, are listed in ONE-VAULT.md ("The try-once mark, as
built").

Rotations at the current residence = (spine_head.gen − since) / N.
Migrate when that reaches R.

### Migration ordering (the A/B pattern)

```
At arrival in a residence, the next one is reserved from the tract's
clean space. So when the time comes:

0. Zero the next residence (already reserved; it is clean tract space
   and may hold stale blocks).
1. Append a root entry: at = new base, was = old base, since = head.gen + 1.
2. Spine commits continue at the new base — prev_hash chains straight across
   the migration; the generation sequence never breaks.
3. After the first commit verifies at the new base: the old residence
   goes back to the tract as clean space, and the residence after this
   one is reserved.

Boot: newest valid root entry → scan spine at `at`; nothing valid there →
scan `was`. Crash at any step lands in exactly one of those two scans:
  before 1:  root points at old residence — intact, nothing lost
  after 1, before any new commit:  `at` is empty → fall back to `was`
  after first new commit:  `at` has the head
No torn state is representable. Same classification machinery, same seal
rule, no new verification path.
```

### Residence pool

Residences come from the tract's own clean space, and retired
residences go back to the tract as clean space — one wear pool, the
whole device, spine included. E[writes(p1)] = E[writes(p2)] over every
block of the medium. There is no dedicated band (owner, 2026-12-10;
this was the "endgame" here, deferred until a raw-NAND target, and is
now the only form).

```
A residence:   N = 2^r contiguous tract blocks, on both halves
               raw NAND: a whole number of erase blocks
Reserved:      the NEXT residence, at the moment the spine arrives
               in the current one
Why ahead:     a migration is never refused for want of a clean run
Retired:       back to the tract as clean space
```

This couples ring allocation to VAULT.md's plow and reap. How the
reservation is recorded, and what the reap does when it reaches a
residence, are not designed (ONE-VAULT.md, "Open, the owner's").

### Host profile

manifestus on a host file (Photon's kete, Cairn) is the degenerate
case: spine fixed at block 0, R = ∞, no root ring. Those vaults remain
valid; bootstrap distinguishes the layouts by schema at block 0 (root
entry vs spine entry) — self-describing, no flag, no superblock.
A ferros device's vault is never this profile.

---

## Wear Distribution

```
Within a residence: ring of N = 2^r entries
Write rotation: strict generation order, (generation % N)
Each position: written exactly once per N writes
Wear: perfectly uniform across the residence

After R rotations the spine moves to the next residence, and the old
one is tract space again. No block is the spine's for longer than
R × N commits.

The Pro, N = 2^8, at 1 write per second (aggressive):
  256 seconds per full rotation
  On managed flash the controller levels underneath as well
  Total budget: the wear tree's S × N × P/E² (above)

At 1 write per boot (typical):
  256 boots per full rotation — effectively unlimited
```

---

## Relationship to Other Specs

```
SEED.md:
  Seed reads root ring → spine → kernel, verifies kernel → jumps
  Kernel scans root ring and spine on boot
  The root ring is the FIRST thing the seed reads

BOOT.md:
  Stage 2 of kernel boot = root ring read + spine scan
  Genesis creates the root ring, the first residence and the tract

HAMT.md:
  Spine entry.hamt_root → HAMT root node (hash, lba)
  HAMT provides O(log32 N) object lookup
  Spine provides the HAMT root for each generation

VAULT.md:
  Spine is the entry point into the vault
  Spine entry holds HAMT root + plow position + ledger head + the kernel
  Tract is the physical storage, plow-managed
  Everything in the vault is reachable from the spine

LEDGER.md:
  Spine entry.ledger_head → ledger chain head hash
  Ledger chain is restored from this pointer on boot

SECURITY_CHAIN.md:
  Seed → kernel → spine: the trust chain
  Spine entries contain kernel hash + signature + block runs
  Each generation proves the kernel that wrote it was authentic

ONE-VAULT.md:
  The plan from what is built to this layout, and what is still open
```

---

## Formal Properties

```
Theorem VaultRoot_FindNewest:
  ∀ ring of N = 2^k entries:
    binary_search(ring) → entry with highest valid generation
    in exactly k reads (one per binary search level)
    O(log2 N) deterministic
    k=8 for N=256: 8 reads, 32KB I/O

Theorem VaultRoot_KillswitchReady:
  ∀ kill instant t:
    at most one entry is partially written
    partial entry: VsfType::hp(BLAKE3) fails → entry invalid
    previous entry: always valid (was committed before this write)
    binary search skips invalid entries
    system always boots from last committed state

Theorem VaultRoot_MirrorRedundancy:
  ∀ single device failure:
    other device has complete vault root ring
    boot proceeds from surviving device
    resync restores mirror after replacement
    write-verify protocol ensures no silent corruption propagation

Theorem VaultRoot_WearUniformity:
  ∀ positions p1, p2 in ring:
    E[writes(p1)] = E[writes(p2)]
    strict rotation over power of two space
    mathematically uniform

Theorem VaultRoot_GenerationIntegrity:
  ∀ entry e:
    e.generation embedded in VSF document
    VsfType::hp(BLAKE3) covers generation field
    cannot forge generation without breaking BLAKE3
    binary search trusts generation only after BLAKE3 passes

Theorem VaultRoot_ReproducibleVerification:
  ∀ vault root entry e with kernel_hash field:
    anyone can: build kernel from tagged source
    compute: BLAKE3(built_binary)
    compare: e.kernel_hash == BLAKE3(built_binary)
    match proves: entry was written by kernel built from that source
```

---