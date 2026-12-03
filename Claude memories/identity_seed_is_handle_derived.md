---
name: identity-seed-is-handle-derived
description: "Photon's identity_seed is a fast BLAKE3 of the handle, so every identity key (Ed25519, Falcon, SPHINCS+) is forgeable by anyone who knows the handle; profile-record chain op blocked on it (2026-11-26)"
metadata:
  node_type: memory
  type: project
  originSessionId: b668c420-897f-4700-9fe3-8f3c4472a1c2
  modified: 2026-11-26T20:52:07.474Z
---

Photon's `identity_seed` = `ihi::handle_to_hash(handle)`, a fast BLAKE3 of the typed handle (only `handle_proof` is memory-hard, and it is public).
`SigningBundle::developer(seed, name)` derives the Ed25519, Falcon-512 and SPHINCS+ keys all from that seed, so the whole identity bundle is computable by anyone who knows the handle, which every friend who added the person by handle does.

Profile records were moved to identity signing on 2026-11-26 (fgtw aa55f5d/7b4aa50, photon 965c1786/3b746d4a) to stop names and avatars vanishing when devices rotate.
That change is safe as shipped, because records only enter through the pairwise-sealed pong tail from a device the contact's fold knows (status.rs `knows_device` gate, `open_pong_sensitive`).
It is NOT safe for relay-by-anyone or restore-from-any-copy, the owner's "mortal enemy hands me a box and my key opens it" contract: a handle-knower can forge any record.

**Why:** publishing the identity bundle in the fleet chain (the planned chain op) and enforcing Ed25519+Falcon would be a faked plate: two families add nothing when both private keys come from one input anyone can compute.
**How to apply:** never build trust on `identity_seed` or anything derived from it.
The chain op, verify enforcement and auto-upgrade of old records wait on the owner choosing a real identity root (proposed: random at genesis, sealed in every device's vault and fanned out like the fleet key, only its public bundle in the chain; see [[person-keys-at-attest]]).
The same seed also feeds `identity_friendship_secret` and the avatar keys; check what those protect when the root changes.
