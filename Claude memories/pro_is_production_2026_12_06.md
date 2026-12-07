---
name: pro-is-production-2026-12-06
description: "Since the night of 2026-12-05 the Pro (husky) runs a locked, signed production release (Zil, kernel 10ecf136) installed thru the installer, on USB port 5-4; no dev diag, no dev stow, one USB user at a time; the ferros release session coordinates it"
metadata:
  node_type: memory
  type: project
  originSessionId: 9b7808fa-7c37-45db-8b4f-58800b770cfe
  modified: 2026-12-07T01:41:30.824Z
---

Relayed by the ferros session coordinating the installer and production releases (2026-12-06; ferros-05 is gone): the owner factory-flashed the Pro and installed the production release thru the installer. It runs locked, signed ferros, release Zil (kernel 10ecf136), on the motherboard's own USB port at full speed (the PCIe card is out), at USB port 5-4 (no longer 1-2.2).

- A production kernel answers only a reboot, a plain DIAG, a kist offered to stow and the update door. `diag log` and `diag arcs` are Zilor's and answer refusal words (153 bytes, "not a VSF document") on Zil.
- There is no dev `kist stow`: a stow goes thru `ferros send`, the stower checks the capsule, and the owner taps Stow on the glass.
- One USB user at a time: an adb server or a second bridge collides with the installer's window.
- The owner was about to update it to Zilor thru the installer (2026-12-06).

**How to apply:** the Pro is no longer a bench. Ask the ferros release session before any USB use of it; a puck or kist for it is a `ferros send` plus the owner's tap; nothing dev (store put, restart, diag log) works there. Bench work that needs a dev kernel (ranger tests, phase-detect measurement) needs another device or a dev build thru the update door. This supersedes the "reload the Pro freely" habit ([[feedback-pro-reload-freely]]) for the Pro; see [[feedback-no-driver-restart-under-a-holder]].
