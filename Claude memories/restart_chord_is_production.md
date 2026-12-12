---
name: restart-chord-is-production
description: "Owner 2026-12-12: ferros's own restart (power + volume up, thru the seed) is a production path, the way to clear stuck state without the bootloader's nag; the jump from Android is development only and low priority to clean"
metadata:
  type: project
---

Owner, 2026-12-12: "Since we have to do our own hotload with vol up + pow to clean out stuck shit without doing the whole google nag bullshit."

- ferros's own restart (power + volume up under ferros, a jump to the hv's kept seed) ships in production. It goes thru the seed on purpose (owner, same day: "it needs to be from the seed so we can swap out kernels without the google nag"): a kernel update is a vault write plus this restart, never a trip thru the bootloader. It must be fast, reliable, and leave the next session able to do everything a cold one can (resets that carry a mode, a one-time word).
- The kernel's `jumped()` checks cover that restart as well as the jump from Android, so they stay in production builds. Only the Android-only parts (`from_android()`) are dead there.
- The jump from Android is development only: cleaning its leftovers (a reset after it is a power cycle, measured 2026-11-15) is low priority. Whether a reset after ferros's OWN restart is also a power cycle is unmeasured as of this date and matters for production.

**How to apply:** test every restart-path change by the chord under ferros, several times, before calling it done; rank a defect by whether the own-restart path has it, not the Android jump.

Related: [[android_start_by_identity]], [[owner_decisions_2026_12_11_seed_boot]].
