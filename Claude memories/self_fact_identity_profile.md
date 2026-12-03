---
name: self-fact-identity-profile
description: "The owner's 2026-11-26 decisions: a SELF space fact holds his preferred name + avatar, owned by the identity service (fgtw crate), readable by every kist; kists publish it under their own alias"
metadata:
  node_type: memory
  type: project
  originSessionId: b668c420-897f-4700-9fe3-8f3c4472a1c2
  modified: 2026-11-26T22:49:47.064Z
---

Decided by the owner 2026-11-26, replacing the plan to sign profile records with the handle-derived identity key (see [[identity-seed-is-handle-derived]]).

- **`SELF`** is a new identity-space fact (IDENTITY-SPACE.md table), scoped to the fleet like `LANG`: the person's preferred name and avatar pin.
  Set once on any device, synced to all, sealed under the fleet key, so it survives every device change.
- **Owned by whatever manages the identity**, with the logic in the **fgtw crate**: Photon carries it on desktop and Android (Photon is the identity service there), and on ferros it is the identity service, as a separate kist or inside system settings.
- **Every kist can see the preferred name and avatar.**
  Everything else (people, places, being presented to others) is granted per permission by the identity service.
- **Separate per kist:** a kist publishes the name and avatar to its contacts as a profile record signed by its own alias bundle (Ed25519 + Falcon), with its be-you binding; friends in one kist cannot reach the person in another unless that kist was given be you.
- **Friends pin the alias at the first good binding and keep it**; a new binding from any current member replaces it; a signer leaving the fleet never drops it (fixes FACETS.md:105, which said the signer "must fold as a current member").

Build order the owner approved: 0 the SELF fact in fgtw, 1 the identity service hands it to kists, 2 kists sign with the alias (the avatar's keys move off the handle seed too), 3 friends pin the alias.
Steps 2 and 3 are ferros PHOTON.md's "rotation" and ship as its readers, then speakers, then cutover; switching signing before readers spread would freeze names for friends.

Built 2026-11-26:
- SELF: fgtw f61ec01 (`profile::SELF` = 15, `own`/`set_own`), ferros_space kind + IDENTITY-SPACE.md row; Photon 2cec5d45 reconciles SELF with its fleet settings in the alias settle (newer stamp wins both ways, pushed when fgtw.org is behind).
- Readers: fgtw b67d9a5 (`binding::Rotation`, `ProfileRecord::sign_by`/`verify_by`/`accept_by`, both families required) and 52060ea (`rotation_push` frame); Photon ef2b0253 (contact keeps `alias` + `alias_when`, takes alias-signed records).
- Not built: speakers (send the rotation, sign own records with the alias, the alias device list), the ferros identity service handing SELF to kists, removing the handle-derived accept path (after a census, M7). Speaking waits for the owner's release call.

**Why:** "maintain my identity among all items, not just Photon", "I may not want to have my friends contact me with another kist", "does need to stay stable across device changes".
**How to apply:** never sign anything public with the person key or the handle-derived identity key; aliases are the public faces.
