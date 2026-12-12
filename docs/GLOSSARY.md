# GLOSSARY — TOKEN Terminology
**Version:** Zil (0)
**Author:** Nick Spiker
**Principle:** One word per thing, one thing per word.

---

## Convention

Following the convention the PIPE patent sets (see [pipe](../pipe/patent/patent.tex) §Terminology), two categories of term are typographically distinct:

- **lowercase italics** — *whakaira*, *ira*, *wairua*, *ihi*, *mana*, *motuhake* — name the language-level primitives themselves (ceremonies, identifiers, essences), which exist independently of any particular machine that implements them.
- **CAPITALS** — KORE, WHARA, HARA, ORA, NGARO, KOHI, HORO, TATARI, TAHU — name finite-state-machine states and protocol constants, following the hardware-description-language convention for state identifiers.

The PIPE patent is **authoritative** for the hardware terms (*whakaira*, *ira*, *wairua*, the five states, the four *whakaira* sub-steps). This file is the cross-stack reference that ties them to the software layers; each crate's README owns the etymology of its own name.

---

## The identity story in one breath

A device has *mana* — what it provably is.
The oracle (on ferros) or *tohu* (in software, interim) reads that *mana* and produces *ihi* — what others can recognise it to be.
The hardware root of *mana* is the *ira*, a permanent identifier begotten once by the *whakaira* ceremony (interim: derived from the SoC HUK); alongside it the chip holds a *wairua*, a fresh per-session secret.
**TOKEN** is the substrate that binds a *handle* to a device's *ira* and publishes the resulting *ihi*; **custodes** recovers it when every device is lost; **RUA** carries messages to it when the device is offline.

---

## Identity essence

- **mana** — the force that flows thru an entity from its nature and lineage; not possessed, not earned by choice, not claimed — *recognised*. A process's *mana* is its provable substance: binary content, signing authority, hardware state.
- **ihi** — the specific quality of *mana* that is **outwardly perceptible**: the presence that can be witnessed and verified from outside. The oracle ([ORACLE.md](ORACLE.md) §3) and the [`ihi`](../ihi) crate both *compute* this — the process does not assert its identity; the math recognises what it provably is and hands it the *ihi*. At the handle layer this is `handle_proof`. Forging an *ihi* requires navigating ≥ 10^792 paths thru `spaghettify` (the observable universe has ~10^80 atoms).

---

## Hardware genesis (PIPE)

- **whakaira** — the owner-initiated, irreversible ceremony in which the chip's permanent identifier is brought into existence from physical entropy captured on-chip; witnessed only by the chip itself. The te reo word is the causative *whaka-* prefixed to *ira* — *"to bring the ira into being."* Its four sub-steps:
  - **KOHI** — gather entropy from on-chip true-random-number generation (TRNG).
  - **HORO** — chaotic-dynamical amplification of the gathered entropy (swift motion / landslide / to swallow whole — the rapid information-destroying mixing).
  - **TATARI** — a randomized pre-burn delay (waiting) interposed to defeat timing-predictable power-cut attacks on the burn.
  - **TAHU** — the write-once burn of the conditioned entropy.
- **ira** — the permanent identifier the *whakaira* begets; the chip's lifelong device identity. Never transmitted; attestations are domain-separated commitments derived from it. (te reo: a mark; *ira tangata* = the life-essence carried in lineage.)
- **wairua** — the per-session secret drawn from fresh physical entropy at the first handshake after power-on, held in volatile registers until power interruption, distinct from the *ira*. (te reo: spirit, soul.)
- **motuhake** — a canonical test-domain identifier used in protocol exercises. (te reo: separate, distinct.)

---

## Operational states

A two-bit field, value = the chip's vitality on the four-pair redundancy scale (rising with attesting capability):

| code | bits | meaning |
|------|------|---------|
| **KORE** | 00 | pre-provisioning void — write-once cells zero, no *whakaira* performed, no identity (primordial absence of form) |
| **WHARA** | 01 | two redundancy pairs valid (two invalid) — minimum byzantine quorum (bruise, injury) |
| **HARA** | 10 | three pairs valid (one invalid) — single-fault tolerated (breach, fault, error) |
| **ORA** | 11 | all four pairs valid — fully operational (alive and well) |
| **NGARO** | — | silent failure: wire output gated off, indistinguishable from a chip not physically present (lost, vanished, silenced) — no numeric code; inferred from absence of response |

---

## The substrate

