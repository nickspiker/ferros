# What comes back at attest: an audit

Status: an audit of 2026-12-07, read from the code and the docs; nothing was changed and no device was touched.
Where a doc and the code disagree, the code is taken (the list is at the end).

The owner, 2026-12-07: "ideally these get hosted on cloudflare with their respective named hash in our settings so when I attest on a fresh device all my shit shows up WITH said respective settings for each kist and puck and contact list and deck and all the things."
The Pro was wiped and reinstalled that day and came back with the deck's layout only.
Today's fixes cover the capsule refetch, native kists by warrant, NFC tags, the GPU and the WiFi firmware; this is what else a fresh device does or does not get back.

## How a fresh device gets anything back

- The person types their handle; the device key is rooted in the ira (payloads/fgtw main.rs, `ira_key("fgtw device")`), so a reinstalled device is the same member of the fleet, and the fleet key comes back from the fan-out.
- The identity service (payloads/fgtw space.rs `space_load`, `space_ask_step`, `space_join`) pulls the person's identity space from the fleet (`space_want`) and fgtw.org (`space_get`, one fleet-sealed slot of 1 MiB), then every 4 s joins it to the device's copy (crates/space `sync`).
- The space holds exactly the twenty kinds in fgtw `src/space/kinds.rs` `ALL`: kist, kist answer, right default, deck place, deck view, deck sync, fleet departure, time zone, language, developer pin, do not disturb, person, kist people, chosen person, number base, self, person key, two image viewer switches, kept NFC tag.
  Since 2026-12-11 eighteen more, the settings that follow the person (SETTINGS.md "What follows the person"): require attest guard, keyboard layout, display white, theme, app scale, display dither, light scope, sound mode, sound class level, the two sound rules, kist sound, helm buttons, proximity wake, the torch's four.
  And the same day: sound alerts follow the media loudness, WiFi network, and kist may ask again (KISTS.md "Asking again").
- Anything not one of those kinds, and not derived again from the handle or refetched by its hash, does not come back.
- Nothing of it happens without a network. The person's networks are in the space since 2026-12-11 (built, not run on a device), but the space is reached over a network: a device with no cellular link has one network typed on the attest screen first.
- A kist's own domain is keyed from this device's identity root (the device-only secret and the identity seed) and the kist's identity (VAULT-OUT.md "Kist, per person"; kernel process.rs `domain_keys`, `KIST_DOMAIN_CONTEXT`): its bytes cannot be copied to another device, only read by the kist and written again there, and nothing does that today (IDENTITY-SPACE.md "Not in it").

## The table

