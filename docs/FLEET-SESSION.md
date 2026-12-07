# The fleet session (proposal, not built)

Status: a design for the owner to read before anything is built (2026-12-07).
Nothing here is in code.
It is the first slice of PORTAL.md ("a request signed by a device ... the portal replays the chain"), with one rule added: the asker must be attested now.
Its precedent is AUTH.md "Locate (plan)": a locked device keeps the fleet's public keys from its bind and acts on a request only when it carries the fleet's signature.

## 0. The rule, and what it replaces

The owner, 2026-12-07:
- "USB, LAN, WAN, those are just connection priorities. Should never have been built USB specific for the bridge."
- "if this phone is in singapore and has a connection, I should be able to pull the log if I'm also attested on said other device in ... say alaska."
- "Far end need not be attested. If it's my device and I'm local and I'm attested, remote as long as it has connectivity is MINE."
- "All need consent. if they originate from my identity in texas to my laptop on my desk in Seattle, it better fucking work 100% of the time, every time. If I'm NOT attested on my device in hand in Texas, nothing gunna do shit from that device for me. I type my handle in? DING!"
- "Ownership, look it up."

Read as: authority is the attested device in hand (the origin); the origin's attest is the consent for every action; no press on the far device; an origin nobody has attested on does nothing.

What it replaces: the production USB surface, a gate per command tied to the cable (kernel service.rs, FLASHER.md "The install door").
Today a cable gets a reboot and a plain DIAG from anyone; a kist offer that the person accepts on the glass; the A/B update (door ops 8 to 12) with an approve on that device's attest screen; the device log (door op 14) whenever any person is attested there; and the install door while the device is not installed.
None of these knows who is on the other end, and none exists for a device that is not on the cable.
The proposal: one session, the same ops over every path, the cable only the shortest path.

## 1. The session

**The two ends.**
The origin: a device the person holds and is attested on now (a ferros device, Photon on Android, or a computer running the bridge or the installer as a fleet member, section 5).
The far device: any other device of the same identity's fleet, attested or not, needing only a connection.

**What can carry the proof today.** Three things exist:
- **The device key** (payloads/fgtw main.rs, `ira_key("fgtw device")`): Ed25519 with its post-quantum bundle, rooted in the ira, present while locked too. It says which device; it says nothing about anyone being attested. Its strength is the ira's unforgeability, and AUTH.md says of the ira: "it binds, it does not protect".
- **The chain** (fgtw fleet.rs): public, signed by members, folding to the current members, a revoked device folding as locked. An add is bilateral: the op carries the joining device's own signature naming the identity's slot, so a device is in a chain only by its own consent.
- **The epoch signing bundle** (fgtw pq.rs `epoch_bundle`): keys derived from the fleet key, whose public half rides every fan-out header (version 3), the header signed by the member that rotated the key. The crate's own words: "the keys a member proves current, unlocked membership with, to a stateless verifier that holds nothing but the fan-out header." On ferros the fleet key is held only while a person is attested (the identity service wipes it at every lock, AUTH.md "Unlocking and locking"), so a signature by this bundle means "attested now". It is published in every fan-out and nothing signs or checks with it yet.

**The proof:** at the session's start the far device sends a fresh challenge; the origin answers with its device key's signature and the epoch bundle's signature over that challenge, and hands over the chain and the signed fan-out header it holds.

**What a locked far device holds to check it: today, nothing.**
- Its device class has the bound mark, a yes or no in the device-only secret's document (kvault.rs), and never which identity it is bound to.
- The chain, the fleet key and the fan-out are under `fgtw.`, which is identity class: sealed under the person, unreadable while locked.
- The identity service does not start until a person is present (init `wait_person`), and `ip` serves nothing while nobody is present.
- Folding whatever chain the asker hands over is not enough: an unbind renews the device-only secret but not the device key, so a previous owner's chain, cut before the removal, still lists the device as a member.

