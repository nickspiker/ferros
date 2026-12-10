---
name: kuaha-is-the-system-kist
description: "Owner 2026-12-09: Kūaha was ruled a warranted system kist in the morning, superseded that evening: no permanent warrants, system views (Settings, RAM and disk view) live in the system release, Kūaha keeps only the finder as an ordinary masked kist"
metadata:
  type: project
---

Owner, 2026-12-09, on whether Kūaha's RAM view needs a zoom floor or a right of its own: "it's the user and it's the system kist, which in my opinion is the only one that will eventually ship in final production builds always with a warrant so it has access and can show the user exactly what's going on with their device."

- Kūaha's device page (docs/KUAHA-DEVICE.md) gets its kernel and vault calls by its warrant (its developer and option, the ferros project key), not by a right any kist may ask for. No zoom floor on the RAM image: the person sees their own memory to the byte.
- Corrected the same day: "Well, one of. Settings too, if that's a kist. not sure it technically is? I'm sure there'll be a couple others but ideally identity and system related only." So production ships a small set of warranted system kists, identity and system related only; nothing else.
- Settings is not a kist today: it is the map's one built-in circle (`CIRCLES`, docs/KISTS.md), drawn by the map. Whether it becomes a system kist is open. Relation to [[no-baked-apps]]: the shipped set is system kists, not apps; ask before giving any of them a baked circle.

- SUPERSEDED the same evening (owner, in the release session): "ideally we drop the warrants all together and keep the system shit in system. RAM and disk view, shit like that?" and "Let the puck agent know so we can get warrants eliminated in the future ... The puck agent can incorporate the views that don't require system privelages and you can build the rest."

**Why:** warrants are a privilege path to retire; what needs system internals belongs to the system itself, shipped in the release.
**How to apply:** no new warrant-gated calls for any kist. Kūaha's device view uses only rights (the hold's `usage()` under `items`, its own usage); the RAM, disk and vault-internals views are the release session's system page (docs/KUAHA-DEVICE.md status line).

**Superseded the same evening (owner, 2026-12-09):** on whether the settings circle should be a permanently warranted kist like Kūaha, and what Kūaha is: "ideally we drop the warrants all together and keep the system shit in system. RAM and disk view, shit like that?" Direction now (my split, he agreed in those words):
- No permanent warrants. A warrant is interim until the masking walls land ([[roadmap_2026_12_09]]).
- System views live in the system, shipped in the release set: Settings (stays the system's, not a kist; may become its own system program so a page's crash does not take the deck), and the device view (RAM to the byte, the vault and disk, usage), which moves out of Kūaha's repository into the system.
- Kūaha keeps only the finder for the person's things over the hold: an ordinary masked kist asking one right ("see all my things"), no warrant, replaceable. The right and what it shows of items a kist kept private are a design owed.
**How to apply now:** do not design new warrant-gated calls for Kūaha; build the device view as a system page; bring the move and the right to the owner as a design before building.