- **TOKEN** — the identity substrate: handle namespace, device binding, *ihi* derivation, billing attestation. Everything below composes because it is all one identity substrate.
- **handle** — the user's chosen identity: any Unicode string, a shared secret given to contacts out-of-band, never transmitted by the network.
- **handle_seed** = `BLAKE3(NFC(handle))` — the **secret** local derivation root; never leaves the device.
- **handle_proof** = `spaghettify(handle_seed)` — the **public** presence/lookup key (memory-hard, ~1 s). The handle-layer *ihi*.
- **device_secret** — the device root. In software (interim) it is *tohu*'s `BLAKE3(machine_fingerprint())` — the stand-in for the *ira*.
- **oracle** — ferros's spawn-time function producing a process's *ihi* from its *mana* (`ihi = oracle(system_persistent_secret ‖ developer_pubkey ‖ option)`); see [ORACLE.md](ORACLE.md).

---

## The kernel

- **kernel** — the one privileged program: it owns the hardware, allocates arcs and enforces grants (on ARM it runs at EL2).
- **app** / **kist** / **process** — an app is what a person stows; its **kist** is what ferros runs of it: the developer's capsule taken in by this device, its signature checked, compiled once on the device into checked, optimised native code, and sealed into the vault ([KERNEL.md](KERNEL.md), "Stow, compile, seal, go"). Photon and Lumis are about to be the first stowed kists; the system settings is the one built in. A process is one running instance of a kist. Everything outside the kernel is a process; there is no "userspace", since the device has one identity and what differs between processes is only their grants. On the map each kist is a circle, a *kist circle* ([SHELL.md](SHELL.md)).
- **arc** — one base–limit pair: a contiguous span (offset and extent) on the wrapping ISOMEM address space, a piece of the ring, never a ring itself. A process holds one or more arcs (fragments are just more arcs), and a hardware grant is an arc of registers.
- **ring** — only for things that are literally circular: the vault's on-disk layout, and the two's-complement address space ISOMEM wraps (ring memory).
- **grant** — a permission held by a process; a process's grants are its capability space.
- **capsule** — the signed binary as the developer ships it ([ORACLE.md](ORACLE.md)); stowed, it becomes a kist. What a process is recognised to be is its *ihi*, not an "identity" of its own.
- **stow**: what installing is for a kist (owner, 2026-11-11: "the proper term for installing a kist is stow"): the capsule checked by the device's one stower, whatever carried it (the directory, a USB offer with `ferros send`), and put in the person's list once they say Stow ([KISTS.md](KISTS.md), "Stowing"). The code says it too since 2026-11-12 (KISTS.md "The rename").
- **levels** — numbered from 0 = most fundamental, as in PT where L0 is the medium. ARM's exception levels count the other way (EL0 least privileged), so EL names appear only where code touches the hardware.

---

## Crate roster

| crate | is | name |
|-------|-----|------|
| [`vsf`](../vsf) | Versatile Storage Format — the self-describing wire/storage encoding | — |
| [`voca`](../voca) | wordlist encoding of values — human-readable, unambiguous | vocable |
| [`ihi`](../ihi) | `handle_proof` / `spaghettify` — *mana* made outwardly verifiable | *ihi* (perceptible mana) |
| [`tohu`](../tohu) | device identity: per-platform oracle + frozen derivation; the software stand-in for *ira*/PIPE | *tohu* (a sign drawn from the formless) |
| [`manifestus`](../manifestus) | content-addressed storage engine (mirrored blocks, generation ring, COW HAMT) | manifest |
| [`miro`](../tools/miro) | reversible avalanching permutation with tunable secret/check split; seals a payload into an opaque codeword (see [MIRO.md](MIRO.md)) | *miro* (to twist strands into cord) |
| [`custodes`](../custodes) | K-of-N social recovery for total device loss | custodians |
| `photon` | the messenger — CLUTCH key ceremony, CHAIN rolling encryption, FGTW transport, RUA dead-drop | a quantum of light |
| *photon* (unit) | a message: discrete, quantized, arrives whole — "shoot me a photon" | the particle |
| *wave* | a voice call: continuous, real-time — "wave me"; an incoming call is someone waving | the wave; also the gesture |
| *beam* | a video call: a directed, continuous stream of light you can see by — "beam me" | directed light |
| *detected* | read receipt, consent-gated: no observation until the detector fires, and the sender learns nothing until the receiver's does; states run *in flight* → *arrived* → *detected* | the measurement |
| `fluor` | CPU compositor / GUI toolkit | fluorescence |
| `ferros` | the field — OS, kernel, oracle, vault, ledger, RUA | iron (Fe) |
| *portal* | the one boundary where every request to a device arrives as a signed exact VSF value, is checked against fleet-written grants, answered, and recorded; the terminal distilled (see [PORTAL.md](PORTAL.md)) | Latin *porta*, from PIE *per-* "to cross over" |
| `pipe` | the PIPE identity chip — patent + RTL; *whakaira*/*ira*/*wairua* in silicon | the wire interface |

