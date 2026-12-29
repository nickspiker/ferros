# The fleet session (the first slice built; `facts` and `stow` run on a device 2026-12-29)

Status, 2026-12-08: the first slice is in code and tested on the host only ("The first slice" below): a computer as an origin, a ferros device with its person attested as the far device, the cable and the LAN as carriers, the verbs offers, log, console, facts, screen and restart.
Sections 0 to 6 are the design as proposed on 2026-12-07, kept; where the owner's answers or the build changed something, the section says so.
The screen followed the same day ("The screen").
The `sources` verb followed the same day too (docs/KOHI.md section 8: what each entropy source the kernel reads is worth, as measured; it measures and feeds nothing).
Device remote control, the switch that is off on a new device, followed the same day on ferros's answering side ("Device remote control, the switch").
Run on a device, 2026-12-29 (husky, riding the attest Photon holds on the computer): `session facts` over the cable and over the LAN, and `session stow` over the LAN, which stowed a kist with no tap in 21 s. Nothing else of this document has run on one.
The cable's own commands carried by a session followed that day ("The cable's commands over a session"), and ran on husky over the cable and the LAN, a kernel reload among them.
Not built: the anchor, the locked mode, the WAN, updates and settings as session ops (a stow is one since 2026-12-27, "The stow verb"), the person's sealed things, and any closing of what a bare cable does today.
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
And something to check with while locked: the identity service started at boot in a locked mode (it already runs locked after a lock: the Security page's, and until 2026-12-08 every approve's), holding only the device key and the anchor, answering only session requests; `ip` serves it while nobody is present, the one exception, as the Locate plan's responder.

**The far device's checks, in order:** the chain's genesis is the anchor's; the chain folds and is at least as far along as the anchor's head; the origin's device key is a current member and not locked; the fan-out header is signed by a current member and its revision is at least the anchor's; the epoch signature over the challenge verifies against that header's bundle.
A locked far device moves its anchor forward to a newer epoch on the rotating member's device signature (the owner, 2026-12-07: "Agreed on the newer epoch acceptance"; question 1).
As built, the proof is fgtw's `bridge` (fgtw BRIDGE.md): no challenge from the far device; the origin's hello names the far device and carries the origin's fresh X25519 half, signed by its device key and by the epoch bundle, and the far device's welcome carries its own half, signed by its device key. "The first slice" has the frames.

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
| 0 | USB | PT on the cable, built (the bridge, the installer's door); the session's carrier since 2026-12-08 (`ferros.fleet.session`) |
| 1 | LAN | PT on UDP A#4383, fgtw frames and beacons on A#4384, built between ferros devices while attested; the session's carrier since 2026-12-08 |
| 2 | WiFi direct, device to device with no network between | not on ferros; decided 2026-12-27, below |
| 3 | WAN, direct | not on ferros |
| 4 | WAN, relayed thru fgtw.org | not on ferros |
| 5 | BLE | not on ferros; decided 2026-12-27, below |

**The nearby radios (decided 2026-12-27; not built, a design owed).**
The owner asked for WiFi direct or BLE as carriers when the device checks out, and of where they sit in the order: "I like your idea better. direct would be if we did not have a LAN connect."
- WiFi direct is tried when the LAN does not answer, ahead of the WAN paths: two devices with no network between them, or a network that keeps its clients from seeing each other.
  A LAN already up costs nothing, a direct link takes seconds to bring up and may cost the device its network while it lasts, and its gain over a shared access point is about double at best.
- BLE finds a sibling nearby and carries a session only when nothing else answers. A large verb (a stow, an update, the screen) is refused on it with the reason said, never sent slowly.
- The session's proof is the same on every carrier, so these add no question of trust. What they add is a beacon a sibling finds the device by, which names nobody, as the LAN's beacons.
- Not specced: moving a session to a better carrier while it runs ("the first that answers kept" stands), and ranking by a measured rate.
- Not known: whether husky's and komodo's WiFi chips hold a direct link and the LAN at once, what ferros's WiFi driver needs for it, and what a Mac offers an app for either radio (Photon's side).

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
- **One listening endpoint while locked.** AUTH.md "Radios while locked" says no listening socket while locked; this would be the one: question 2 (answered yes, section 7).

The owner's answer on the relay (question 3) and what ferros lacks for each of these, read from the fgtw crate, are in "The WAN" below.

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
The owner, 2026-12-07 (questions 6 and 9): "All ops can be done remote with two exceptions, device removal and device addition. Both require the device modified in hand."
So every setting and every guard is a session op (attest at boot, allow unlocking and turning a guard off among them), and a device's removal (unbind, shred) and a device's addition stay on that device's own glass.

**Bringing a key for the person's things.**
The identity root is `BLAKE3-keyed(derive_key(ira), device-only secret ‖ identity seed)` (AUTH.md "The identity key"): only the far device has its secret, only the attested origin has the seed.
So an op on the person's things carries the seed, sealed to the session.
The far device's kernel derives the root as a typed unlock does (SYS_UNLOCK op 1), opens the one domain for that one op, and wipes the root and the seed (`keys::wipe_to_dram`) when the op ends.
It marks nobody present: the attest screen stays, init's `wait_person` is not rung, no kist starts, no touch reaches anything.
Nothing is held between ops, so no timer ends it and no message is needed.
The exposure: the seed crosses the network sealed, and a far device running hostile code learns it, as a typed attest there would give it.
The alternative is a change to the root so that a lesser key, derived one way from the seed, travels instead and the seed never leaves the origin: a migration on every device (question 5).

**The owner on question 5, 2026-12-08:** "Or send the key thru our regular Photon protocol. We have a device-device bridge in Photon already."
So the key for the person's sealed things travels device to device over the channel the fleet's devices already have. Not built; what that channel is, read from Photon and fgtw:
- Photon's device-to-device bridge treats each sibling device as a contact (`Contact::new_sibling`): a CLUTCH between the two devices' party ids, then a ratchet a message (`FriendshipChains`), the rows of kind BridgeOut (4), BridgeReset (5), BridgeCmd (6), BridgeCtl (7) and BridgePigeon (10). The friendship secret between siblings is the shared identity seed, and pigeon chunks are sealed under the fleet key. It is Photon's app code, not the fgtw crate's, and ferros's Photon (std/photon) is that same app.
- fgtw's `bridge` (the protocol this session is) is the newer one; fgtw BRIDGE.md section 6 item 3 says Photon's bridge is to move onto it, and that is not built.
- How the per-op key would ride: as the sealed argument of the op's own request. `Operator::ask` with a blob argument seals it under the session's blob key, which only the two devices of this session hold (their X25519 halves, each signed by its device key and the origin's by the epoch bundle). The verb's row says it takes a blob. No second channel and no second handshake.
- What the far device does with it: its identity service opens the argument, hands the key to the kernel with the op (by name, as "a verified session" is taken), the kernel derives the root as a typed unlock does, opens the one domain for the one op, and overwrites the root and the key when the op ends. Nobody is marked present.
- What fgtw lacks for this: no function seals a small secret to one device (`fanout_seal` wraps the fleet key for every member and needs the identity seed), which the session's blob seal covers; and the verb list has no row that takes a key (a row for the Photon session to add, or one under ferros's own domain).
- Still open, and the owner's: whether what travels is the identity seed itself (works with today's root) or a lesser key (needs the root changed). The channel is the same either way.

