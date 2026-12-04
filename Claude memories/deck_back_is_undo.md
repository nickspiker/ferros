---
name: deck-back-is-undo
description: Owner, 2026-12-04: Back on the deck reverses the last gesture, whatever it was (a circle moved, the deck turned or zoomed, a pack); Again redoes it; one step kept to start
metadata:
  type: project
---

Owner, 2026-12-04 ("back button def needs to reverse whatever just happened on the deck, zoom, rotate, move, whatever"). Today Back on the deck packs the circles or flips to the recent kist (the Helm preference) and a Back tap after a pack returns the scatter; a puck dragged by accident or a misrotation is saved at the lift with no way back.
- **The design:** Back on the deck is "undo the last gesture", one step: the kept places and the camera's view (turn, zoom, centre) before the last lift, whichever of move, turn, zoom or pack it was; Again (the forward key, "a redo or a forward navigation") redoes it. The scatter kept for a pack becomes the last entry of that same step, no special case. One step kept to start; more if the owner asks.
- **Where:** payloads/map (the deck's places, `save_places`, `scatter_back`, `pack_deck`, the Back handling by the helm). Queued behind the Security "Allow unlocking" switch and the Helm "on the attest screen" section, which hold payloads/map first.

**Why:** people notice an accidental move the moment it happens; one step back at that moment is the whole need.
**How to apply:** build it as one undo stack entry per lift, not as per-kind special cases; see [[attest-screen-drawer-preference]] for the other map work queued the same day.