---

## Interim ↔ endgame

The same split ferros draws everywhere ([ORACLE.md](ORACLE.md), [SEED.md](SEED.md), [PIPE.md](PIPE.md), [RUA.md](RUA.md)):

| primitive | endgame (PIPE) | interim (commodity silicon) |
|-----------|----------------|------------------------------|
| *ira* | begotten by *whakaira*, burned write-once, owner-witnessed | derived from the SoC **HUK** at EL3 — permanent, per-device, unextractable, but **vendor-provisioned** (the sovereignty gap *whakaira* closes) |
| *wairua* | fresh TRNG entropy in a volatile chip register | SoC TRNG read at boot into a crypto-engine key register (volatile, on-die); mlock'd RAM as fallback |
| oracle / *ihi* | kernel-mediated, rooted in the on-chip *ira* | `tohu` in software, rooted in `device_secret` |

The wire and the derivations are identical across the split, so the kernel/hardware service drops in under the apps unchanged.

---

## Proposed: the auth and fleet words (2026-10-31, not decided)

Drift found while building the auth flow (AUTH.md), each with a count of where the words are used now, for the owner to rule on. Nothing in the code or docs has been renamed yet; once a ruling is made, the rename is one pass.

| Thing | In use now | Proposed | Why |
|---|---|---|---|
| BLAKE3 over the encoded handle | `identity_seed` (713 in code), "identity seed" (111); this file says `handle_seed` (11), defined as `BLAKE3(NFC(handle))` | One word. Either `handle_seed` (it pairs with `handle_proof`, and this file already says it) or `identity_seed` (what the code says). Whichever, fix the formula here: it is `BLAKE3(VsfType::x(handle))` — NFC and the frozen Huffman codebook inside the `x` encoder (photon `types/handle.rs` `to_identity_seed`), not BLAKE3 over NFC bytes. | One word per thing. |
| What fgtw (the identity service) gets at pairing | "roots" (175) | Drop "roots": say what is carried — the seed and the proof. | The owner asked "roots = identity seed, phone only secret?": the word hides its contents. |
| The 32-byte secret only this phone holds (AUTH.md), in the identity key with the ira and the seed | "phone-only secret" (14); unnamed | A name, the owner's. Not "device secret": that is tohu's interim device root here (`device_secret`, 261 uses), a different thing. A candidate in the same register as *ira* and *wairua*: *muna* (te reo: secret, confidential) — to be checked. | A thing without a name gets three descriptions. |
| The handset | "the phone" (438), "the device" (823) | *device* everywhere (as this file and the attest screen's wording say), *phone* only where the handset itself matters (the cord, the glass). | The fleet holds laptops and desktops too. |
| The vault's two halves | "device class" / "identity class", "the person's space", "the person's part" | *device class* and *identity class*; drop "space". | AUTH.md's own terms. |
| A device coming into a fleet | join (1517 uses, many unrelated), bind (870), pair (2606, mostly unrelated), sponsor (330), add | A device **joins** a fleet; an existing member **sponsors** it; the pairing words are the join's check; once the chain names it, the device is **bound** (the kernel's op 3). | Four verbs for one ceremony today. |
| A device going out of a fleet | leave (Photon op 5), depart (fgtw `DepartReq`, 623), release (the kernel's op 4), remove (the fleet's consent), unbind (8) | The device **departs** (the request and the consent: one word for the protocol, fgtw's); the fleet **removes** it from the chain; the kernel **releases** the device class's hold (wipes the identity class). Drop "leave" and "unbind". | Five words for one exit. |
| "gate" | the hv boot gate (slot a/b's Ready?, Android once on ferros's word; HV.md), the Ready? gate (BOOT.md, ready.rs), the capsule gate (oracle.rs: a capsule spawns only once its signature proves its content), the production gate (`open` in service.rs) | Keep "the Ready? gate" for the boot screen; name the others for what they check: the *boot chooser* (hv), the *signature check* (oracle), the *production lock* (service.rs). | Four different gates in one boot. |
| attest / unlock | attest (1087), unlock (555) | Keep both, distinct: a person **attests** (types the handle at the attest screen); the identity class **unlocks** (its key is derived and held). | Already distinct; noted so they stay so. |
