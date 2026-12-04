---
name: attest-screen-drawer-preference
description: Owner, 2026-12-04: what the drawer offers on the attest screen (before anyone is present) is the person's preference, a Helm page section with a switch per item, not a fixed policy; defaults brightness and torch on, radios off; protective (attest-guarded) and kept with the identity
metadata:
  type: project
---

Asked 2026-12-04 whether the quick drawer should pull down on the attest screen (it does not today). The owner: it is two things, "user preferences of what to allow for access to device and the general arrangement of things in the helm, console and drawer. It's the users OS."
- **The design:** the Helm page gets a section "on the attest screen": a switch per item the drawer could offer before attest (brightness, the torch, each radio); defaults brightness and torch on, radios off (they change what the device does on the air with no person behind it); the settings door never. Protective, so behind the attest approve as the other protective settings; kept with the identity so the person's devices behave alike (settings flow identity to device). The attest screen asks the kernel for the choices rather than holding a list.
- **Queued** behind the Security "Allow unlocking" switch; both touch payloads/map and the attest screen (payloads/ahau).

**Why:** the attest screen is OS-level and pre-person; what it offers is the person's call, with the defaults being the dark-room case (brightness to read the screen) and nothing that reaches out.
**How to apply:** build it as a Helm section, not as a constant in ahau; see [[owner-decisions-2026-12-04-installer]] for the day's other decisions.
