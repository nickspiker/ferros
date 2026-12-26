---
name: owner-decisions-2026-12-26-handing-items
description: "2026-12-26: handing an item from one kist to another (Kūaha's open, Photon's images to Opsin): receiver by its signed opens declaration, read only, remembered, Photon keeps its images in the hold under its own domain"
metadata:
  type: project
---

The owner, 2026-12-26, on the hand-off from Kūaha to the kist that opens an item (docs/STORE.md "Handing an item from one kist to another"), answering four questions I put:

0. Who the receiver is: "Agreed on the reciever kind and declaration. prolly match on VSF types there rather than weird hardcoded names." The receiver is a kist whose signed capsule declares it opens the item's kind; Kūaha's fixed table of names (photo to Opsin and so on) goes. My reading of "match on VSF types": the match is on the kind as a typed value, never on a kist's name in a string. If he meant the body's own VSF type, he will say.
1. Read only: "Correct, read only. We'll work on capabilities and permissions as they become a priority." A handed item cannot be changed or removed by the receiver.
2. Remembered: "Remembered, yes". A hand-over is kept (STORE.md's open question 3), so the receiver opens the item again at its next launch until the person takes it back.
3. Photon's images: "In its own vault... interesting. It should be storing it in the ferros vault under its domain, then we can pass it a direct hash and it just works, unless you have a better idea." Photon on ferros keeps its images as items in the hold (its own, made by Photon), so handing one to Opsin is the same hand-over; no second mechanism where a kist serves bytes for one read.

Earlier the same day, of building both the hand-off and Opsin as a kist: "Both, and when you do, we'll have to keep in mind Opsin is built into Photon for other platforms so we'll have to flag it out and hand off to Opsin if someone opens an image in Photon on ferros."

**Why:** the choice is the grant: the person's tap on one item is what lets one kist read it, with no standing permission.

**How to apply:** the hand-over goes thru the input path's ticket (the map), never from the offering kist naming a receiver. Photon's side (keeping images in the hold, flagging its built-in viewer out on ferros) is the Photon session's; Opsin as a kist is the Opsin session's or the owner's repo. See [[feedback_build_what_was_asked]] and [[ferros_vocabulary]].
