---
name: owner-decision-2026-12-25-lock-and-custodians
description: 2026-12-25, a revoke is an instant lock any member may make, undoing it when no honest member is left belongs to the custodians (unbuilt); the handle still opens a revoked device; a custodian unlock must not be re-lockable by the device that locked
metadata:
  type: project
---

Owner, 2026-12-25, after the komodo identity mix-up and the question of what a revoked device does.

- **A revoked device locks itself, and the handle still opens it.** His words: "Pretty sure the handle should unlock the stolen device". Built that day (ferros 26bc50e1): on adopting a chain that has it locked out, the device turns attest at boot off, deletes the kept seed, locks, and asks for the handle. It reaches a device only once it is online, which he accepted ("the moment it does go back online").
- **Instant lock, custodian unlock.** His words: "So basically instant lock, custodian unlock? The request would come from an already bound device OR be a device complete loss shituation". Any live member may revoke another at once (as fgtw's chain already allows). Undoing it when no honest live member is left is the custodians' act, asked either from a device still bound but locked out, or from a new device after losing them all.
- **Where the fix for a hostile insider lives.** I proposed a delay on revokes, a two-device rule, or a root above the handle; his answer: "It belongs in the custodians". So no delay and no quorum rule in the chain as stopgaps.
- **The relock denial** (my proposal, his "good call on the relock secretary denial"): a custodian unlock must not be undone by the member that did the locking, or a hostile holder of one member device and the handle (his example: a secretary) locks the owner out again at once. The custodian act reinstates the vouched device and locks out the member that revoked it, or resets the fleet to the vouched device, in one step.

My reading, not his words: a live member may still reinstate alone (the found-device case), both custodian paths should end in one chain op that outranks a member's, and a remote shred should need custodians, never one device.

**Why:** the handle is knowable ([[feedback_handle_not_password]], [[identity_seed_is_handle_derived]]), so one member device plus the handle can today revoke every other device with nothing above it. Custodians ([[token_recovery_shamir_not_oprf]]) are the authority above the handle.

**How to apply:** do not build revoke delays, quorum rules or a remote shred on the ferros side. When the custodian design names its chain op, the device's part is a "revoked, ask your custodians" state on the attest screen and the Security page. Related: [[owner_decision_restore_after_reset]], docs/AUTH.md "What the revoked device does".
