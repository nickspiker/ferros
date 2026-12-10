---
name: kuaha-is-the-system-kist
description: Owner 2026-12-09: Kūaha is a system kist, one of the few that ship in final production builds (identity and system related only), always ferros-key warranted, with full access to show the person their device (RAM to the byte, the whole vault)
metadata:
  type: project
---

Owner, 2026-12-09, on whether Kūaha's RAM view needs a zoom floor or a right of its own: "it's the user and it's the system kist, which in my opinion is the only one that will eventually ship in final production builds always with a warrant so it has access and can show the user exactly what's going on with their device."

- Kūaha's device page (docs/KUAHA-DEVICE.md) gets its kernel and vault calls by its warrant (its developer and option, the ferros project key), not by a right any kist may ask for. No zoom floor on the RAM image: the person sees their own memory to the byte.
- Corrected the same day: "Well, one of. Settings too, if that's a kist. not sure it technically is? I'm sure there'll be a couple others but ideally identity and system related only." So production ships a small set of warranted system kists, identity and system related only; nothing else.
- Settings is not a kist today: it is the map's one built-in circle (`CIRCLES`, docs/KISTS.md), drawn by the map. Whether it becomes a system kist is open. Relation to [[no-baked-apps]]: the shipped set is system kists, not apps; ask before giving any of them a baked circle.

**Why:** a person's device should hide nothing from that person; Kūaha is the window, and the warrant is what makes its access trustworthy.
**How to apply:** design Kūaha's system calls as warrant-gated, full-access; keep every other kist off them.