**The smallest new thing: the fleet anchor.** One device-class record of public facts, written by the identity service at the bind and at every adopt while attested:
- the chain's genesis hash (which identity this device belongs to);
- the most advanced chain head it has adopted (its length and hash);
- the newest fan-out revision it has seen and that header's epoch public bundle.

Sealed under a key derived from the device-only secret, so an unbind or a shred (each renews the secret) ends it with no write.
And something to check with while locked: the identity service started at boot in a locked mode (it already runs locked after an approve's lock), holding only the device key and the anchor, answering only session requests; `ip` serves it while nobody is present, the one exception, as the Locate plan's responder.

**The far device's checks, in order:** the chain's genesis is the anchor's; the chain folds and is at least as far along as the anchor's head; the origin's device key is a current member and not locked; the fan-out header is signed by a current member and its revision is at least the anchor's; the epoch signature over the challenge verifies against that header's bundle.
Whether a locked far device may move its anchor forward to a newer epoch is question 1.

**Freshness, without a timer.**
- Every op carries a signature by the epoch bundle's Ed25519 key over the session's challenge, the op's count and the op's BLAKE3; the handshake alone carries the whole bundle (Ed25519, Falcon-512, SPHINCS+). Signing time on the device's cores is not measured.
- The origin's lock wipes the fleet key (fgtw `locked_out`), so it cannot sign another op. The authority stops at the lock, with no message to the far end and no deadline.
- The bound: an op already signed and sent finishes. The far device holds nothing past the op it is serving.
- What this does not stop: an attested device whose fleet key was rotated away by a revoke still signs under the old epoch. A far device refuses it only once its anchor holds the newer revision (heard from fgtw.org, from any member, or in a session). The bound there is how fast the rotation reaches each far device.
- Answers are sealed to the session: an X25519 pair at each end, the origin's half signed in the handshake, the far device's half signed by its device key, which the chain names. A relay carries ciphertext only.

## 2. Transports as priorities

The session sits above the carrier: the same signed frames over Photon Transport (PT) on every path, tried in order, the first that answers kept.

| Order | Path | Today |
|---|---|---|
| 0 | USB | PT on the cable, built (the bridge, the installer's door) |
| 1 | LAN | PT on UDP A#4383, fgtw frames and beacons on A#4384, built between ferros devices while attested |
| 2 | WAN, direct | not on ferros |
| 3 | WAN, relayed thru fgtw.org | not on ferros |

What FGTW gives: `fgtw::traverse` (sans-io: candidates ordered global IPv6 first, LAN, then IPv4 by hole punch) and `fgtw::pipe` (a relay socket per device at fgtw.org, bound by the device key's answer to a challenge).
Photon uses both; ferros uses neither (fgtw GRAPH.md: "a device outside the fold has no WAN path yet").

**The Singapore case.**
Cellular data works on ferros thru `ip`, IPv6 and IPv4 (STATUS.md, item 6), and the radios are up while locked (AUTH.md "Radios while locked").
Missing:
- **A meeting place.** The far device publishes its current addresses while locked, signed by its device key (the phonebook's announce), at each change of address. It needs only the device key, so it works locked.
- **IPv6 direct.** Carrier NAT is an IPv4 problem; most carriers hand out a global IPv6 address. Both ends sending at once opens a carrier's stateful firewall on many networks, not all. Not measured on any carrier here.
- **IPv4 behind carrier NAT.** Hole punching fails against the mapping most carrier NATs use; then only the relay works.
- **The relay.** `fgtw::pipe` is a secure websocket, and ferros speaks no TLS yet (GPS.md decided TLS is coming, staged). Either TLS first, or a plain relay at fgtw.org, the session's own seal being the confidentiality: question 3.
- **Keeping the relay open.** A carrier drops an idle mapping, so the far device's relay socket needs a keepalive at the network's own deadline: the one timer here, a measured deadline, not a poll.
- **One listening endpoint while locked.** AUTH.md "Radios while locked" says no listening socket while locked; this would be the one: question 2.

## 3. The ops

| Op | What the far device needs while locked | The person's sealed things? |
|---|---|---|
| Device log | the kernel's `device_log` document (FLASHER.md "The device's own log"), the ledger's personal entries left out as today; its gate becomes "a person present, or a verified session" | no |
| Restart | nothing | no |
| Update | the release and image signed by the ferros key, checked by the kernel as today (update.rs); the session's op stands where the approve on its attest screen stands today | no |
| Kist stow | the capsule into `capsules.`, which is the device's scope (process.rs), checked by the stower and the kernel as today; the kist and its answers are the person's (`kists.list`) and arrive from the identity space at the next attest, the origin writing the kist into the space itself; a locked device runs no kist anyway (AUTH.md "No identity, no device"); the stower must run while locked (new) | no |
| The hold's things | the person's `items.` domain keys (HOLD-API.md), made from the identity root | yes: the origin brings the seed |
| Settings | the device class ones (language, base, theme, guards, allow unlocking) need nothing, the op standing as the approve; the person's ride the identity space as today; attest at boot on keeps the seed, so it needs the seed brought (question 6) | only attest at boot |

Not session ops: unbinding or shredding the far device (each needs the handle typed on that device or the fleet's consent, AUTH.md); a revoke is already a chain op from any member.

**Bringing a key for the person's things.**
The identity root is `BLAKE3-keyed(derive_key(ira), device-only secret ‖ identity seed)` (AUTH.md "The identity key"): only the far device has its secret, only the attested origin has the seed.
So an op on the person's things carries the seed, sealed to the session.
The far device's kernel derives the root as a typed unlock does (SYS_UNLOCK op 1), opens the one domain for that one op, and wipes the root and the seed (`keys::wipe_to_dram`) when the op ends.
It marks nobody present: the attest screen stays, init's `wait_person` is not rung, no kist starts, no touch reaches anything.
Nothing is held between ops, so no timer ends it and no message is needed.
The exposure: the seed crosses the network sealed, and a far device running hostile code learns it, as a typed attest there would give it.
The alternative is a change to the root so that a lesser key, derived one way from the seed, travels instead and the seed never leaves the origin: a migration on every device (question 5).

**Who checks.** The identity service verifies the session; the kernel takes its word for "a verified session", by name and never a kist's, as it already takes its word that the fleet consented to an unbind (AUTH.md "The consent is the identity service's to check").

## 4. The bare cable

Proposed: on an installed device the cable is only a carrier for the session (section 2); the install door stays as it is for a device with no ferros (no `ferros` partition, or no `init`).

| Today's production USB | Proposed |
|---|---|
| Reboot (Exec), to anyone | goes |
| DIAG with no parameters, to anyone | goes |
| Kist offer, accepted on the glass | a session op |
| Device log (door op 14), whenever a person is attested | a session op (question 7: when op 14 goes) |
| Update, ops 8 to 12, approve on its own attest screen | stays for the person with no second device |
| Door state (Read [0]: installed, board, lock, commit) | stays, so the installer picks install or update (question 4) |
| Install door while not installed | stays |

**An update for a person with only the one device.**
The device on the cable is the device in hand, so it is the origin: the computer only carries bytes the ferros key signed (harmless on their own), and the approve on the device's own attest screen is the consent, as built today.
The restart after it cannot use the cable's reboot once that goes: either the approve says "update and restart" and the kernel restarts once the write is checked, or the person restarts from the About page.
**Their log:** a press on the device's own glass ("hand my log to this cable") replaces op 14 for them; anyone with a second device uses the session.

## 5. A computer as a fleet device

What exists: Photon on the desktop is a member of the owner's fleet, with its device key, the chain and the fleet key while it runs (IDENTITY-SPACE.md uses it as the sibling for the fleet source); the fgtw crate's std client is what it runs on.
What the bridge and the installer window need to be an origin:
- a device key of their own, and a place to keep it (a new place on the computer is the owner's decision, AGENT.md rule -1: question 8);
- a bind into the fleet once, by the add flow (a computer has no NFC: the touch-select over BLE, or the words behind "Not in range?");
- an attest at each start: the handle typed into the window, the seed and the fleet key in RAM only, wiped when it closes.

Considered and not proposed: the bridge asking the running Photon to sign for it, since any program of that user could ask the same.
The installer stays handle-free for installs; for an update of a device whose person has a computer in their fleet, it opens a session instead of the door's update ops.

## 6. What an attacker gets

- **A stolen locked device.** From the cable: the door's state, and the update's staging of ferros-signed bytes, which act on nothing without the handle typed on its glass. From the network: nothing without a verified session. The anchor holds public facts only.
- **A stolen attested device.** It is an origin until it locks (power loss only: no timers) or the fleet rotates away from it. It can read every device's log, land any capsule the stower accepts, install ferros-signed updates, restart, change device settings, and with its seed read the hold on every device. This is the owner's rule at its full width. The remedy is a revoke from any other device: the key rotates, and each far device refuses the old epoch once it has heard the new revision.
- **The cable alone.** On a device with no ferros, the install door, which installs only what the ferros key signed. On an installed device, the door's state and nothing that acts.
- **fgtw.org itself.** It sees addresses, timing and sizes, and relays ciphertext. It cannot sign an epoch proof (it never holds a fleet key). It can withhold, and it can serve an old chain or fan-out, which the anchor refuses. Its one forgery path: a fan-out header is trusted thru its rotator's device key, whose floor is the ira's unforgeability, the floor the chain already stands on; a party who knows a member's ira values could sign a header naming its own epoch bundle, and a locked far device that takes new epochs while locked would accept it. Question 1's strict answer closes that.

## 7. Questions for the owner

0. Is "holds the current fleet key on a device attested now" the authority you mean, and does Photon on the desktop, attested by its own rule, count as attested?
1. While locked, may a far device take a newer epoch after a rotation on the rotating member's device signature (works across revokes; the ira's floor), or only the epoch it derived itself at its last attest there (stronger; a rotation strands a locked far device until someone attests on it)?
2. May the identity service start at boot in a locked mode, with `ip` serving it, as the one listening endpoint while locked?
3. The WAN relay: TLS on ferros first, or a plain relay at fgtw.org with the session's own seal?
4. Does the door's state (board, lock, commit) stay answered to a bare cable?
5. For the person's sealed things: send the seed per op as proposed, or first change the identity root so a lesser key travels?
6. Attest at boot on, allow unlocking and turning a guard off: remote ops, or kept to the device's own glass?
7. Does op 14 (the log to any cable while attested) stay until step 4 below, or close now?
8. Where does a computer keep its device key?
9. Anything else that must stay on the device's own glass despite the rule (unbind and shred are kept local here)?

## 8. Build order

Each step is tested before the next.
0. **The device log between two attested ferros devices on one LAN.** The handshake (device key and epoch signatures over the challenge), the op, the sealed answer. Both ends attested, so no anchor and no locked mode yet. Tested first on the host with two identity services wired in memory (fgtw FLOWS.md's harness), then on two devices of one identity (the Pro and the 8a hold different identities today: a second device in the owner's fleet, his call).
1. **The anchor**, written at the bind and at each adopt. Host tests: a previous owner's chain refused, a cut chain refused, an older fan-out refused, an unbind or a shred ending it.
2. **The locked mode**: the identity service at boot, `ip`'s one exception; the log read from a locked far device.
3. **Restart, update and the capsule landing** as session ops; the stower while locked.
4. **USB as a carrier of the same session**; then a production build closes the reboot, the plain DIAG and op 14 on the cable.
5. **The bridge as a fleet member**, the handle typed at each start.
6. **WAN**: the meeting place and IPv6 direct, measured on the carriers; then the relay.
7. **The person's sealed things** with the seed brought per op.
8. **Settings** as session ops, by the answers to questions 6 and 9.
