---
name: privacy-indicators-decided
description: "Owner 2026-11-26: privacy indicators as beads round the camera hole, the quick row's middle circle becomes the permissions circle (tap opens the permissions-used page), the mic gets its own right"
metadata:
  node_type: memory
  type: project
  originSessionId: b668c420-897f-4700-9fe3-8f3c4472a1c2
  modified: 2026-11-27T00:50:23.028Z
---

Decided with the owner 2026-11-26, then "Go!".

- **Camera:** a solid filled disc behind the camera hole; the hole's trim turns it into a stroke (the owner's idea).
- **The rest as beads round the lens:** one size, bead radius = hole radius / 3, the lowest on each side tangent to the app circle, each next tangent to the hole and the bead below; fixed slots, an unlit bead draws nothing. Left (by GPS): motion low, fine location level, spare high. Right (by BT): nearby scanning low, microphone level, screen high.
- **Set:** camera, microphone, fine location, nearby scanning (BT/WiFi scans, UWB if ever driven), motion (accelerometer, gyroscope, magnetometers, the ICP20100 barometer) once motion is an asked right, screen (a kist seeing the screen) once that right exists. Not: coarse location, people, clipboard, NFC, the IR thermometer, sound out, network.
- **Driven by the kernel**, a "rights in use" table (which process holds each right, when it started and stopped), drawn by the display server; no kist reports on itself.
- **The quick row's middle circle (full screen) becomes the permissions circle:** a scaled copy of the bead pattern (lit slots in their flavours, no icons, no words; dimmed = used while you were not looking). Full screen leaves the row; Deck's swipe still does it.
- **A tap on the permissions circle opens the permissions-used page:** open now (each right, its holders, stop/revoke each), since you last looked (who, what, when, how long; opening the page counts as seen, never a timer), and each kist's card.
- **The mic gets its own permission grant** and its indicator while in use (the owner: "mic will need wired up with a permission grant and an indication when being used"); until then any kist with the implicit audio right could record.

**Built (not yet run on a device):** kernel uses table + mic right (forge 91c9386f), mic stream ring + Photon capsule wants mic, slot 10, audio 14 (374cb1ba), display beads + permissions circle + page sections + facts doorbell (fb64fc5d). Open, the owner's: the camera ring reaches ~5 px into the app circle's top; the permissions circle shows the pattern with no word.
**Owed to the Photon session:** its ferros capsule deploy is on hard hold until both phones (8a and Pro) run kernel, init, map and the audio capsule from >= 374cb1ba (an older kernel refuses the launch of a capsule wanting `mic`); message it when done and send the stower's log from the first Photon stow (it tests Photon's masked handle shapes).

**Why:** "be classy about it", "easily see what is holding the permission open".
**How to apply:** build order 0 kernel table, 1 display beads + permissions circle, 2 the Settings page; full screen in a kist must not hide the beads (system pixels round the hole). Related: [[rights-implicit-set]], [[notifications-in-view]], [[feedback-no-animations]].