**Who checks.** The identity service verifies the session; the kernel takes its word for "a verified session", by name and never a kist's, as it already takes its word that the fleet consented to an unbind (AUTH.md "The consent is the identity service's to check").

## 4. The bare cable

Proposed: on an installed device the cable is only a carrier for the session (section 2); the install door stays as it is for a device with no ferros (no `ferros` partition, or no `init`).

The owner, 2026-12-07 (questions 4 and 7): "Yes, a cable is no greater auth than WAN. Identity is identity, I don't think it cares what brand of cable you have or if you have one..."; and 2026-12-08, of this section's table: "The bare cable response is good. No worries on that."
So the table below stands: the bare cable's reboot, its plain DIAG and door op 14 go, the door's state stays.
When: once a device has run the session (a later step, section 8). Nothing of it is built, and the first slice closes and changes nothing a cable does today.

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

**As built (2026-12-08), tools/ferros-bridge session.rs:**
- **The device key:** 32 random bytes in one VSF document (`ferros_kist::secret`, the developer key's codec, label `FERROS_BRIDGE_DEVICE`), at `--key PATH`, else `$FERROS_BRIDGE_KEY`, else `/mnt/Harbor/Code/keys/bridge/device.key.vsf`; made once by `session join`, its directory and file the owner's alone, never written over. The signer is `fgtw::pq::SigningBundle::developer(seed, label)`. The file is not sealed: fgtw has no derivation that fits (its `scoped_blob::self_kek` is derived from the device key itself, and its space key from the fleet key, which the device key is what opens), so sealing it under the handle would be a derivation of this repository's own invention. Question 8 stays the owner's.
- **The bind:** `session join` posts a bind request to fgtw.org (`fgtw::client::bindreq_put`) and prints the words (`fgtw::pair::masked_device_words`) to type on a fleet device behind "Not in range?". The add itself and its approve are that device's, as for any device.
- **The attest:** one function, `attest`, with one call site in each command: the handle read from the terminal (never an argument, the environment or a file; shown as typed), turned into the identity seed and the handle proof by fgtw's own function (`fgtw::roots::Roots::from_handle`, fgtw 8078980), and overwritten. Everything after it takes those roots and never a handle. **This function is the piece the owner's identity sketch replaces** (fgtw IDENTITY.md: the handle a key into a lookup table that returns a permanent identity key); nothing of the sketch's side is designed here.
- **The fleet key:** the chain fetched and folded, this computer a current member, the key opened from the signed fan-out with its own device key (`fgtw::client::recover_fleet_key`). The seed and the fleet key are in memory only and overwritten before the answer is shown.
The installer stays handle-free for installs; for an update of a device whose person has a computer in their fleet, it opens a session instead of the door's update ops.

## 6. What an attacker gets

- **A stolen locked device.** From the cable: the door's state, and the update's staging of ferros-signed bytes, which act on nothing without the handle typed on its glass. From the network: nothing without a verified session. The anchor holds public facts only.
- **A stolen attested device.** It is an origin until it locks (power loss only: no timers) or the fleet rotates away from it. It can read every device's log, land any capsule the stower accepts, install ferros-signed updates, restart, change device settings, and with its seed read the hold on every device. This is the owner's rule at its full width. The remedy is a revoke from any other device: the key rotates, and each far device refuses the old epoch once it has heard the new revision.
- **The cable alone.** On a device with no ferros, the install door, which installs only what the ferros key signed. On an installed device, the door's state and nothing that acts.
- **fgtw.org itself.** It sees addresses, timing and sizes, and relays ciphertext. It cannot sign an epoch proof (it never holds a fleet key). It can withhold, and it can serve an old chain or fan-out, which the anchor refuses. Its one forgery path: a fan-out header is trusted thru its rotator's device key, whose floor is the ira's unforgeability, the floor the chain already stands on; a party who knows a member's ira values could sign a header naming its own epoch bundle, and a locked far device that takes new epochs while locked would accept it. Question 1's strict answer closes that.

## 7. Questions for the owner, and his answers

The answers are in his words, dated; a reading that is not his is marked as one.

0. Is "holds the current fleet key on a device attested now" the authority you mean, and does Photon on the desktop, attested by its own rule, count as attested?
   **Read as yes** from 2026-12-07: "make the identity handle the auth, rustdesk style so we can control release builds with many of the same dev features"; "That way if I'm attested here you can get into this device"; "From anywhere. this whole cable plugged in thing is nice and all but :)". A computer running the bridge, with the handle typed on it, is such a device (section 5).
1. While locked, may a far device take a newer epoch after a rotation on the rotating member's device signature, or only the epoch it derived itself at its last attest there?
   **Answered 2026-12-07:** "Agreed on the newer epoch acceptance". A locked far device moves its anchor forward on the rotating member's device signature. Section 6's forgery path (a party who knows a member's ira values) stays open with it, as written there.
2. May the identity service start at boot in a locked mode, with `ip` serving it, as the one listening endpoint while locked?
   **Answered 2026-12-07:** "I'm pretty sure the identity service has to start at boot for this to work proper and not rely on a rustdesk service, yes?" Yes. The locked mode comes after the first slice; the device end is built as the one service for both modes (the session's end takes "what this device holds to check a hello with", which is its own epoch while attested and will be the anchor while locked).
3. The WAN relay: TLS on ferros first, or a plain relay at fgtw.org with the session's own seal?
   **Answered 2026-12-07:** "fgtw.org bootstrap last case for a relay. We have one setup already thru Photon for devices but ideally we mesh it and serve friends and remove the bootstrap so I'd make the bootstrap however you want for now and that's not a requirement." The coordinator's call on "however you want": a plain relay carrying the session's own sealed frames, so no TLS is needed on ferros for it. "The WAN" below says where fgtw's `pipe` fits that and where it does not.
4. Does the door's state (board, lock, commit) stay answered to a bare cable?
   **Answered 2026-12-07 and 2026-12-08:** "Yes, a cable is no greater auth than WAN. Identity is identity, I don't think it cares what brand of cable you have or if you have one..."; "The bare cable response is good. No worries on that." Section 4's table stands, the door's state staying.
5. For the person's sealed things: send the seed per op as proposed, or first change the identity root so a lesser key travels?
   **Partly answered 2026-12-08:** "Or send the key thru our regular Photon protocol. We have a device-device bridge in Photon already." The key travels device to device over the channel the fleet's devices have (section 3 says how it would ride). **Open:** which key, the seed itself or a lesser one. Not built.
6. Attest at boot on, allow unlocking and turning a guard off: remote ops, or kept to the device's own glass?
   **Answered 2026-12-07:** "All ops can be done remote with two exceptions, device removal and device addition. Both require the device modified in hand." Remote ops, all three.
7. Does op 14 (the log to any cable while attested) stay until the cable is only a carrier, or close now?
   **Answered with 4:** it goes with the reboot and the plain DIAG once a device has run the session; not now, and nothing is closed in the first slice.
8. Where does a computer keep its device key?
   **Open.** Proposed to him and not answered: a VSF file in the per-user configuration directory, sealed under a key derived from the handle. As built for now: a plain VSF file under the keys directory, the path overridable (section 5 says why it is not sealed).
9. Anything else that must stay on the device's own glass despite the rule?
   **Answered with 6:** device removal and device addition, and nothing else.

**Open after the first slice** (each blocks the step named):
- 5, which key travels (the person's sealed things).
- 8, the computer's key file: where, and sealed under what (before the installer window attests; the bridge works as it is).
- The screen's look: the visual is the frame before the present stage and carries none of the present's parameters ("The screen" says why); whether a visual should carry them, and as what fields, is a decision on VSF's visual.
- Whether a refusal should say why. As built the far device answers a hello it refuses with an unsigned reason (nobody attested, not a member, locked out, device remote control off): useful to the person at the bridge, and it tells a stranger with a network path that a ferros identity service is there and whether somebody is attested. A silent drop is the alternative.
- Which device, on a carrier that does not say: as built the far device answers "which device is this?" with its device key (public, in the chain) to anyone, attested or not.
- The log's personal entries: the session's log is the document the door's op 14 answers, the ledger's personal entries left out. An attested origin of the same person could be given them; not decided.
- A second origin while one session's log is being built is answered "failed" for the log (one at a time in the kernel's gate); whether to queue is not decided.

**The owner, 2026-12-08, on the bridge at a computer** (decided; what is built of each is said with it):
- The bridge rides the attest the computer already holds: "have it ride on the local auth/attest", and of the handle the bridge asks for on every command today, "bridge asks for your handle when you're already attested? That seems top priority."
  The shape: the bridge makes its own X25519 half, names the far device, and asks the Photon running on that computer for a signed hello; Photon answers only while its person is attested, and the session's secret stays the bridge's.
  The handle prompt, `session join` and the bridge's key file go once that exists (this answers 8 above: there is no key file).
  Built on the bridge's side, 2026-12-08 (tools/ferros-bridge session.rs, ferros_session `OperatorEnd::riding`, fgtw `bridge::Half`): it asks Photon's control socket first and holds no key of the identity when Photon answers; Photon's answering is not built, and until it is a Photon that gives no answer leaves the typed handle as before.
- No fallback: "No photon, no bridge, unless ferros, of course but technically we have pt so that covers it?"
  A computer with no Photon running opens no session.
  On ferros the holder of the attest is the identity service, which is there with or without the Photon kist; `pt` carries the frames in both cases and holds no attest.
- Any process of the same user can open a session as the person while Photon is attested, and he accepts it: "Yes, quite aware. If I'm attested, it should be able to control my entire fleet, hence why it's off by default for a new device."
- The switch is on the Security page of Settings since 2026-12-29 (the owner: "Device remote control is enabled but under people, that should prolly be under security."); it stood on the Fleet page until then, and wherever this document says the Fleet page's checkbox it is that one. Built, not run on a device.
- Device remote control is off on a new device until its person turns it on, and the switch gates both sides: "Gate both.", turned on "behind approve."
  A device answers no session until it is on there, and no hello is signed for a session opened from a device or computer until it is on there.
  It is the same switch as the remote terminal's: "I thought we built a gate in for remote terminal, which would probably fall under the same umbrella."
  That gate exists in Photon: the Shell switch (`bridge.shell` in photon src/ui/photon_app/bridge.rs: device-local, off by default, flipped on that device's own Security page), which today gates only the device answering a sibling's shell.
  Built 2026-12-08, ferros's answering side ("Device remote control, the switch" below; host tested, not run on a device): a ferros device answers no session until its person turns the switch on, behind an approve on that device's own attest screen (off is an approve there too), never from a session.
  Not built: Photon refusing to sign a hello with it off (fgtw's `Unsigned::BridgeOff` is the answer for it).
  Nothing to build yet: ferros's originating side, since no ferros device opens a session (the origin's end runs only in the bridge on a computer; build step 8 is where a ferros origin comes, and it is gated on this same switch then).
- The far device is picked from the fleet by name or a short form, never by typing its 32-byte identity: "We have to pick a machine out of our fleet, be able to enumerate so we don't always have to name by 32 byte hardware identity".

## 8. Build order

Changed on 2026-12-08 to the owner's priority (2026-12-07: "First actual priority is the bridge work to make the identity handle the auth, rustdesk style so we can control release builds with many of the same dev features. Remote screenshot, everything a user might want.").
Each step is tested before the next.
0. **The first slice (built, host tested, not run on a device):** a computer as an origin, a far device with its person attested, the cable and the LAN as carriers, the verbs offers, log, console, facts, screen, restart. Both ends attested, so no anchor and no locked mode.
1. **The first slice on a device:** the test in "The first slice", on the cable and on the LAN, on a production build.
2. **The screen** (built 2026-12-08, host tested, not run on a device): "The screen" below.
3. **The WAN:** the meeting place, IPv6 direct and the IPv4 punch, measured on the carriers; then the plain relay ("The WAN").
4. **The anchor**, written at the bind and at each adopt. Host tests: a previous owner's chain refused, a cut chain refused, an older fan-out refused, a newer epoch taken on its rotator's signature, an unbind or a shred ending it.
5. **The locked mode:** the identity service at boot, `ip`'s one exception; the log read from a locked far device; the kernel's gate then takes "a verified session" in place of "a person present".
6. **Update, the capsule landing and every setting** as session ops; the stower while locked.
7. **The cable only a carrier:** a production build closes the reboot, the plain DIAG and op 14 on the cable; the door's state stays.
8. **A ferros device and Photon as origins** (the same origin end, driven from the glass).
9. **The person's sealed things**, the key brought per op, by the answer to question 5.

## The first slice (built 2026-12-08; host tested; not run on a device)

**The parts.**
- crates/session (`ferros_session`, no_std): both ends over fgtw's `bridge`, the verb table, the carrier's documents, the facts document. Its tests wire the two ends in memory.
- payloads/fgtw session.rs: the far end in the identity service.
- kernel session.rs, and SYS_SESSION in process.rs: the gate.
- tools/ferros-bridge session.rs: the origin on a computer.

**The frames.** Every one is a complete VSF document with its provenance hash; a carrier moves whole documents and reads none.
| Document | From | What it is |
|---|---|---|
| `session_who` | origin | "which device is on this carrier?", for a carrier that does not say (the cable, a bare address) |
| `session_here` | far | its device key; signed by nobody, and trusted for nothing: the welcome proves it |
| `bridge_hello` | origin | fgtw's: names the far device, carries the origin's X25519 half, signed by the origin's device key and by the fleet's current epoch bundle |
| `bridge_welcome` | far | fgtw's: the far device's X25519 half, signed by its device key |
| `session_refused` | far | a hello that opened nothing, and why; unsigned, advice only |
| `bridge_ask` | origin | fgtw's: one request, sealed to the session, naming a verb by its identity and carrying the session's count |
| `session_blob` | either | a piece of a sealed blob: the request's count, the way, the place, the whole length, the bytes; any size of blob in pieces of the carrier's size (2^16 bytes), taken in any order |
| `bridge_answer` | far | fgtw's: sealed to the session, done, failed or nothing, and the hash of the blob that came with it |

**What the identity service checks**, in `fgtw::bridge::welcome`, with what this device holds while its person is attested (its device key, the chain it adopted, the epoch bundle its own fleet key derives):
- the hello is the bridge's document and names this device;
- the chain folds, and this device is a current member of the fleet the hello names;
- the asker's device key is a current member and not locked;
- the asker's device signature verifies;
- the epoch signature verifies against the bundle this device's own fleet key derives, so the asker holds the very key this device holds now.
A request is then taken only if it opens under the session's key and carries the next count (a replay, a wrong count and an altered request are all answered "nothing", the one answer every miss gets), and only if it names a row of the table.
With nobody attested on the far device every hello is answered "nobody here".
With device remote control off there (the default) every hello is answered "device remote control is off on that device", attested or not ("Device remote control, the switch").
At the far device's lock every session is dropped and its keys overwritten; at the origin's, its end is.
One session a carrier peer: a new hello from a peer replaces the one it had, and a job of the old one answers nothing.

**How the kernel learns "a verified session".** By name: SYS_SESSION (52) answers only the process named `fgtw`, never a kist, as the consented unbind does (AUTH.md "The consent is the identity service's to check"). The kernel folds no chain and reads no document.
| Op | What |
|---|---|
| 0 [entries] | ask for the device log with the ledger's newest entries (0: the console alone); only while a person is present, one at a time; the service loop builds it and rings bell 19 |
| 1 [buffer, length, byte] | the built document from that byte on |
| 2 | the held document dropped |
| 3 | a restart, only while a person is present; made by the service loop, after the cable's reader took the answer when the session came by the cable |
| 4 [buffer, length] | this kernel's commit, the slot booted, the running program set's id |
| 5 [buffer, length] | the oldest document a host sent over the cable |
| 6 [buffer, length] | a document for the host on the cable, one at a time: refused while the last is not read, the bell rung when it is |
| 7 | ask for the sources document (kernel sources.rs, docs/KOHI.md section 8); only while a person is present, one document at a time with op 0's; the service loop takes the asked readings, builds it and rings bell 19; read and dropped by ops 1 and 2 |
In this slice both ends are attested, so the log and the restart keep "a person present", the gate door op 14 has; step 5 is where a verified session alone opens them.

**The cable as a carrier.** One PT capability, `ferros.fleet.session`, answered by a production build too. Write: one document to the identity service ([1] no identity service runs, [2] the last document is not taken yet). Read: held until the service has a document for the host, or `STILL` at the end of a lease, and read again. The kernel passes bytes and reads none. No existing command of the cable changed: the reboot, the plain DIAG, the door and its op 14, the update ops are as they were.

**The verbs** (one table, `ferros_session::verbs::table`; the far device has no other list).
| Verb | Domain | Answers |
|---|---|---|
| offers | fleet | the identities of every row this device has |
| log | fleet | the `device_log` document (FLASHER.md "The device's own log"): console and every ledger entry the kernel's room for it holds, personal entries left out |
| console | fleet | the same document with no ledger entries |
| facts | fleet | a `device_facts` document: the kernel's commit, the board, the slot, the program set, time up, whether a person is present, and what else the identity service can see; a fact it cannot see is absent, never guessed |
| sources | fleet | a `device_sources` document (ferros_sources; docs/KOHI.md section 8): each entropy source the kernel reads with its family, its readings, what kohi's measure says of its last window and the credit it would have earned; measurement only, nothing of it feeds a key |
| screen | fleet | the screen as one VSF visual, taken fresh at the ask ("The screen" below) |
| restart | fleet | done, then the device restarts |
| stow | fleet | takes a kist's capsule as the request's blob; done once the device's stower has stowed it, failed when it refused ("The stow verb" below) |
Every row is a line of fgtw's own list, taken by name: offers, log and restart from the start, console, screen and facts since fgtw 68644df (2026-12-27), and sources since 8a1e1b8, where its line came to read as the entropy measurement ferros answers. ferros answered those four first under a domain of its own, which is gone.

**The bridge.**
- `ferros-bridge session join [--key PATH]`: once a computer. Makes the device key if there is none, asks for the handle, posts the bind request, prints the words for a fleet device's "Not in range?".
- `ferros-bridge session <offers|log|console|facts|sources|screen|restart> [--at ADDRESS[:PORT]] [--key PATH] [out.vsf]`: asks for the handle, opens the fleet key, takes the first carrier that answers (a device on the cable; else the first beacon of this fleet on the LAN; `--at` names an address and skips both), opens a session, asks, shows the answer (and writes the document to `out.vsf` when named; the screen is always written), and ends.
- It needs fgtw.org at each start (the chain and the fan-out); a computer with no network opens no session, cable or not.

**Tested on the host** (crates/session, 23 tests, real chain, real signed fan-out, keys made in the test): every verb answers (the sources with a synthetic document); the sources answered to no caller the session refused; a failed verb; a verb outside the table; a device not in the chain; a member on an older epoch after a rotation, refused until it attests again; a locked-out member; a replayed request; a replayed hello; a wrong count; after the origin's lock; after the far device's lock; an answer altered on the wire; a blob altered on the wire; pieces in any order; a piece that lies about the whole; a hello good only at the device it names; a session replaced; a session over the address a punch proved between two homes (below); and the screen, a synthetic frame encoded and carried in 2^9 byte pieces, every sample held to the code tools/screencap computes, a short or long frame refused.

**Not tested anywhere:** the kernel's gate, the cable's Write and held Read, the identity service's far end on its real carriers, the bridge's network carrier against a device, `session join` against fgtw.org.
**To run on a device, in order** (a development build first, then a production one; the computer joined to the fleet first):
0. `ferros-bridge session join`, the words typed on the device; then `session facts` on the cable with the person attested: the commit and slot match the build.
1. `session console`, `session log out.vsf` on the cable: the log reads as `ferros-bridge log kept` gives it.
2. The cable unplugged: `session facts`, then `session facts --at ADDRESS`, on the LAN.
3. `session log` on the LAN: 2^21 bytes in 2^16 byte pieces thru Photon Transport into the identity service's heap and out; watch its console for a refused transfer.
4. `session screen out.vsf` on the cable, then on the LAN ("The screen" has what to look at).
5. The device locked (a restart, nobody attested): `session facts` says "nobody is attested on that device".
6. `session restart` on the cable, then on the LAN: the answer arrives before the device goes.
7. The existing commands after all of it: `log kept`, `door`, `update status`, `reboot`, each as before.

## Device remote control, the switch (built 2026-12-08 on ferros's answering side; host tested; not run on a device)

The owner, 2026-12-08:
- "If I'm attested, it should be able to control my entire fleet, hence why it's off by default for a new device."
- Which side it gates: "Gate both."
- Where it is turned on: "Yes, behind approve."
- As relayed by the Photon session, 2026-12-08: "attest gated both ways"; and of what the one switch covers and its name, device remote control: "I'd put both under the same setting... terminal access and bridge-device access are becoming the same blob".
- "I thought we built a gate in for remote terminal, which would probably fall under the same umbrella." (That gate is Photon's Shell switch, section 7; ferros had none.)

**The name.** It is "device remote control": one setting for a terminal on the device and for the bridge working it, the words Photon uses for the same switch (fgtw's text, `SecRemote`), which ferros_lang's sixteen languages follow. ferros has no terminal to gate today; the fleet session is all the switch gates here.

**What it is.** One device setting, `remote_control` in the device's settings document (SETTINGS.md), 1 on, absent off: whether this device answers a fleet session from its person's other attested devices.
It is this device's own. Nothing of the identity's carries it, so it does not arrive with a restore or from another device.

**Where it is kept: the kernel, not a preference byte.** Both preference blocks are full (kernel process.rs, `PREF_WHITE` took the last free byte on 2026-12-04), so there is no preference index for it.
It is kept as the "require attest" guards are: a value in the kernel (settings.rs `REMOTE_CONTROL`) written into the device document, read and turned off thru one op of the existing unlock syscall (`SYS_UNLOCK` op 32; AUTH.md has the row), and never in a process's own memory.
`SYS_SET_PREF` cannot reach it at all, having no index for it.

**On: only by an approve.** The Fleet page's "device remote control" checkbox (payloads/map), under the deck's, asks the kernel for the approve (`SYS_UNLOCK` op 16, `ahau_core::approve::REMOTE_CONTROL_ON`, kind A#15, no number).
The attest screen comes up over the page, nothing locked (since 2026-12-08, AUTH.md "Approve on the attest screen"; Back on it leaves the switch as it was), and says "Approve: device remote control on. After this, your other devices can control this one." (ferros_lang `ApproveRemoteControlOn`, all sixteen languages); the kernel turns it on once the handle typed there is the person's (process.rs `approve_settle`) and writes the document.
There is no other writer of on in a production build.
A kept tag approves it as it approves every kind but attest at boot on (AUTH.md); whether this one should take the typed handle alone is the owner's, not asked yet.

**Off: an approve too.** The owner, as relayed by the Photon session, 2026-12-08: "attest gated both ways". The same checkbox asks for `REMOTE_CONTROL_OFF` (kind A#16), the attest screen says "Approve: device remote control off. After this, your other devices cannot control this one.", and the kernel turns it off once that attest opens. No syscall writes the switch, on or off: `SYS_UNLOCK` op 32 only reads it.
(As first written this day, off was one tap with no approve; that was changed before anything was committed.)
The kernel turns it off itself, with no approve since no person is asking, when the device is newly bound to an identity (service.rs, unlock op 3 on a device that was not bound) and when its device-only secret is renewed (an unbind, a shred): a device that changes hands, or is shredded and restored, starts with it off.

**The answering side** (crates/session `HostEnd::control`, payloads/fgtw session.rs `session_control`).
- The identity service asks the kernel for the switch (op 32, with its Unlock right) at each document a carrier hands it, and keeps no copy between two.
- Off, a hello is answered with the session's unsigned refusal and a new reason, `Why::RemoteOff` (A#8): "device remote control is off on that device: its person turns it on there, on its Fleet page, with an approve on its attest screen". The bridge prints it as it prints every refusal. It is said before "nobody is attested", so the origin learns of the switch whether or not somebody is attested there.
- The far device's end starts off (`HostEnd::new`) and opens nothing until the embedding says on.
- **Off while a session is open ends it at once.** The kernel rings the session's bell as the switch goes off; the identity service wakes, asks, and drops every session: their keys overwritten, what was queued for them thrown away, a job under way answered nothing, no closing message and no grace. A doorbell, no timer and no poll. When it is the person's approve that turns it off, the approve's own lock has dropped every session already; the bell is what ends them when the kernel turns it off itself.
- "Which device is this?" (`session_who`) is answered as before, switch on or off: the device key is public and proves nothing.

**The kernel's own part.** With the switch off SYS_SESSION refuses the log, the restart and the sources (ops 0, 3 and 7) as it does with nobody present, so the kernel does none of a session's work even for an identity service from before the switch. The cable's two ops stay, so the refusal reaches the host.

**The originating side: nothing to gate on ferros yet.** "Gate both." asks that no hello be signed for a session opened from a device with the switch off. No ferros device opens a session today (the origin's end, `OperatorEnd`, runs only in tools/ferros-bridge on a computer), so no code was written for it; a ferros origin (build step 8) reads this same switch before it signs. At a computer the signer is Photon, whose refusal is not built (section 7).

**What must go on a device together.** The kernel, the identity service (`fgtw`), the map and the attest screen (`ahau`).
- A new identity service on a kernel from before has no op 32, reads it as off, and answers no session at all.
- An identity service from before on the new kernel opens sessions whatever the switch says, and the kernel then refuses it the log, the restart and the sources while the switch is off; facts and the screen would still be answered.
- An attest screen from before shows the developer mode's words for a kind it does not know.

**How a development build differs.** A `device` document stored from the bridge is applied as it is (kernel service.rs `store_host`), so the bridge can write the switch on there, as it can attest at boot and the guards. A production build takes a store only thru the install door, while the device is not installed, and a switch written on there is turned off at the first bind.

**Tested on the host** (crates/session, three tests added to the first slice's): with the switch off no session opens, attested or not, the origin is told why, and "which device is this?" is still answered; turned on, a fresh hello opens a session and it is answered; turned off with a session open and a job under way, the session is gone, the job answers nothing, a request and a fresh hello are refused with the reason, and on again the old session stays gone. ahau_core's tests hold the two new kinds (their words, a number refused, applied by the kernel).
**Not tested anywhere:** the kernel's op 32, the two approves' applying, its bell at off, the reset at a bind, the document's field thru a boot, the identity service's asking, the Fleet page's row, the attest screen's words.
**To look at on a device:** a device after this build says "device remote control is off on that device" to `ferros-bridge session facts`; the Fleet page's row ticked after its approve, and `session facts` then answers; off approved, the next `session facts` is refused, the flash log saying "device remote control: off" (the approve's own lock has already ended every session by then); on thru a restart; off after an unbind and a new bind.

## The stow verb (built 2026-12-27; host tested; not run on a device)

The owner, 2026-12-08: "for stows and things, that shouldn't need a tap on the glass"; 2026-12-27, to stow and update as session verbs being built next, so a kist can be stowed on one of his devices from another over the cable or the LAN: "Sounds great! Go for it!"

`stow` is a line of fgtw's list that takes a blob: the kist's capsule, sealed under the session's blob key and carried in pieces (fgtw BRIDGE.md 5a).
It is the first verb with an argument, so the far device's end now takes pieces from an origin: before or after the request that names their blob, in any order, held only as bytes that arrived, and handed over once the seal opens (ferros_session `host`).

**What the far device does with it.** Nothing new is trusted: the capsule goes the way a capsule offered over the cable goes.
- The identity service hashes the opened capsule and hands it to the kernel a part at a time (SYS_SESSION op 8, 1 MiB a part, the form the cable's offer carries one in), with the asker's device key.
- The kernel puts each part into the device's `capsules.` and, after the last, offers the capsule to the stower as the session's (process.rs `offer_put_session`).
- The stower makes every check an offer gets (its hash and length, its declaration, every egg against the bundle the person's list pins, the kernel's code check and seal, a native kist's warrant on a production build), then stows it with no tap and with no measure more.
  An admitted computer's signed offer is held to "an update, not older"; a session is not, because the person asked for it, attested on their other device, with device remote control turned on here.
- The stower asks the kernel whose offer it is at each point it acts (SYS_OFFER op 3). The kernel answers "the session's" only while the person is present and device remote control is on; after either has ended the stower refuses it (`why::SESSION_OVER`).
- The session is answered done when the stower says stowed, failed when it refused or the offer ended any other way. The stower's reason is on the device's console; only done or failed crosses.
- Never silent on the device: a kept flash-log line names the device that asked and the capsule, and a status note goes on the kist's circle ("stowed with no tap, sent from your device ..."), as a signed offer's does.

**One at a time.** The kernel holds one offer, so a stow asked while another kist is offered and not ended (the cable's, or a tap still waited for) is answered failed.

**The carriers.** A capsule is many documents from the origin, so both carriers now move them one behind the other.
- The cable: a host's Write that comes while the document before is not taken is held by the kernel for its lease and taken when the identity service has taken that one, or answered STILL and written again. It was refused at once before.
- The network: the bridge sends each document when Photon Transport says the one before was taken, as the far device already sends its own.

**From a computer.** `ferros-bridge session stow CAPSULE [--at ADDRESS]`.

**Beside "Stow is a fact" below.** That design has a stow write the person's list and every device fetch the capsule itself; it is not built and still waits on the owner's review. This verb is the smaller thing: one capsule pushed to one device. The stower puts it in the person's list as it does any kist it stows.

**What must go on a device together.** The kernel, the identity service (`fgtw`) and the stower (`kists`).
- A new identity service on a kernel from before is refused its first part and answers the stow failed.
- A stower from before reads the session's offer as one nobody signed: it waits on the person's tap (or stows it in developer mode).

**Not built:** `update` as a session verb; `unstow`; a stow to a device with nobody attested on it.
**Open:** a piece is taken from any sender at the session's address before its seal is checked, so a sender forging that address on the same network can make the identity service hold bytes until the request's seal refuses them. The transport's own budget for a transfer is the only bound today.

**Tested on the host** (crates/session, three tests): a capsule in many pieces arrives whole in either order and is answered done only after the last piece; a refusal by the stower is the verb's failure and the session goes on; a stow asked with no capsule is no request; a capsule altered on the wire is answered failed and never handed over; a piece from a peer with no session or going the answer's way is dropped; a lock drops a stow waiting on its capsule.
**Not tested anywhere:** the kernel's ops 8 and 9 and its carry step, the session's offer and the stower's handling of it, the identity service's part pump, the cable's held Write, the bridge's one-at-a-time send.
**To look at on a device:** `ferros-bridge session stow some.capsule` over the cable and with `--at` over the LAN: the kist on the Deck with its note, the flash log's lines ("carried in by a verified session", "stowed with no tap, asked by a verified fleet session"); the same with device remote control turned off halfway, which must fail; a capsule with a bad signature, which must fail with the stower's reason on the console.

## The cable's commands over a session (built 2026-12-29; host tested; run on husky that day)

The owner, 2026-12-29, asked whether the bridge's commands work over the LAN and whether that is symmetric with the cable: "well, yes. that kind of symmetric too, I meant USB, LAN, WAN"; and to one verb that carries a cable command: "Sounds good!"

Every command the bridge has (a store put, a reload, `diag`, `deaths`, a kist's list) is a command of the cable: [cap 32][op][params] (ferros_cable `command`), sent to the kernel and answered by it.
`cable` is one verb that carries one such command: the request's blob is the command as the cable carries it, the answer's blob a `cable_reply` document holding the device's reply (ferros_session `cable`), or holding none when the device gave the command no reply at all.
It is the first verb of ferros's own list, under the domain `ferros` (fgtw BRIDGE.md law 4); it is no line of the fleet's list.

**The session only carries.** Nothing of the command is read on the way.
- The identity service hands the opened blob to the kernel (SYS_SESSION op 10) and reads the reply back (op 11); it parses neither.
- The kernel puts the command into the same command link the USB process feeds (ptlink.rs "A second way in"), so the service loop runs it through the same dispatch and the same checks. A production build answers over a session exactly what it answers over USB, and refuses the rest in the same words.
- The kernel's gate for the hand-over is the session's: a person present and device remote control on.
- So the session is strictly the narrower door: the cable needs a hand on the device, and the session needs a device of the person's fleet attested now, with the far device's switch on.

**One command at a time, two owners.** The link takes one command; each has its owner, the USB process or the identity service, and its reply goes to that owner alone.
- A session's command that comes while the link is busy is told so, and handed over again when the kernel rings (it rings when the link is free). No poll.
- A cable command that comes while a session's is in waits in the kernel, since the USB process takes a refusal as the kernel's failure and ends.
- An identity service that ended with a command in: its reply is dropped at its next hand-over. A USB process that ended leaves a session's command alone.

**Reply, then act.** A reload, a reboot and `diag android` answer first and act when handed over again. Over a session the identity service hands the command over the second time once Photon Transport says the answer's last frame was taken or given up on (the network), or once the answer is in the kernel's hands for the cable's reader (the cable). A lock or the switch going off in between: nothing acts.

**A long command's end** (`ferros.pt.held`) is read by carried commands as it is on the cable. The session's own documents going by on the cable no longer count as the host having moved on.

**From a computer.** `FERROS_AT=<address>` (or `FERROS_AT=cable`, the device on the cable reached by its session) before any bridge command: `FERROS_AT=192.168.1.222 ferros-bridge diag arcs`.
The bridge opens one session for the run at its first use of the device and every command goes through it (tools/ferros-link `carry`, tools/ferros-bridge session.rs `Carried`). The commands themselves are unchanged.
- `reload` over a session asks the device again at the same address after the restart, a new session, where the cable's waits for the attach.
- A command that speaks to the USB port itself (the raw packet tests, the vendor requests) says it needs the cable and ends.

**Not kept in the flash log:** a carried command leaves a console line only when it fails or acts. A session's stow, log and screen each leave a kept line; a run of carried commands is hundreds, each a flash write under the kernel's lock. What the person should be able to read afterwards of a session that carried commands is open.

**What must go on a device together.** The kernel and the identity service (`fgtw`). A new identity service on a kernel from before is refused the hand-over and answers failed; a new bridge to a device from before is answered that the verb names nothing.

**Not built:** the WAN as a carrier; picking a device by name, not address.
**Tested on the host** (crates/session, two tests): a command longer than a piece arrives whole and its reply comes back as the device gave it; a command the device could not hand over is the verb's failure and the session goes on; a reply document says "no reply" apart from an empty one; the verb's identity is no fleet verb's.
**Run on husky, 2026-12-29** (kernel 497AB5CE, the bridge riding Photon's attest):
- `FERROS_AT=cable ferros-bridge diag arcs`: answered, 18.6 s. Each carried command over the cable waits behind the session's own held read for its lease; the cable carrier is a check, never the way to work.
- Over the LAN: `diag arcs` four times, 1.0 to 4.6 s each (the session's opening included; one run soon after a boot took 50 s, not explained); `deaths 1`, 6.5 s; `store put` of a 1.7 MiB capsule, 34 s; a kernel `reload` of 7 MiB whole, 71 s (27 s to send and store, 26 s until the device answered a new session after the restart), ending "the seed started the kernel just sent, and it is marked proven".
- The plain cable on the same kernel: `kernel status`, `diag arcs`, `store put`, `reload`, as before.
**Slow, and why is not measured yet:** a large command moves at 50 to 200 kB a second over the LAN, against about 3 MB a second on the cable. The bridge sends one 64 KiB document at a time and looks at Photon Transport on a 64 ms tick.
**Not tested anywhere:** a cable command sent while a carried one runs (the kernel's waiting slot), an identity service that ends with a command in, a lock between a reply and its act, the commands with device remote control off, which must all fail.

## Beside the session: a computer admitted to stow with no tap (built 2026-12-09; host tested; not run on a device)

The owner, 2026-12-09: "get that tap to stow thing gone so you can do it without me. Ideally proper thru photon transport". The whole of it is KISTS.md "A signed offer"; this section says only where it stands against the session.

- **It is not a fleet session and not a member of the fleet.** The computer is admitted on ONE device, by that device's person on its attest screen, into that device's own settings document (SETTINGS.md `cli_host`). Nothing of it is in the identity space, nothing syncs, and the identity service (payloads/fgtw) neither reads nor writes it.
- **The same key file.** The computer signs with the Ed25519 half of the device key ferros-bridge keeps for the session (section 5; `$FERROS_BRIDGE_KEY`, else the keys directory's `bridge/device.key.vsf`), so a computer has one key. Being admitted here makes it no fleet device, and being a fleet device admits it to nothing here.
- **It does one thing.** A signed offer of an update to a kist already stowed is stowed with no tap. No op of section 3 answers the admitted key: no log, no update, no console, and nothing that adds or removes a device. Those stay the session's, behind device remote control.
- **Its carrier is the cable alone** (`ferros.host` and the offer's Exec, USB.md). No LAN or WAN carrier takes a signed offer.
- **Device remote control is untouched**, on and off. The kernel forgets the admitted computers at the same two moments it turns remote control off: the device newly bound to an identity, and its device-only secret renewed.

## The screen (built 2026-12-08; host tested; not run on a device)

The owner named it first (2026-12-07: "Remote screenshot, everything a user might want.").

**What it is.** The document tools/screencap writes, and no other: one VSF visual, one Display plane named `canvas`, VSF RGB, gamma2tanh at 16 bits, planar [3, height, width], titled "ferros screen". One encoder for it, `ferros_session::screen`, whose host test holds every sample to the code screencap computes for that working value.

**Where the frame comes from.** Display op 94, new:
- `[94][0]` → `[0][number u32][width u16][height u16]`: a frame taken fresh at the render thread's next pass, as op 30 and the helm's screenshot (op 84) take one, and kept in a frame of its own. The call is held until it is kept. It is never the offer (ops 84 and 85): a screen taken from afar does not replace what the person holds for a paste, and shows no degauss.
- `[94][1][number u32][byte u64]` → the frame's bytes from there on, 2^18 a reply, and an empty reply for a number that is not the frame kept.
- Answered to the identity service alone, on every build: the display asks the kernel who its caller is, and the kernel's word (`CALLER_IDENTITY`, new) is "the process named `fgtw` and no kist", the test SYS_SESSION's gate makes. Any other caller is answered `[4]`.
The identity service reads the frame in those replies, encodes the visual, seals it to the session and cuts it into 2^16 byte pieces, as it does the log. No size is fixed anywhere: the frame is the screen's width × height as the display says them.

**The grant.** init gives the identity service `use display` (its grant slot 11; ferros_shell). That is the plain right to call the display, the one every client holds, and nothing wider: no Settings right, no surface, so every system op of the display still refuses it. The identity service makes one call with it, op 94, and shows no window. What makes op 94 the identity service's alone is the display's check of the kernel's word, not the grant.

**What it shows, against the panel.** The frame is the display's finished composition in working values, before the GPU present stage. So it has what every window drew, the corners and the glass, with the headroom above white kept; and it has none of what the present adds for the room and the panel: no adaptation to the room's light (the ambient white point and brightness, the paper mode), no panel transform, no power law, no dither. It looks the same whatever room the device is in, and is not a picture of the panel's look at that moment.
The present's parameters at that moment are not in the document. vsf's `Visual` has no field for a display's state (its `Capture` is a camera's exposure), and a field invented here would be a format of this repository's own; text is not a place for numbers. For the owner, with VSF: whether a visual carries "as presented" parameters, and as what.

**Privacy.** The screen is the person's. It is answered only to a session the identity service verified, and that needs the person attested on this device (with nobody attested every hello is refused). Each screen taken leaves one line in the flash log, written by the identity service: "session: screen taken by device <the asker's device key, its first four bytes> over the network" (or "over the cable"). The log, the console and a restart leave the same line ("log taken", "console taken", "restart asked"), beside the kernel's own lines for the log and the restart. The asker is named by its key: the identity service keeps no names of the fleet's devices.

**Sending it.** A screen is about 24 MiB on the Pro (A#1344 by A#2992 pixels, three 16 bit samples each), some 370 pieces. Two things changed for that, for the log too:
- On the network the pieces go one at a time, the next when Photon Transport says the last was taken. Photon Transport names a peer's transfers in flight by one of 26 letters; the log's 32 pieces sent together would already have shared letters, which the first slice did.
- On the cable the kernel holds one document for the host at a time (SYS_SESSION op 6 refuses the next until the host has read the last, then rings the bell); the rest wait in the identity service's own memory, not the kernel's heap.

**Costs known and not measured.** The identity service does the whole screen inside its one loop: the display's take (one pass), 2^7 reads of the frame, the encoding, the seal. Nothing else of the identity service is answered meanwhile. Its memory while it does: the samples, the packed plane, the document, the sealed blob and the queued pieces, each about the document's size, freed as each step ends; its arc grows for them. The display keeps the session's frame (2^25 bytes on the Pro) from the first screen on, as it keeps the offer's.

**To look at on a device.** `ferros-bridge session screen out.vsf`: the file opens in a VSF viewer as the screen, the right way up, its colours as `screencap`'s of the same moment; the flash log has the "screen taken" line; the helm's screenshot still holds the person's own offer afterwards; how long the identity service's loop was held (its lap lines) and how far its arc grew.

## The WAN: what fgtw has, what ferros lacks, what must be measured (not built)

Read from the fgtw crate, 2026-12-08.

**What fgtw has, and ferros can link today.**
- `fgtw::traverse` minus its `session` module is no_std and already compiled into the identity service: candidates and their order (`gather_own_candidates`, `gather_peer_candidates`, `CandidateSet::best_pair`: a global IPv6 host first, then IPv6 reflexive, the IPv4 LAN, Wi-Fi Direct, the IPv4 reflexive last), the punch's two messages as VSF (`PunchMessage::Probe`, `ProbeAck`, the acknowledgement carrying the address the probe was seen from), and `ReflexiveState`, which learns this device's public address from what members say they saw.
- `fgtw::pipe` is a codec with no socket in it: the relay's URL, its challenge, the answer by the device key alone (`open_answer`), and the relay envelope (`build_relay_envelope`, `peel_relay_envelope`).
- `fgtw::phonebook`: a device's addresses as a record signed by its device key alone (`Record::sign_device_address_set`), so a locked device can publish one.
- The session itself is carrier-blind: its documents went over a punched path in the host test `a_session_opens_over_the_address_a_punch_proved_between_two_homes` (two homes, each behind a router that lets in only what its device sent toward; the far device's private address left out by the subnet rule; the acknowledgement teaching the far device its public address).

**What ferros lacks, each a build step.**
0. **Its own addresses, published.** Built 2026-12-16 (payloads/fgtw `announce_step`, announce.rs) and run that evening on husky and komodo: each said "phonebook: this device's address set published (A#2 addresses)", husky 1.9 s and komodo 1.2 s after its network came up. The identity service signs this device's address set (fgtw::phonebook `Record::sign_device_address_set`) and sends it to fgtw.org's phonebook as Photon does: one plain HTTP POST of a complete VSF document, one section `pb_put` with `rec` (the 256 byte record), `eggs` and `set` (fgtw::client `pb_put_doc`).
   - **Who publishes:** only a device bound to its identity's fleet with that identity's roots in hand. An unbound device, a locked one, or one with no handle typed publishes nothing, and that is no error. The record is signed by the device's own keys alone (Ed25519, with Falcon-512 and SLH-DSA when the fleet's chain says the device declared them); the identity's seed and the fleet key sign nothing.
   - **What is in the set:** what `ip`'s INFO says the device has, at the service's port 4383, each as an interface's address: the IPv4 address traffic leaves with when there is an IPv4 route, and the IPv6 global address when there is an IPv6 route (WiFi's when it has them, else the call's). Photon's rule for its own interfaces decides which go: no loopback, no link-local of either family, no CLAT block, IPv6 only when global or unique-local. No reflexive address is in it: ferros has learnt none (item 3).
   - **When:** at an edge, never on a clock: the device becoming bound with roots, Eagle time becoming known, the fleet's chain coming to hand, and each change of INFO's flags as `ip`'s watch (op 11) rings them (a route of either family coming or going, the cellular call, the person). A set the same as the last one published is not sent again. No timer (owner, 2026-12-16: "drop"): a try that gets no answer is made again at the next edge and not before.
   - **What is missed:** `ip`'s watch rings for the flags and not for the addresses, so an address that changes under unchanged flags is not published until the next edge: a new DHCP lease or IPv6 prefix on the same network, and WiFi coming or going while the cellular call is up with both families (the flags stay as they were while INFO's addresses move between WiFi's and the call's). Closing it needs `ip`'s watch to ring on an address change (payloads/ip, not built).
   - **What the worker answers:** `pb_ok` with `stored`, or an `error` section with a reason: `stale` (it holds a set of this device stamped at or after this one, so this device's clock stood behind the one it published by), `bad_signature`, `bad_record`. A refusal is said on the console and not tried again before the next edge. The `pb_put` answer does not carry the address the request came from (the handler ignores it); that is the `announce` op's answer, which is item 3's.
   - **Not built:** the single address record older readers take (`DeviceAddress`, which wants a public address ferros does not know), the record sent to fleet siblings directly, and a set published with nothing in it when the device has no reachable address (the last set stands at fgtw.org until the next one).
1. **The far device's addresses, fetched** by the origin (the bridge, over HTTPS, has what it needs; a ferros origin needs the same plain POST).
2. **The punch.** `traverse::session` (`PeerSession`, the validated path and its lifetime) is std only, for its clock; the identity service needs that state on its own monotonic time, or fgtw's made to take a time as an argument (a request to the Photon session). What a probe's signature covers is each app's today, not the crate's: ferros must sign what Photon checks (read Photon's `protocol.rs`), or fgtw should own it.
3. **A reflexive address before any member has answered:** fgtw.org's answer to the announce says the address it saw (Photon seeds from it); ferros reads no such field yet.
4. **The plain relay.** fgtw's `pipe` is spoken over a secure websocket: the envelope and the challenge fit a plain relay as they are (the answer needs only the device key, so it works locked), the websocket and its TLS do not. So either fgtw.org gains a plain endpoint that takes the same envelopes (over UDP, or a plain TCP stream with a length before each), or ferros gains TLS first. The owner left the bootstrap relay's form free and not a requirement; the coordinator chose plain. A request to whoever keeps fgtw.org.
5. **The relay kept open:** the one timer in all of this, a keepalive at the carrier's own idle deadline (fgtw's is 20 s against a path lifetime of 120 s, std only). The deadline must be measured on each carrier, not taken from fgtw's constant.
6. **The bridge:** `--at` takes an address today; a WAN origin fetches the far device's record and runs the same punch, then the relay.

**What must be measured on a device before any of it is believed.**
- Whether each carrier (the owner's SIMs) hands out a global IPv6 address, and whether its firewall lets in a datagram from an address the device has just sent to.
- Whether the IPv4 mapping is the same toward two destinations (a punch can work) or differs (only the relay works).
- How long an idle mapping lives on each, IPv4 and IPv6: the keepalive's deadline.
- What the modem's link suspend does to a held UDP path (docs/RESTORE-AUDIT.md "One kist of fourteen" found the cellular link suspended a second into a download).
- Photon Transport over a path with real loss and delay, for a 2^21 byte log in 2^16 byte pieces.

## Stow is a fact (design, 2026-12-08, for the owner's review; not built)

The owner, 2026-12-08: "for stows and things, that shouldn't need a tap on the glass", and "If I install a kist on one device, I'd hope it installs on another. That's how our recovery basically works now and our fleet sync. Pretty sure we need to distill that tho." The whole design is docs/KISTS.md "One list, every device"; this is the session's part of it.

- **The stow verb writes to the list, it does not push to a device.** `stow <capsule>` at a computer of the fleet adds the kist's fact (its capsule's BLAKE3, name, wants, source) to the identity space the attest's holder keeps (Photon on that computer, section 5), and the space goes to the siblings as it does for any change. Every device of the fleet then takes the kist by its own restore pass, with every check a restore makes. No device is named, no offer is made, nothing is asked on any glass.
- **The bytes** are answered by the computer while it is up: the attest's holder answers the fleet's `capsule_want` for capsules it stowed, from a local store. A device that hears no member falls to the developer's host by the entry, as a restore does.
- **Not a control verb.** A stow changes the person's list, which already syncs with "device remote control" off, so that switch does not gate it (recommended; open in KISTS.md). The terminal, the screen and the session's other verbs stay behind it.
- **What the session still does for a kist on one device:** nothing by itself. Start, stop and a card's switches are that device's, reached thru the screen verb when remote control is on there.
- **Unstow** from a computer is the fact removed, the same way.
- **What goes:** `ferros send` for a fleet's own computer, and `ferros-bridge kist stow`. `ferros send` stays for a sender outside the fleet, with its tap.
- **Needs first:** the holder's `capsule_want` answer and a write of a kist fact, neither of which a computer has today (Photon merges and forwards the space; nothing in it adds a kist or serves a capsule).