| The thing | Where it lives today | Travels between devices today | Back at a fresh device's first attest, unattended | What is missing |
|---|---|---|---|---|
| **Fleet membership, the device key** | the chain on fgtw.org, the fleet key in the fan-out; `fgtw.chain`, `fgtw.fleet_key` identity class, kept only with unlock at boot | yes: fgtw.org's chain and fan-out (payloads/fgtw, fgtw `recover_fleet_key`) | yes, after the typed handle: the ira-rooted device key survives a reinstall, so the device is still a member (run on the Pro 2026-11-18) | nothing for a member; a device removed from the fleet needs a sibling's Add |
| **The person key** | the space, kind "person key", sealed under the fleet key | yes: the space | yes, unless the fleet key rotated without the fact being sealed again (IDENTITY-SPACE.md G0 to G2, open) | G0 (carry the fact across every key change), G1 (fgtw.org refuses a space under an old key), G2 (no push over a copy that does not open) |
| **The identity space itself** | `fgtw.space`, `fgtw.space_base` (identity class); fgtw.org's `space` slot; the fleet | yes: `space_push`, `space_want`, `space_put`/`space_get` | yes, once a network is up | a network first (WiFi below); the 1 MiB slot is a fixed ceiling (founding rule 3) |
| **The roster: kists and pucks, versions, capsule BLAKE3, source** | the space, kind "kist"; device copy `kists.list` (`kists.`, identity class) | yes: crates/space `snapshot`, `apply`, `value_of` (capsule, name, wants, source, version) | yes | nothing; the development channel a device follows (`map.follow`) is that device's own by design |
| **Each capsule's bytes** | `capsules.<blake3>` in the vault (device data); hosted at kists.fgtw.org/capsules/`<blake3>`.vsf (R2 `kists`) and the developer's `web` hosts in its entry (holdmyoscilloscope for the owner's own); a fleet device's `capsules.` | partly: payloads/kists `restore`, in order `fleet_get` (fgtw op 38), `entry_by_hash` and its `web` hosts, the kist's `source`, the directory, kists.fgtw.org by BLAKE3 | only for a BLAKE3 some host serves: a capsule stowed over USB (`ferros send` records no `source`, KISTS.md "Stowing" step 5) whose build was never published has no source; the fleet source needs another ferros device of the same person running a stower, and the desktop Photon does not answer `capsule_want` (IDENTITY-SPACE.md "The fleet source") | every capsule the person stows put on a host by its BLAKE3 (nothing uploads at a USB stow) |
| **The ferros warrants** | kists.fgtw.org/capsules/`<blake3>`.warrant.vsf | yes: hosted, `warrant_by_hash`, `bring_warranted` (payloads/kists) | yes for a warranted BLAKE3 that is uploaded (the first set: Mahere 7.9, Lumis 2.4D, Aemulus 2, Photon A2.0 and 9F.2; basecalc 0.3.3 is on no host); any other native build is refused | a warrant made and uploaded per new build before a restore meets it; the GPU service still refuses every kist's job on production (payloads/gpu serve.rs `UNCHECKED`), so Mahere and Lumis start without their GPU work |
| **Icons** | inside each signed capsule; decoded at stow by std/icondec into `kists.icons` and documents in `kists.` | no: made again from the capsule | yes once the capsule is back (icondec in the production set since aed93d46) | basecalc and the Clock have no icon source (KISTS.md "Icons") |
| **Trusted developers (pins)** | the space, kind "developer pin"; `pin` sections of `kists.list` | yes: `snapshot`, `apply` (`Is::Pin`) | yes; a restore whose pin has not arrived pins at its first kist (KISTS.md "Restoring on a production build") | nothing |
| **Answers to rights** | the space, kind "kist answer"; the wants' answers in `kists.list`, and `kept` answers of unstowed kists | yes: `snapshot`, `set_answer` | yes; nothing asked again (observed 2026-11-23) | nothing |
| **Whether a kist may ask again for a refused right** | the space, kind "kist may ask again" by the kist's developer and option; `ask_again` in the kist's entry of `kists.list`, and in the `kept` section of an unstowed kist | yes (built 2026-12-11, not run on a device): `snapshot`, `apply` (`Is::Again`), `set_again` | yes on the host (ferros_space `the_ask_again_switch_travels`: a reset device comes back with the switch as the person left it, and when they chose); a kist never chosen for holds no fact and may ask | the map, the stower and the identity service of this build together (an older stower's update drops the field); the path that asks is not built, so the switch has no effect on a device yet (KISTS.md "Asking again") |
| **Right defaults** | the space, kind "right default"; `kists.list` `defaults` | yes | yes | nothing |
| **A kist's people (all or chosen)** | the space, kinds "kist people", "chosen person" | yes: payloads/fgtw facets.rs `people_for` | yes | nothing |
| **A kist's sound level and mute** | the space, kind "kist sound" by the kist's thing; `kist_sound` and `kist_sound_identity` in the device settings document (kernel settings.rs, follow.rs) | yes (built 2026-12-11, not run on a device): the Sound page's dial and mute thru payloads/fgtw op 46, `space_follow_to_kernel` | yes while the device follows (the default): the kist's node is set, or added before it has played there | a stream playing when the level arrives keeps the one it started with |
| **Notes waiting (notifications)** | `\0notes.`, identity class, the kernel's vault (kernel notify.rs) | no: notify.rs says the fleet clears them, but nothing carries them | no | low; either a fact or the comment corrected |
| **The deck: each circle's place, size and turn (zoom is folded into the places at each release, map `Z_ONE`)** | the space, kind "deck place" (scope the fleet, or the device with its sync off); device copy `map.deck`, the fleet's not yet taken in `map.deck.synced` | yes: crates/space `snapshot`, `deck_write`, ferros_kept::deck `take` | yes (the Pro 2026-11-18 and 2026-12-06) | contact circles: ferros_kept::deck has `CircleId::Contact`, but the space's `Circle` names only settings and kists (no contact circle is placed by the map yet) |
| **The deck's view (where the camera is, its turn)** | the space, kind "deck view"; `map.view` | yes | yes | nothing |
| **Deck sync on or off** | the space, kind "deck sync", by device key | yes | yes: the device key survives a reinstall | nothing |
| **Developer mode** | `map.dev` (identity class), this device only (ferros_kept::map: not synced) | no, by design (2026-12-11: it stays the device's; its guard follows) | no: the twelve taps again | nothing |
| **Place-bound pucks' place (Tide, Sun, Moon, Compass, Weather)** | the puck's own domain, document `place`, the GPS cell (crates/puck rt.rs) | no | no, but refetched: the next fix while shown, the `gps` answer having travelled | nothing needed |
| **Compass calibration** | the puck's own domain, `compass` | no | no: calibrated again by turning the device | nothing (it is this device's magnetometer) |
| **Timer and stopwatch state** | the puck's own domain, `timer` (payloads/pucks timer.rs) | no | no | low; a running timer on one device is not seen on another |
| **Clock, Thermometer, Battery, Calendar** | nothing kept (payloads/clock, thermo.rs, battery.rs, calendar.rs store nothing) | not needed | yes: nothing to bring | the calendar's events are not built |
| **basecalc: base, digits, radians, the history** | its own domain, document `basecalc` (std/basecalc store.rs) | no | no | kist state that travels (below) |
| **Photon: people, conversations, friendship chains, avatars** | Photon's own domain (its kete over slot 5, person class on this device); Photon's own fleet machinery: the roster on fgtw.org's `fstate` slot, siblings' forwards and history recovery, the cloud contacts blob (photon src/storage/cloud.rs) | partly: between Photon clients by Photon's own sync; on ferros its blobs, relay, phonebook and announce were stubs (PHOTON.md, 2026-11-12); ferros's own people (kind "person", the People page) travel in the space and reach Photon at start (std/photon `Ev::Person`, fgtw facets.rs op 1) | partly at best: the people from the space yes; Photon's own contacts and chats never observed coming back on ferros (IDENTITY-SPACE.md "A reset, observed") | a run of Photon on the reinstalled Pro with a sibling Photon online, then whatever of its paths is still a stub on ferros |
| **Photon's alias signing bundle** | Photon's domain, sealed under the kist's ira key (std/photon main.rs) | no | yes in effect: derived again at launch | nothing |
| **Mahere: session, settings, scales, themes, tracks, ink, selections, areas** | its kete in its own domain, keyed by `ira_key("mahere vault")`, the device scope on ferros (mahere crates/mahere-store store.rs, mahere-ferros ferros.rs) | no | no | kist state that travels, or STORE.md part 4's move into the person's items once the hold syncs |
| **Mahere's map cells and fonts** | its domain, cached from the bucket | not needed | yes: fetched again over the network | nothing |
| **Lumis: settings, saves, the camera mount's pairing** | its own domain, kete under its ira key (std/lumis main.rs, mount.rs); stills and clips go to the hold | no | no | kist state that travels |
| **Kūaha: its choices** | its own domain (kuaha ferros main.rs) | no | no | kist state that travels |
| **The number base** | the space, kind "number base"; device document `base`, `base_follow`, `base_identity` | yes: payloads/fgtw `space_base`, `space_base_to_kernel` | yes while the device follows (the default) | nothing |
| **The language** | the space, kind "language"; `language`, `language_follow`, `language_identity` | yes: `space_lang`, `space_lang_to_kernel` | yes | the four languages Oxanium cannot draw read as English (SETTINGS.md) |
| **The time zone** | the space, kind "time zone"; `zone*` fields | yes: `space_zone`, `space_zone_to_kernel` | yes | nothing |
| **Do not disturb** | the space, kind "do not disturb"; `dnd_identity` | yes: `space_dnd_to_kernel` | yes | nothing |
| **Appearance: white (absolute, ambient, paper), theme, app scale, dither, light scope** | the space, kinds "display white", "theme", "app scale", "display dither", "light scope"; device document `white`, `theme`, `scale`, `dither`, `scope` with each one's `_identity` and `_follow` | yes (built 2026-12-11, not run on a device): the Appearance page and a pinch on a settings page thru payloads/fgtw op 45 (`space_follow`), `space_follow_to_kernel`, kernel follow.rs | yes while the device follows (the default) | a pinch inside a kist or on the attest screen sets this device only |
| **Brightness, names under circles, the circles' edges** | the device settings document | no, by design: the brightness is the moment's level (as the volume), no circle shows a name since 2026-12-11, the edges are a comparison switch | no | nothing |
| **Keyboard layout** | the space, kind "keyboard layout"; device document `layout`, `layout_identity`, `layout_follow` | yes (built 2026-12-11, not run on a device): the Keyboard page thru payloads/fgtw op 45 | yes while the device follows; a fresh device's attest screen shows Dvorak until the first attest, the person's from the next boot on | nothing |
| **Sound mode, each class's level, the silent and sleep rules, whether an alert follows the music; the torch's level, strobe, duty, timeout** | the space, kinds "sound mode", "sound class level", "sound classes that play in silent", "sound classes that play in do not disturb", "sound alerts follow the media loudness", "torch level", "torch strobe", "torch duty", "torch timeout"; the device document's fields with each one's `_identity` and `_follow` | yes (built 2026-12-11, not run on a device): the Sound and Torch pages and the quick row thru payloads/fgtw op 45 | yes while the device follows | a level moved by the volume keys (the alarm's, a call's voice's) is this device's until it is set on the Sound page |
| **The volume, where media and a call's voice play** | the device document (`volume`, `sound_media_sink`, `sound_voice_sink`) | no, by design: the moment's level, and this device's speakers | no | nothing |
| **The helm's buttons** | the space, kind "helm buttons"; device document `helm`, `helm_identity`, `helm_follow` | yes (built 2026-12-11, not run on a device): the Helm page thru payloads/fgtw op 45 | yes while the device follows | the attest-screen drawer's items (memory note attest_screen_drawer_preference) are not built: no drawer opens there and no setting holds them |
| **Allow unlocking** | the bootloader's flag, the last byte of `frp` (kernel frp.rs) | no | no, by nature: this device's bootloader | nothing |
| **Guards (require attest: charge cap, developer mode; start into until 2026-12-12)** | the space, kind "require attest guard" by the guard; `guards` in the device document with `guard_*_identity`, `guard_*_follow` | yes (built 2026-12-11, not run on a device), tightened only: a guard turned on is told thru payloads/fgtw op 45 and turned on at every device that follows; an off is written after its approve and turns no other device's guard off (AUTH.md "Require attest") | yes: every guard the identity has on is on from the first attest's first pull | the time between a fresh device's attest and that pull's end, if the network drops in it |
| **Proximity wake** | the space, kind "proximity wake"; device document `prox_wake`, `prox_wake_identity`, `prox_wake_follow` | yes (built 2026-12-11, not run on a device): the Power page thru payloads/fgtw op 45 | yes while the device follows | nothing |
| **Place depth** (how coarse the place a puck keeps is) | the space, kind "place depth"; device document `place_depth`, `place_depth_identity`, `place_depth_follow` | yes (built 2026-12-13, not run on a device): the GPS page thru payloads/fgtw op 45 | yes while the device follows | nothing; the place itself is the device's and is found again by its next fix |
| **Start into ferros or Android** | removed 2026-12-12 (owner: "ferros should always be default"; BOOT.md "Start into (removed 2026-12-12)"). Until then `start_into` in the device document and the kernel | no setting, nothing to follow | no setting | nothing |
| **Unlock at boot** | `unlock_at_boot`, and the kept seed `\0id.unlock` (device class) | no | no, by design: one device's risk, chosen on it by an approve | nothing |
| **Privacy indicators** | nothing kept: the kernel's table of rights in use, drawn live | not needed | yes | nothing |
| **Radios on or off, WiFi power save and band, network knobs** | the device document (`radios_off`, `radios_before`, `wifi_*`, `net_*`) | no, by design (2026-12-11: they stay the device's) | no | nothing |
| **WiFi networks and their credentials** | `wifi.cred` (identity class); `wifi.net` (device class, a network joined before attest; copied into the list of whoever attests since 2026-12-11, built, not run on a device, WIFI.md "The device's networks at attest") | yes, since 2026-12-11 (built, not run on a device): the kind "WiFi network", name and passphrase sealed under a key of the fleet key, for every network of `wifi.cred` that has joined (WIFI.md "Networks that travel with the identity") | yes, once the device is online some other way (cellular, or one network typed): the identity service writes them into `wifi.cred` at the first pull and the driver joins from it | the network typed on the attest screen (`wifi.net`) moved into the person's at attest; the fleet key rotation's one narrow loss (WIFI.md) |
| **The eSIM profile** | on the eUICC chip, not the vault; ferros's SGP.22 client is not built (WATEO.md) | no | not applicable: a profile stays on the chip thru a partition wipe | nothing ferros-side yet |
| **Bluetooth pairings** | none kept by the driver (BT.md "Pairing (later)"); Lumis keeps its mount's in its own domain | no | no | the `pair.` identity-class scope (AUTH.md "Next") and its travel |
| **The Android disclaimer's acceptance** | `\0android.disclaimer`, identity class, the kernel's vault | no | no | low: a production map has no Android page |
| **Kept NFC tags** | the space, kind "kept NFC tag"; each device's own wrap `\0tag.` (device class) | yes (fgtw 3a656ea; crates/space `TagFollow`) | yes, a wrap made at the first join after the typed attest | nothing |
| **The wallpaper seed** | `ahau.wallpaper`, derived one way from the identity seed (ahau_core `wallpaper_seed`) | not needed: the same on every device | yes | nothing |
| **The made wallpaper** | `map.wallpaper.made` and its key, identity class, per device by design (VAULT-OUT.md "First use"; payloads/wallgen) | no, by design (each screen its own size) | yes when wallgen meets a GPU service (the kernel's `spawn_wallgen`, `GPU_FRESH`), else the plain field | no setting picks the person's own picture or a new seed yet; one that did would need a fact naming it, or a hosted object by its hash |
| **The hold: photos (Lumis stills), RAW clips, Aemulus's cartridges and saves, Cal's captures** | the person's items domain in the vault process (ferros_items), RAW clips in single-copy extents; Cal's captures also on Harbor when tools/cal-pull.sh was run | no: STORE.md part 3's sync is designed, not built; no copy off the device (STORE.md question 9); the person's export (SYS_UNLOCK op 5) leaves the hold out and has no caller | no: a wipe destroys them, a reinstall finds none | the cards and bodies on a second device or a sealed copy off the fleet |
| **The ledger and the flash log** | the flash ring (kernel flashlog.rs, LEDGER.md stage 0) and the vault's ledger tenant, the device's | no | no, by design: the device's own history; its personal lines are keyed from the identity root and do not open after a reset (AUTH.md) | nothing |
| **Device firmware and calibration (GPU, WiFi, AoC registry)** | device class, refilled from the vendor partitions | not needed | fixed today (outside this audit) | nothing |

## What a fresh device does not get back, by how much it would be missed

0. **The hold: photos, RAW clips, Aemulus's saves, Cal's captures.** The one row that is lost rather than set again: one copy on one device, none anywhere else, and the owner has no second ferros device in his fleet. Smallest change: a sealed copy off the device, each body sealed under the fleet key and put on R2 by its BLAKE3 (STORE.md question 9, the owner's decision), with the cards as one fleet-sealed document beside the space, pulled at attest; bodies fetched on first open. Card sync to a sibling (STORE.md part 3) is the second half.
1. **Photon's contacts and conversations.** Photon brings them back by its own sync between Photon clients, never seen working on ferros, and parts of it were stubs there. Smallest change: no new design; run Photon on the reinstalled Pro with the desktop's Photon online, read what arrives, and unstub what does not (the `fstate` roster pull over Photon's ferros HTTP first).
2. **Built 2026-12-11, not run on a device (SETTINGS.md "What follows the person"); as the audit found it:** **The device settings: appearance (brightness, white, theme, app scale, names under circles), the helm, prox wake, guards, start into (removed 2026-12-12), the keyboard.** All in the device-class document, all at defaults on a fresh device; the guards being off is the one with a security cost. Smallest change: a fact kind per setting the owner calls his, set from the map thru the identity service as the base is (fgtw op 35, `space_base`) and written to the kernel at attest (`space_base_to_kernel`), each with the device's follow switch; never read from the device into the identity (settings_identity_to_device_only).
3. **WiFi networks.** Built 2026-12-11, not run on a device: a fact kind "WiFi network" that the identity service seals from and writes into `wifi.cred` at each join (WIFI.md "Networks that travel with the identity"). Left: the first network of a device with no cellular link is still typed, and the network typed on the attest screen is copied into the person's list at that attest (WIFI.md "The device's networks at attest"; built 2026-12-11, not run on a device).
4. **Capsules stowed over USB that no host serves.** Their circles stay grey whatever the list says. Smallest change: put every capsule at kists.fgtw.org/capsules/`<blake3>`.vsf (with its warrant if native) when it is sent (`ferros send` or kistcat), the owner deciding whether his own-key capsules are public (IDENTITY-SPACE.md "What is left").
5. **The other kists' own data: Mahere's tracks, areas, settings; basecalc's history and settings; Lumis's settings; Kūaha's choices.** Smallest change: one fact kind "kist state" keyed by the kist's developer and option, carrying a small VSF document the kist hands the identity service thru a new right, and a fleet-sealed object on R2 by its BLAKE3 named from the fact for anything past the space's size; or STORE.md part 4's move of Mahere's tracks and drawings into the hold, once the hold travels.
6. **Small state:** the timer, each kist's sound level, developer mode, notes, the Android acceptance. Smallest change: a fact kind each, if the owner wants them to follow him.
7. **A risk, not a gap: the person key after a rotation** (IDENTITY-SPACE.md G0 to G2). A fresh device that attests after a fleet key change can be left on "Waiting for your identity" with Photon blocked.

## Where the docs and the code disagree (the code taken)

- IDENTITY-SPACE.md's table and AUTH.md's identity-class table name the deck's copy `map.place.<label>`; the code keeps `map.deck` and `map.deck.synced` (ferros_kept::deck `KEY`, `SYNCED`) since 2026-11-20 and reads `map.place.*` once to migrate.
- KISTS.md "The stowed list" says the list carries each circle's `share` and `ring`; the list's fields are `capsule`, `developer`, `option`, `name`, `source`, `installed`, `version`, `channel` (ferros_kist `KIST_FIELDS`), and the places are the deck's.
- SETTINGS.md's table has no `scale`, `helm`, `net_family` or `net_link` (kernel settings.rs `FIELDS`, `KNOBS`), and opens with Photon's `display.base` as the identity's example, where the base is now the space's kind "number base".
- SETTINGS.md calls `start_into` the attested identity's standing choice; the code keeps it in the device document only, so it does not follow the identity. Moot since 2026-12-12: the setting was removed.
- The memory note identity_restores_the_device lists WiFi networks in the space; until 2026-12-11 no kind carried them, and since then "WiFi network" does (fgtw space/kinds.rs `ALL`).
- kernel notify.rs says a note follows the person and the fleet clears it on every device; nothing carries notes between devices.
- IDENTITY-SPACE.md "Built" says fgtw-bootstrap's space slot is not deployed; the run of 2026-11-18 pulled 48 facts from fgtw.org, so it is.

## The Pro, 2026-12-07, release Ter: A#14 capsules asked for, none back

Read from the device's two logs, the code and the public host; nothing run on a device.

- **The cause.** The cellular modem's CP crashed or reset itself A#22746 ms after its handshake, a few seconds into the first capsule's download (Kuaha, A#14175427 bytes): PHONE_ACTIVE fell and came back 4 s later with cp2ap_msg still G#83. The modem driver logged the line and went on: only CRASH_EXIT in cp2ap_msg ended its service. For the next hour every send ended "the CP did not raise CP2AP_WAKEUP", the call stayed marked up, ip kept routing to it, and no packet left the device ("tcp ... never opened", "DNS: AAAA no answer", "fgtw.org did not answer").
- **The 65 to 90 s between failures** is the stower's own stall (payloads/kists net.rs `STALL_S`, 32 s) twice a capsule, once for its developer's entry and once for the capsule, each on a connection that never opened, plus ip's resolver giving up after 7 to 9 s when the cached address had aged.
- **Fixed in the modem driver** (payloads/modem modem.rs): PHONE_ACTIVE fallen with the service online ends the service, as Android's driver takes that line, and main.rs brings the CP down and up again; the line is kept in the flash log with what the link was doing (suspends, the last suspend and resume, unanswered wakeups, the rings' cursors), since why the CP crashed is not known. A bring-up clears `LINK_DOWN`: a service that ended with its link suspended left it set, and every doorbell of the next bring-up would have been refused.
- **Fixed in the stower** (net.rs `lost`, ferros_kist::fetch `ended`): a connection that never opened is "no network (why A#1)", not "the download broke off (why A#11)".
- **Keep and Depth, "it is not where it is kept (why A#2)":** both of their fetches (the entry, the capsule by its BLAKE3) were answered with kists.fgtw.org's 404 page (A#27150 bytes of body, the A#27374 bytes ip counted); neither name is in `kists.vsf`. They were never published there, and the person's list names no other source that has them.
- **The host is sound:** `kists.vsf` A#102459 bytes, Kuaha's capsule whole in 0.8 s with its BLAKE3 right, its entry A#10069 bytes, byte ranges answered (206), a reader held to 16 KiB/s still fed after 50 s.
- **Not regressed since Zil:** payloads/modem, payloads/ip and the TCP and DNS crates are unchanged since 2026-11-27.

Open, for the owner:

0. **A failed restore was not tried again until the space moved or the page opened** (`restore_pass`'s rounds). Built 2026-12-08, not run on a device; see "One kist of fourteen" below.
1. **A broken download started over.** Built 2026-12-08 for one run of the stower: the rest is asked by byte range; see below.
2. **PHONE_ACTIVE has no interrupt line** in the driver's grants (the kernel adds the MSI and CP2AP_WAKEUP): the fall is seen at the next service pass, every 2 s with the screen on and up to 64 s in the dark, and a fall and rise inside that is missed. A wakeup the CP leaves unanswered is counted and said, and ends nothing.
3. **Why the CP crashed.** The next one leaves "PHONE_ACTIVE fell with the service online" in the flash log: whether the link was suspended, how long after the last suspend or resume, and whether frames waited in the rings.

## One kist of fourteen (the Pro, 2026-12-07 night, release Ter 630dc014)

The owner: "I only see one kist that has loaded thus far. I know the wifi and the cellular ain't that damn slow." And the next day: "Once I manually opened settings and went to deck, everything immediately loaded."
Read from the flash log of boots b8 to b13 and the code; nothing run on a device.

- **What the log shows.** b8, b9 and b10: the stower's pass at its start found no link and every capsule ended "no network (why A#1)", A#14 lines in a tenth of a second. b10 (a second pass, 6 s on, when the person's space settled), b11 and b12: Keep is answered 404 in 1.3 s ("it is not where it is kept", held back from the host on purpose), then the next capsule in the list's order is asked. In b12 that was Depth, A#521878 bytes in A#971 ms; then Kuaha, A#14175427 bytes, which never ended.
- **Why the fetch after Keep never ended.** In b10, b11 and b12 the modem's line "PHONE_ACTIVE fell" gives the link's last suspend: A#74593, A#38977 and A#31576 ms before the fall, which is 0.8 s, 1.2 s and 1.5 s after the stower's last line. The cellular link was suspended about a second into each capsule's download and never resumed; the CP fell 30 to 75 s later and 630dc014 restarted the device cold. Each boot began the list again from its first capsule and the capsule again from its first byte, so a capsule of A#14 MiB on a link good for a second could never come, and it stood before twelve others.
- **Which link.** ip leaves by WiFi when WiFi has an address, else by the call (payloads/ip, op 3 INFO). The log of these boots holds no line of a WiFi join; the suspends above say these fetches left by the call. Whether WiFi was joined later that night is not in what was kept (the camera's restarts had filled the log: docs/CAMERA.md "The laser ranger").
- **The cause of "one of fourteen".** Nothing tried the restore again. A pass ran at the stower's start and when the person's space moved, and after that only when the Deck page opened; a pass that ended for the network was owed to nobody. The owner's opening of the page was the first thing to ask again, and by then the network was there.

Built (2026-12-08; ferros_kist `retry` and `fetch`, payloads/kists; host tests `a_restore_the_network_failed_waits_for_a_link`, `a_broken_download_goes_on_from_the_same_url_only`, `a_range_resumes_to_the_same_capsule`):

- **A link coming up tries it again.** The stower holds one watch at ip (op 11, no ports: answered when ip's flags change) on a thread of its own (`link_watch`). A restore job that ends "no network" or "the download broke off" is owed (`State::owed`); the next change of the flags that leaves a route and a person there starts a fresh round. A link that came up while the job itself ran is counted (`UPS`) and starts the round at once. No clock and no count of tries: one more try for each link that comes up.
- **At start** the pass runs as before (the state begins with a restore wanted), and when it finds no link it is owed, so the first link up brings it.
- **No network ends the round's queue.** When a job ends "no network", the capsules still queued end with it and one line says how many wait, where each waited out the resolver (to 16 s) and a connection (32 s) to learn the same and wrote its own line.
- **A download that broke goes on by range.** When a connection breaks under a host that said `Accept-Ranges: bytes` for a body by its length, what came is kept (`Partial`: the hashes' state, the vault's pieces, the bytes after them) and the next fetch of the same URL sends `Range: bytes=N-`. A 206 is taken only when its `Content-Range` starts at N; a 200 is the whole and the capsule starts over; the whole is verified by its BLAKE3, its signature and the kernel's check at the end, exactly as one fetched in one piece. Kept in the stower's memory and the vault process's writer only: a restart of either, or of the device, starts that capsule over.
- **ip's eight watches** (`WATCHN`): the stower's is one more, for as long as it runs. Held today on a device after attest: fgtw's, the stower's, and one for each UDP socket a std application has open (ferros_rt; a TCP connection holds one only while nobody is present). A ninth has ip answer the oldest as things stand; that watcher asks again and the next oldest is answered: correct, and a loop of calls among the nine for as long as nine are held. Lifting it is not small: ip has no heap (its tables are fixed arrays; only a TCP connection's block is grown from the arc), so the watches, the KICKs latched for them and the sixteen readers a datagram marks by a bit each would have to move to grown blocks together. For the owner: whether ip gets a heap.

Open:

- **The order.** The round asks in the list's order, one capsule at a time, so a large capsule stands before the small ones behind it; smallest first, or pucks first, would have filled the deck in seconds on that night's link. The sizes are in the developers' entries, not the person's list.
- **Across a restart** a broken download starts over (above). Keeping it would take the hashes' state written to the vault, or the pieces read back and hashed again at the start.
- **Keep, Mahere and basecalc** are asked for at every round and answered 404 each time, two or three requests each.

## The Pro's A#14 capsules on kists.fgtw.org (2026-12-07, the owner: "publish all!")

The restore is by content address: a job is one capsule's BLAKE3 from the person's list, and no source is asked for a newer build of the same kist (payloads/kists `restore`, `restore_pass`).
So what the host must serve is the very bytes that were stowed.
The A#14 addresses were read from the Pro's log (their first four bytes in the icon pass, in the list's order) and every VSF file on the development box was hashed against them.

| kist | capsule | code | found at | on kists.fgtw.org now |
|---|---|---|---|---|
| Keep G#0 | `1952133f…7b99` | masked | toka/tests/apk/keep/build | not published, see below |
| Depth G#B | `3aa39550…68a8` | masked | target/kists | capsule, entry, listed |
| Kuaha G#2.1 | `ceceab9a…b9e2` | native, the ferros key's own | target/kists/warranted/published | there before: capsule, entry, listed |
| Tide G#E | `686a77d0…493b` | masked | target/kists | capsule, entry, listed |
| Timer G#B | `6e4a87c2…b837` | masked | target/kists | capsule, entry, listed |
| Thermometer G#B | `e9ff8102…83fa` | masked | target/kists | capsule, entry, listed |
| GPS G#B | `d773b3f6…5854` | masked | target/kists | capsule, entry, listed |
| Lumis G#2.6C | `cfc5f87b…4a31` | native | target/farm/lumis-target | capsule, entry, warrant, listed |
| Mahere | `09ef0bef…` | native | nowhere on the box | nothing: its whole address is not known here |
| Cal G#1B | `2df2f30a…68b7` | masked | target/kists | capsule, entry, listed |
| basecalc | `73291598…` | native | nowhere on the box | nothing: its whole address is not known here |
| Assay G#0 | `a43c2e06…a4bf` | native | assay/target | capsule, entry, warrant, listed |
| Aemulus G#0 | `74b30a14…f27d` | native | genesis-kist/target | capsule, entry, warrant (the directory lists Aemulus G#2, the newer) |
| Photon G#A0.1 | `e1656db0…5e4b` | native | target/photon.capsule.vsf | capsule, entry, warrant (the directory lists Photon G#A2.0, the newer) |

- **How:** each entry made with `kistcat entry` under its capsule's own developer key naming `http://kists.fgtw.org` as its host, the capsule put at `capsules/<blake3>.vsf` with wrangler, the entry appended with `kistcat publish` (the two older than the directory's entry were refused by the append, as it should, and put at `capsules/<blake3>.entry.vsf` by hand), and for each native kist `kistcat warrant` under the ferros key and its warrant put at `capsules/<blake3>.warrant.vsf`.
All of them are on the `kists` bucket, the owner's own kists too, since that host was the one this publish was for; holdmyoscilloscope holds none of them.
- **Checked from the host as the device fetches:** each capsule whole by its BLAKE3 with the hash right, a byte range answered 206, each entry and warrant byte for byte as signed, `kistcat verify` on the directory (A#16 kists, every entry verifying).
- **The warrants of 2026-12-07's first set cover none of these.** They name the builds the directory listed (Mahere G#7.9, Lumis G#2.4D, Aemulus G#2, Photon G#A2.0 and G#9F.2, basecalc G#3.3), and the list names other builds of all five.
- **Mahere and basecalc cannot come back by restore:** the builds the list names were written over by later builds and no copy is on the box, so there is nothing to publish and nothing to warrant.
A fleet device that still holds them would serve the bytes, but a production stow of native code needs the warrant, which is made from the capsule's file.
The way forward is the owner's tap: Mahere G#7.9 (`506ea08e…92ae`, on holdmyoscilloscope with its warrant) and basecalc G#3.3 (`dcff4114…6274`, published now with its entry beside its warrant) are in the directory, and a Stow or Update of each from the pandok on an attested device writes the new address into the person's list, which the fleet then follows.
The pandok offers Update only when the listed version is newer than the one stowed (ferros_kist `update_of`); if the list already says the same version under another address, `ferros send` of the published capsule is the other way.
- **Keep is held back:** its capsule is Google's Keep APK compiled by toka (A#120280842 bytes, signed with the ferros key), and putting it on a public host is giving out Google's program.
The file is there and its address matches; publishing it is one `wrangler r2 object put` once the owner says that is meant.
- **The directory moved with this:** Lumis's listed build went from G#2.4D to G#2.6C, and Depth, Timer, GPS, Cal, Assay and basecalc are listed for the first time, so other devices' pandok offers them.

## Depth, Mahere and basecalc (2026-12-08, the owner: "Depth, mahere and basecalc would be nice to get sorted and hosted.")

Done from the development box: fetches over http as the device fetches, the code read, one puck built and published; nothing run on a device.

| kist | hosted now | host | bytes | checked |
|---|---|---|---|---|
| Depth G#C, new | `e237c56e…0781` | kists.fgtw.org, capsule and entry, listed | A#521878 | fetched back whole, BLAKE3 right, a byte range answered 206, the entry byte for byte, the device's `admit` and production rule on the fetched bytes (masked, the ferros key's own) |
| Depth G#B, as before | `3aa39550…68a8` | kists.fgtw.org, capsule and entry, no longer the listed build | A#521878 | BLAKE3 right; the build of 2026-12-03, before bb87ad68 |
| Mahere G#7.9 | `506ea08e…92ae` | capsule and entry on brobdingnagian.holdmyoscilloscope.com/kists, entry and warrant on kists.fgtw.org, listed | A#35844956 | BLAKE3 right, a byte range 206, `admit` passes, `native::check` with the fetched warrant answers Warranted for a production build |
| basecalc G#3.3 | `dcff4114…6274` | kists.fgtw.org, capsule, entry and warrant, listed | A#11198004 | the same four checks, Warranted |

- **Depth.** The capsule hosted on 2026-12-07 was the build of 2026-12-03 and did not hold bb87ad68's change (the puck asking the ranger again every second after "cannot range").
Built at d4908fb9 as tools/pucks-kist.sh builds it (tools/ferros-masked-build.sh pucks puck_depth, 0 instructions refused; `kistcat kist` under the ferros project key with the same option and wants), at version A#12 where the hosted one was A#11, so the pandok offers it as an update.
Its entry made with `kistcat entry`, both put in the `kists` bucket with wrangler, the entry appended with `kistcat publish` ("taken: Depth version A#12 is listed").
The G#B capsule stays where it was, so a list that names it still restores.
The masked image's instructions grew by A#332 bytes against the image of 2026-12-03; the change itself was not exercised, there being no device in this.
- **basecalc** is a build of this tree from 2026-12-07 (std/basecalc 0.3.3).
Since then nothing under it changed but crates/sys gaining calls it does not make and fluor's multi-line text box, which it does not show.
Left as it is.
- **Mahere G#7.9 is Mahere 0.7.9 of 2026-11-27, and Mahere is at 0.7.35.**
The directory has listed that build since 2026-12-03 and the publish of 2026-12-07 warranted it as listed.
It is whole, signed and warranted, so it stows; by Mahere's own history it does not work on today's ferros: 0.7.27 (2026-11-28) is "relinked against fluor's doorbell touch" after the owner's "touches seem to be not working at all in mahere on ferros right now", when the Pro took the new touch server and display, and 0.7.17 took ferros's two-byte connection handles.
Not tried on a device.
Mahere cd2fc30 (0.7.35) does build against this tree (tools/mahere-build.sh, its output turned to a scratch directory): an image of A#35895912 bytes, never run.
A capsule of it was not made here: a native capsule is signed by `ferros-bridge capsule` (tools/mahere-kist.sh), and this session was told to run no bridge.
What is left is one run for a session that may: `tools/mahere-kist.sh` up to its capsule (the owner's developer key, Mahere's own version), `kistcat entry`, the capsule and entry to Mahere's host, `kistcat warrant` and the warrant to the `kists` bucket, `kistcat publish`.
That run was made twice on 2026-12-08, after the lines above were written.
Mahere 0.7.35 (G#7.23, `278f4be5…85c2`, from mahere cd2fc30) was listed in the morning with its capsule, entry and warrant.
Mahere 0.7.36 (G#7.24, `88be437d…968a`, A#35944044 bytes, from mahere bfe5671) was listed later the same day by the Mahere session, on the owner's word there, with the same chain; it reported the capsule, entry and warrant fetched back whole and the directory verifying.
Neither has run on a device: the listed build is 0.7.36, and the Deck offers "Update" over 0.7.35 and 0.7.9 alike.

**What the page offers, from the code** (payloads/map main.rs, the Deck page; stower.rs `update_for`; ferros_kist `update_of`; payloads/kists `stow`, `unstow`, `restore`):

- A kist in the person's list gets Update only for the newest listed release of the same developer and option whose capsule is another and whose version is greater than the list's.
The same version under another address is folded into "the rest is on the deck" and nothing is offered; an older one likewise.
- A kist not in the list gets Stow.
A Stow or an Update is the stower's op 3: the capsule by the entry's address, for native code the warrant from kists.fgtw.org by the capsule's BLAKE3, and then the list's entry for that developer and option written with the new address, source and version, which the fleet follows.
- So Depth is offered as an update on every device that has Depth G#B.
- basecalc is not offered: the list says 0.3.3 at `73291598…` and the directory 0.3.3 at `dcff4114…`.
- Mahere is not offered either, whatever the list's version: the build the list names was signed by tools/mahere-kist.sh with Mahere's own version, 0.7.9 or later (most likely 0.7.35, the version since 2026-11-29), and the directory's is 0.7.9.
- The restore goes on asking for the two old addresses at every round, and gets the 404.

**The owner's taps, in order** (the Pro attested, on a network, Settings, Deck):

0. Depth: its card or its row under the pandok says "Update"; tap it.
The list then names `e237c56e…0781` and the other devices follow.
1. basecalc: its card, "Remove from the deck", and again to confirm; then under the pandok, basecalc G#3.3, "Stow".
A puck's remove clears nothing it kept (its settings and history stay in its vault domain) and its answers are kept; its place on the deck is not.
2. Mahere, once a current build is listed (above): if that build's version is greater than the list's, its card says "Update" and that is the whole of it.
If it is the same version, as 0.7.35 would be: its card, "Unstow", and on the sheet tick "What it kept for itself" so it is kept (the sheet's default clears it: the downloaded map areas on that device), leave "all your devices", "Unstow"; then under the pandok, Mahere, "Stow".
Doing this now would stow 0.7.9.

**For the owner to decide:**

- **The same version under another address.** A build that is rebuilt without a new version can never replace the one a list names except by an unstow and a stow, and a list that names a capsule no source has is asked for at every round for good.
The smallest changes that would end it, either or both: `update_of` offering the listed release when the versions are equal and the capsule differs (one comparison; every rebuild at one version then shows as an update on every device); or the restore, when every source answers "not there" for a capsule, offering the directory's entry of the same developer and option at the same or a greater version on the kist's card ("Stow this build"), the person's tap as now.
Neither is built: the restore's exact-address rule is his.
- **A version raised for a rebuild.** basecalc could instead go out as 0.3.4 and be offered as an update with no remove; that is a change to std/basecalc/Cargo.toml and a new native build to warrant, not made here since the hosted build is sound and three taps do the same.
- **Keep** is still held back, as on 2026-12-07.
