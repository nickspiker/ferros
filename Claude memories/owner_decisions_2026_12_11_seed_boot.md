---
name: owner-decisions-2026-12-11-seed-boot
description: 2026-12-11 seed boot decisions - boot to spec before anything else; no slot writes of kernels; dev seed key vs ferros key; signer rule; reload thru the seed; dev USB proof; one-slot and both-at-once options dropped; bring-up key retired
metadata:
  node_type: memory
  type: project
  originSessionId: c35e1599-b414-493d-a1d2-236c2dffb3c4
  modified: 2026-12-11T18:03:49.110Z
---

The owner, 2026-12-11, on finishing the seed's boot (docs/ONE-VAULT.md):

- Priority: "Skip writing and complete the seed first. We NEED to get the boot proper otherwise we're chasing times for a waste" and "We need to get the full boot legit as specified in the engineering docs, then we can tackle the rest." So no writing of today's kernel into the boot slots as a stopgap; boot timing, the unsealed kists (grey circles), the fgtw rework and other faults wait behind the boot. After a reboot the Pro lands on the old store until the seed is in the slots; reload it back.
- I put six recommendations to him and he answered: "Yup. all the things. You're tracking. Drop both slots, retire key, dev and release keys, my word required."
  0. A development seed key (VSF, in /mnt/Harbor/Code/keys) signs the kernels the Pro's seed accepts during development, usable without asking; the ferros key signs production seeds and kernels only, with his word each time. (My reading of "dev and release keys, my word required": the word is required for the release key, as recommended. If he meant both, he will say; ask before the first production signing either way, see [[feedback-ferros-key-needs-owner-word]].)
  1. A running kernel accepts a new kernel only from the signer of a proven kernel the vault already names.
  2. The throwaway bring-up key is retired when the slots are written (the vault remade with a kernel signed by the development seed key).
  3. `reload` becomes send, store in the vault, restart thru the seed; the straight-into-RAM jump stays under another name for development.
  4. Development builds need a host's USB command as an extra proof before a kernel counts as proven (so a kernel that cannot take another never becomes the fallback).
  5. tools/husky-cold.sh loses both `FERROS_ONE_SLOT` and `FERROS_BOTH_AT_ONCE`: booting slot first, then the other, always.
- Not yet asked of him: whether a log line is on flash before `line` returns, how long the ledger keeps entries, what a production seed shows when it halts, whether the kernel adopts the seed's UFS link, where a production restart finds the seed.

**Why:** the seed is the only thing under the bootloader key and the kernel lives in the vault; everything measured before that is measured on a boot that is going away.

**How to apply:** order is kernel install into the vault, gate carrying the seed, device session by `fastboot boot` with no flash, restart thru the seed, second session, then both slots, then stage 5 (the flash log) last. See [[owner-decisions-2026-12-10-seed]] and [[storage-seed-only-fixed]].

**Later the same day:** he answered "Correct on your readings." to the readings above, so the development seed key needs no ask and the ferros key needs his word. Both of the Pro's boot slots have held the gate with the signed seed since 2026-12-11 (docs/ONE-VAULT.md "Run on husky, 2026-12-11"); the seed and the vault's kernel are still signed by the bring-up key, whose retirement is owed.

**The bring-up key is retired (2026-12-11, his "Retire the bringup key please."):** the development seed key is /mnt/Harbor/Code/keys/ferros-development-seed-key-2026-12-11/ (ferros.key.vsf, ferros.pub; `FERROS_SEED_KEY` and the bridge's `--key` take the .key.vsf path). The Pro's seed (both slots) and its vault's kernel are signed by it; the old key sits in keys/archive/ and nothing on the device takes it. The same day he said the kernel adopts the seed's UFS link ("don't see why not") and, of how long the log keeps entries, "Prolly a size limit on the log?" (a lean, not yet a settled number).
