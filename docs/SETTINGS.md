# Settings

What a person sets on a ferros device, where it is kept, and which way it is allowed to flow.

## Device and identity

A setting lives in one of two places:

- **The device** — the device's vault, in its settings document (below). It is what this device does for whoever holds it.
- **The identity** — the person's preference, kept in their identity space (IDENTITY-SPACE.md) and carried to every device of their fleet: the number base, the language, the zone, do not disturb, and since 2026-12-11 the settings of "What follows the person" below.

The two meet in one direction only. **When an identity attests on a device, the identity's preference is written to the device.** Nothing ever goes the other way: a device setting is never read and written into an identity's preference, whatever its value. A device can be set by anyone holding it; an identity's preferences are that person's own, and a device that someone else configured must not be able to change them.

A device setting sticks until it is set again — by the person holding the device, or by the next identity that attests.

## What follows the person (built 2026-12-11, not run on a device)

The owner, 2026-12-11, on finding his settings stuck to one device: "holy miss. how did that shipwreck happen?", and of the keyboard: "I dvorak ... That shit shows up on my new device? you think I'ma be thrilled?".
What is a person's choice belongs to the identity and follows them; a fresh device that attests comes up as theirs.

| Setting | Its fact's kind (fgtw space/kinds.rs) | Value | On the device |
|---|---|---|---|
| The guards: charge cap, developer mode | "require attest guard", by the guard's number: 0 the charge cap, 2 developer mode (1 was the start-into guard until 2026-12-12; a fact by that number is no guard and is not read) | on `u` | `guards`' bit; tightened only (AUTH.md "Require attest") |
| Keyboard layout | "keyboard layout" | `u` 0 Dvorak, 1 QWERTY | `layout` |
| The display's white | "display white" | `u` 0 absolute, 1 ambient, 2 paper | `white` |
| Theme | "theme" | `u` its place in the themes | `theme` |
| App scale | "app scale" | `i` 64ths of an octave, -64 to 64 | `scale` |
| Dither | "display dither" | `u` 0 or 1 | `dither` |
| Light scope | "light scope" | `u` 0 to 6 | `scope` |
| Sound mode | "sound mode" | `u` 0 sound, 1 vibrate, 2 silent | `sound` |
| Each class's level | "sound class level", by the class 0 to 3 | `u` sixteenths of an octave | `sound_down_media`, `_alert`, `_voice`, `_alarm` |
| The silent rule, the sleep rule | "sound classes that play in silent", "sound classes that play in do not disturb" | `u` a bit a class | `sound_silent`, `sound_sleep` |
| Whether an alert follows the music's loudness (owner, 2026-12-11: "Alerts follow music, sure") | "sound alerts follow the media loudness" | `u` 0 off, 1 on | `sound_follow`; its two fields here are `sound_alert_music_identity` and `sound_alert_music_follow`, since `sound_follow` reads as a follow switch and is not one |
| Each kist's level and mute | "kist sound", by the kist's thing `ht` | `u` level, `u` muted | a `kist_sound` field |
| The helm's buttons | "helm buttons" | `u` a bit a choice | `helm` |
| Proximity wake | "proximity wake" | `u` 0 or 1 | `prox_wake` |
| How coarse the place a puck keeps is (owner, 2026-12-13: "let's use morton, pick a default and let the user adjust"; the place itself never leaves the device this way) | "place depth" | `u` 0 the default, else the depth 6 to 14 | `place_depth` |
| The torch's level, strobe, duty, timeout | "torch level", "torch strobe", "torch duty" (`i`), "torch timeout" | as the device's | `torch_level`, `torch_strobe`, `torch_duty`, `torch_timeout` |

- **Where the choice is written.** The settings page (payloads/map) sets the value on the device as it always did, and then, while the device follows the identity for that setting, hands the choice to the identity service (payloads/fgtw op 45 [the setting's number][the value], op 46 for a kist's sound), which writes it into the person's space as a fact stamped past its last write, and out to the fleet and fgtw.org. The quick row's sound mode and torch level and a pinch on a settings page go the same way.
- **How it reaches a device.** At every join of the space (at attest, and whenever a sibling's change arrives) the identity service writes each fact's value to the kernel (SYS_FOLLOW op 0; op 3 a kist's sound), which only the process named fgtw may call. The kernel keeps it in the device's document as `<name>_identity` (`kist_sound_identity` for the kists).
- **The rule** (ahau_core::follow `arrives`, host-tested; kernel follow.rs): the identity's value is put into effect when it differs from the one last kept on this device, and the device follows. A fresh device has kept none, so it takes every one at its first join. A choice made on the device stands until the identity's value next changes.
- **Follow or not.** Each setting has its own switch in the document, `<name>_follow` (absent or 1, the device follows; `kist_sound_follow` for the kists' sound), set by SYS_FOLLOW op 1 with the Settings capability. A device told not to follow keeps its own and tells the identity nothing; told to follow again, it takes the identity's value at once. On the pages one row, "follow my identity", turns a page's settings over together: Appearance (white, theme, scale, dither, scope), Helm, Keyboard, GPS (the place depth, the row inside its group), Power (proximity wake), Sound (the mode, the levels under the volume, the rules, the alerts' follow of the music, the kists' dials), Torch. The guards have no row yet (their words are not written in the sixteen languages): `ferros-bridge diag "pref guard_charge_cap_follow 0"` and the like on the bench, as `diag "pref <name>_follow 0|1"` for every one.
- **Nothing flows up on its own.** No call hands the identity service a value of the device's document. A choice reaches the space only from a settings page, the quick row or a pinch on a settings page, at the moment the person makes it on a device that follows. A value set any other way (the volume keys moving the alarm's level, a pinch inside a kist or on the attest screen, `diag pref`, a stored document) is this device's alone.
- **Which pattern.** The four before these differ: the base, the language and the zone keep the device's own choice apart and let the identity's rule while the device follows; do not disturb is the identity's alone, kept as the device's value. These take do not disturb's storage (the value in the device's own field is the one in effect) with the three's follow switch, and the rule above in place of "the identity's rules while following". The reason is their writers: the base has one, its settings page, which asks the identity service instead of the kernel while the device follows. The app scale is pinched inside any kist and on the attest screen, the alarm's level moves under the volume keys, a slider is live under a finger, and a person with no network must still be able to change the theme. Under the base's rule each of those would change nothing on a following device.
- **Before attest.** A device that has attested before shows the person's settings from boot (they are its document's own values). A fresh device shows every default (Dvorak, grey, absolute, sound, no guard) until its first attest's first pull.
- **A choice made before the first pull, or with no network**, is set on the device and not written into the space (the identity service answers "not yet", as it does for the base); it is this device's until the person chooses again.
- **Stay on the device**, by design: unlock at boot, allow unlocking, the radios on or off and the WiFi and network knobs, developer mode itself (its guard follows; the setting does not), the volume and the brightness (the moment's levels: the brightness is the slider's stop for the room at hand, moved from the quick row, set aside by paper), where media and a call's voice play (this device's sinks), the charge cap (this device's battery), compass calibration, the made wallpaper, the computers admitted to stow, device remote control.
- **Not a setting, and the person's:** the WiFi networks joined. The radio and network knobs above stay the device's; the list of networks travels as facts of the space the way the kists and the kept tags do, not thru this table (WIFI.md "Networks that travel with the identity"; built 2026-12-11, not run on a device).
- **Not carried, and not asked for:** names under circles (no circle shows a name since 2026-12-11), the circles' edges and their filter (comparison switches).
- **Not built:** the attest-screen drawer's items (the drawer does not open on the attest screen, and no setting holds its items; when it is built its items are one more kind). A stream already playing keeps the kist level it started with when the identity's arrives (the audio service reads a kist's node at a stream's start).
- **Room** (founding rule 3): 23 facts of about 150 bytes and one more a kist that has a level set, against the space's 1 MiB slot at fgtw.org, which is a fixed ceiling already listed (RESTORE-AUDIT.md) and is not moved by these. The kernel holds one word a setting in a table the size of the list of settings (the list is the build's, not the person's data) and the kists' sound in a list.

## How the device keeps them

One spec VSF document in the vault under the key `device` (ferros_kernel `settings.rs`, since 2026-10-27; owner: "All device settings should be proper spec VSF for aid in vault storage"): a section `device` with a typed field per setting, stamped with its Eagle time and a provenance hash. It replaced the raw one-byte `device.*` keys, which nothing reads any more.

| Field | Type | Values | Absent |
|---|---|---|---|
| `base` | unsigned | tatau's code: 10 arabic, 12 DMS, 16 hex | DMS |
| `labels` | unsigned | 0 off, 1 on | 0 |
| `brightness` | unsigned | 32nds of a stop below the brightest white, 0-255 (whole stops 0-8 until 2026-11-08) | 2 |
| `dither` | unsigned | 0 spatial and temporal, 1 spatial only | 0 |
| `circle_edges` | unsigned | preference 8: 0 smooth (the smoothstep across the circles' one-pixel ring), 1 linear (fluor's ramp in the squared distance); the mark "Smooth circle edges" on the Appearance page under "Temporal dither" (owner, 2026-12-09; docs/PUCK-LAYERS.md) | 0 |
| `circle_filter` | unsigned | preference 9: the filter the deck's circles are read thru, 0 linear (four texels a pixel), 1 nearest (one); the mark "Bilinear circle filter" on the Appearance page under "Smooth circle edges" (owner, 2026-12-13; docs/PUCK-LAYERS.md) | 0 |
| `place_depth` | unsigned | preference 10: how coarse the place a puck keeps is (docs/PUCKS.md; owner, 2026-12-13: "let's use morton, pick a default and let the user adjust"): absent or 0 the default (depth 10 of vsf's Morton-coded Dymaxion cell, some 6.9 km across), else the depth, 6 (some 110 km) to 14 (some 430 m); the GPS page's radio group. The person's, following the identity ("What follows the person" above, kind "place depth") | 0 |
| `theme` | unsigned | an index into ferros_sys::theme::THEMES | 0 |
| `prox_wake` | unsigned | 0 off, 1 on | 0 |
| `scope` | unsigned | 0 off, 1-6 the light scope's channel | 0 |
| `layout` | unsigned | 0 Dvorak, 1 QWERTY with Q on the bottom row (honeycomb) | 0 |
| `<name>_identity`, `<name>_follow` | unsigned | For each setting that follows the person ("What follows the person" above; ahau_core::follow `ALL`: `layout`, `white`, `theme`, `scale`, `dither`, `scope`, `sound_mode`, `helm`, `prox_wake`, `torch_level`, `torch_strobe`, `torch_duty`, `torch_timeout`, `sound_down_media`, `sound_down_alert`, `sound_down_voice`, `sound_down_alarm`, `sound_silent`, `sound_sleep`, `guard_charge_cap`, `guard_developer`, `sound_alert_music`, `place_depth`): the identity's value as its service last wrote it, never read back into the identity, and whether the device follows it (0 it keeps its own). `sound_mode` is the stem for the field `sound` and `sound_alert_music` for the field `sound_follow`, the alerts' knob, whose own name reads as a switch of this kind | none yet; 1 |
| `kist_sound_identity`, `kist_sound_follow` | repeated: `ht`, unsigned, unsigned; unsigned | the identity's level and mute for each kist as its service last wrote them, and whether the device follows them | none; 1 |
| `unlock_at_boot` | unsigned | 0 off (the handle is typed each boot, nothing of the identity on disk), 1 on (the seed is stored so the device unlocks without typing). On and off only by an approve on the attest screen (AUTH.md "Approve on the attest screen", owner 2026-11-24): the kernel writes it as the approve settles; SET_PREF refuses it | 0 |
| `guards` | unsigned | The "require attest" guards (owner, 2026-11-24; AUTH.md "Require attest"; ahau_core::approve::guard), a bit each: 0 the charge cap, 2 developer mode (bit 1 was what the device starts into until 2026-12-12, and is dropped as any bit no build knows). While a guard is on its setting changes only by an approve on the attest screen. On in one tap (SYS_UNLOCK op 19), off by an approve; a bit no build knows is dropped as the document is read | 0 (none) |
| `start_into` | removed 2026-12-12 | Until then what this device started into (owner, 2026-11-21): 0 ferros, 1 Android, applied after the attest of a boot nobody answered. The owner removed it (2026-12-12: "ferros should always be default"; BOOT.md "Start into (removed 2026-12-12)"): ferros is what every boot ends in, and Android is a one-time "start Android now" (or `diag android` over the cable: BOOT.md "The two ways into Android"). A document that still carries the field loads as before: the parser passes over a field the schema does not name, nothing reads it, and the next write leaves it out. The same holds for `guard_start_into_identity` and `guard_start_into_follow` | none |
| `remote_control` | unsigned | Device remote control (owner, 2026-12-08: "If I'm attested, it should be able to control my entire fleet, hence why it's off by default for a new device."; FLEET-SESSION.md "Device remote control, the switch"): 1 this device answers a fleet session from the person's other attested devices, 0 it answers none. On and off only by an approve on the attest screen (the Fleet page's checkbox, `REMOTE_CONTROL_ON` and `REMOTE_CONTROL_OFF`; SYS_UNLOCK op 32 only reads it); turned off by the kernel itself when the device is newly bound or its device-only secret is renewed. Kept in the kernel alone, never in the preferences block (it has no preference index: both blocks are full), and never written from the identity | 0 |
| `cli_host` | repeated: `ke`, `a`, `e` | The computers admitted to stow with no tap (owner, 2026-12-09: "get that tap to stow thing gone so you can do it without me"; KISTS.md "A signed offer"), one value group a computer: its Ed25519 key (`ke`), its name (`a`, ASCII, 1 to 64 printing characters) and when it was admitted (`e`, Eagle time). The list is the switch: empty, no signed offer is read. A computer joins only by an approve on the attest screen that the kernel asks for itself when the computer asks over the cable (`HOST_ADMIT`), and all are forgotten by an approve from the Fleet page (`HOST_OFF`; SYS_UNLOCK op 34 only reads them); the kernel forgets them itself when the device is newly bound or its device-only secret is renewed. Kept in the kernel alone, as many as are admitted, and never written from the identity. A value group that does not read whole (a key not 32 bytes, a name not as above) is dropped at the read. | none |
| `radios_off` | unsigned | the radios switched off, a bit each: 0 cellular, 1 WiFi, 2 Bluetooth, 3 NFC, 4 GPS (a tap on a status circle; the kernel stops that driver while its bit is set) | 0 |
| `radios_before` | unsigned | the radios that were off when the quick row's "radios off" switched them all off (`radios_off`'s bits), put back by its next tap (QUICK.md) | 0 |
| `sound` | unsigned | the sound mode, preference 39: 0 sound, 1 vibrate, 2 silent (the quick row) | 0 |
| `dnd_identity` | unsigned | do not disturb, preference 40, as the identity's service last wrote it: 0 off, 1 on; never read back into the identity (below) | 0 |
| `torch_level` | unsigned | the level the torch page's on lights it at (its quick circle's tap until 2026-11-12), preference 42: 1-255 on its perceptual dimmer, set by a drag down from its quick circle (left lit) or its page (TORCH.md "Settings") | 0: the whole dimmer |
| `torch_strobe` | unsigned | the torch's strobe, preference 43: 0 steady, 1-193 32nds of an octave up from a flash every 4 s (16 a second at 193) | 0 |
| `torch_duty` | unsigned (a signed byte) | the lit share of each strobe flash, preference 44: 256ths either side of a half, within 120 | 0: a half |
| `torch_timeout` | unsigned | when the torch turns itself off, preference 45: 0 never, 1-161 16ths of an octave up from 16 s (2^14 s at 161), counted again from every touch of it | 0 |
| `volume` | unsigned | the sound's volume, preference 46: 1-255 dimmest to loudest, a 16th of an octave of amplitude a step, 255 full scale (AUDIO.md "Volume") | 0: two octaves under full scale |
| `tz` | signed | the fixed offset, seconds east of UTC: used when no zone is in effect | 0 |
| `zone` | ASCII | this device's zone by hand, an IANA id (docs/TIME.md) | none |
| `zone_auto` | unsigned | this device's choice: 1 automatic (the zone found from the cellular network, then GPS; `zone` stands in until one is), 0 by hand | 1 |
| `zone_follow` | unsigned | 1 the device follows the identity's zone choice, 0 it keeps its own | 1 |
| `zone_identity_auto`, `zone_identity` | unsigned, ASCII | the identity's zone choice as its identity service last wrote it (present once it has); never read back into the identity | none |
| `zone_found`, `zone_found_by` | ASCII, unsigned | the zone last found here, and by what: 1 the network, 2 a position | none |
| `wifi_power_save` | unsigned | WiFi power save: 0 off, 1 on (PM1), 2 fast (PM2); a radio knob (RADIO-CONTROLS.md), set on the WiFi page | unset: off |
| `wifi_band` | unsigned | the band WiFi joins on: 0 any (5 GHz first), 1 5 GHz only, 2 2.4 GHz only; takes at the next join | unset: any |
| `charge_cv` | unsigned | the battery's charge voltage cap, mV: 4000 to 4480 in 10 mV steps (the battery's own ceiling), the charger's CV; a knob on the battery's link 7 (docs/CHARGING.md "Decided: the charge voltage cap"), set on the battery page, applied at once and at every boot; while its guard is on (`guards` bit 0) SYS_CONTROL refuses it and it changes only by an approve on the attest screen | unset: 4200 |
| `sound_down_media`, `sound_down_alert`, `sound_down_voice`, `sound_down_alarm` | unsigned | each sound class's level under the volume (AUDIO.md "The level tree", 2026-11-29): sixteenths of an octave, 0 the volume itself to 255 (about 96 dB, as good as off); knobs on the sound's link 9, slots 1 to 4 (ferros_sys control `SOUND_DOWN` + the class), set on the Sound page (live under a finger, kept at the lift) and, for the alarm and a call's voice while one sounds, by the volume keys | unset: media 8 (half an octave), the rest 0 |
| `sound_silent`, `sound_sleep` | unsigned | the classes that play in silent and while do not disturb is on (the sleep rule), a bit a class (0 media, 1 alert, 2 voice, 3 alarm); slots 5 and 6, checkboxes on the Sound page | unset: silent voice and alarm, sleep the alarm alone |
| `sound_media_sink`, `sound_voice_sink` | unsigned | where media plays (0 this device's speakers, the one sink today) and where a call's voice plays (0 the earpiece, 1 the speakers); slots 7 and 8 | unset: the speakers, the earpiece |
| `sound_follow` | unsigned | whether an alert's level follows the media's loudness (AUDIO.md "The alert follows the music"): 0 off, else on; slot 9; follows the person since 2026-12-11 ("What follows the person") | unset: on |
| `kist_sound` | repeated: `ht`, unsigned, unsigned | one field a kist that has ever opened a stream, in the order it first did (the kernel adds it at its first OPEN on `audio`): its thing (ferros_thing `kist`, the same across its versions), its level under its class (sixteenths of an octave) and muted (0 or 1); set by its dial and its mute on the Sound page (SYS_SOUND op 1) | none: no kist has played |
| `language` | language (`wl`) | this device's own language, its ISO 639-3 code (no script or region) | none: English |
| `language_follow` | unsigned | 1 the device follows the identity's language, 0 it keeps its own | 1 |
| `language_identity` | language (`wl`) | the identity's language as its identity service last wrote it; never read back into the identity | none |

- **Loaded** by the kernel right after the vault opens: the defaults, then every valid field, into every process's preferences block.
- **Written whole** on every change: a process holding Settings (`SYS_SET_PREF`) or a radio knob or the zone (`SYS_CONTROL`, docs/RADIO-CONTROLS.md; the clock page sets the zone a quarter hour at a time), `ferros-bridge diag "pref <name> <value>"`, or a `device` document stored from the bridge (applied at once).
- **The language** is kept as a language (vsf `wl`), as the zone is kept (2026-11-10, below).

## Allow unlocking (not in the document: the bootloader's own flag)

The OEM-unlocking flag the bootloader reads (docs/FLASHER.md "Updating while locked" (b)): with it off, a locked device can never be unlocked again. It is not a setting of the device's document: it lives where Android kept it, the last byte of the `frp` partition (1 on, 0 off) under a SHA-256 in that partition's first 32 bytes, and the kernel reads it there (kernel frp.rs).
- Read: SYS_UNLOCK op 23 with the Settings or the Unlock right, `ferros_sys::approve::allow_unlocking(cap)`: Some(true) on, Some(false) off, None not read (the first seconds of a boot, no frp, unreadable).
- Changed only by an approve on the attest screen, either way: `ferros_sys::approve::ask(settings, Request { kind: ahau_core::approve::ALLOW_UNLOCK, arg }.word())`, kind 13, arg 1 on or 0 off. The kernel writes it once the attest settles (the flag's block, then the digest's, flushed and read back) and op 23 reads the new value after.
- **The switch (built 2026-12-04):** the Security page's "allow unlocking" checkbox, under attest at boot (payloads/map): ticked as op 23 reads the flag; a tap asks for the approve with the other value; under it "asks for an approve on the attest screen", then "off, this device's bootloader cannot be unlocked by anyone, including you; on, fastboot flashing unlock is allowed and erases the device". While op 23 has no answer the row reads "allow unlocking: not read yet" and takes no tap. The page reads op 23 again at the map's wakes while it shows, so the value the kernel wrote after the approve appears without a tap.
- **The attest screen's words** (payloads/ahau `approve_words`, ferros_lang `ApproveAllowUnlockingOn` and `ApproveAllowUnlockingOff`, all sixteen languages): "Approve: allow unlocking on." then "fastboot flashing unlock is then allowed, and it erases this device."; "Approve: allow unlocking off." then "This device's bootloader then cannot be unlocked by anyone, including you."

## Update (the About page; not a setting: the A/B updater's state)

The system update (docs/FLASHER.md "Updating while locked" (a); the owner, 2026-12-06: "OTA would be nice"), built 2026-12-06, not yet run on a device. Nothing of it is kept in the device's document: the kernel holds the update while it is staged and writes the boot slot not running only after the person's approve.
- **Read:** SYS_UNLOCK op 24 with the Settings, the Unlock or the Stow right, `ferros_sys::update::state(cap)`: the phase (`ferros_sys::update::NONE` to `REFUSED`), the bytes taken and in all, the release's commit, the running kernel's commit (zeros for a development build that named none: kernel build.rs), the approve's number while it waits, the slot booted, the image's BLAKE3 and the kernel's words for its last step.
- **The fetch** is the stower's (payloads/kists op 9, only from the system's settings): http://get.ferros.org/release.vsf, then this board's boot image by its BLAKE3 from the same host, over the ip process's TCP as the directory's fetch, handed to the kernel as it comes (ops 25 and 26, the Stow right); the kernel checks the image when its last piece lands.
- **The approve:** `ferros_sys::approve::ask(settings, Request { kind: ahau_core::approve::UPDATE, arg }.word())`, kind 14, the arg the state's number (the image's BLAKE3's first seven bytes, `image_arg`); the kernel takes it only while that checked image waits and a person is present. The attest screen says "Approve: install the update." then "It goes to the other boot slot and starts at the next restart; the slot running now stays the fallback." (ferros_lang `ApproveUpdate`, all sixteen languages).
- **The restart:** SYS_UNLOCK op 28 (Settings, a person present), `ferros_sys::update::restart(settings)`, taken only once the update is written; the service loop resets.
- **The rows (payloads/map, About, under the bootloader's line):** "update"; "running: G#XXXXXXXX" (or "running: a development build (its commit is not stamped)"); "the release: G#XXXXXXXX" once one is offered; then by phase: "fetch the release" (nothing offered, or refused: "not installed:" and the kernel's words above it), "fetching ferros: x of y" while it comes, "checking it", "install it" (asks for the approve) with "asks for an approve on the attest screen", "writing it to the other slot", "written: it starts at the next restart" with "restart into it"; under them "from get.ferros.org, signed with the ferros key; the device checks every byte, and the slot running now stays the fallback". The page reads op 24 again at the map's wakes while it shows (the stower's doorbell rings each MiB and at the end): no timer. Not built: a doorbell for the end of the kernel's write, so "written" shows at the next wake after it.

## The language (`device.language`)

The shell speaks Photon's sixteen languages (English, Español, Māori, Português, Français, Bahasa Indonesia, Deutsch, Kiswahili, Tiếng Việt, Türkçe, Русский, हिन्दी, Українська, Italiano, Polski, Filipino), from one list shared with Photon (fgtw::text `Lang`, Photon's storage order and autonyms).

- **Two choices, as the zone.** The identity's (the person's space, ferros_space `LANG`, written to each device by its identity service, payloads/fgtw) and this device's own. The device follows the identity's while "follow my identity" is on (the default) and the identity has one; else its own. The kernel works out the one in effect (lang.rs) and knows no list: a language is its ISO 639-3 code packed as `wl` packs it, so a language the shell cannot show is kept and reads as English.
- **Set** on the settings' language page (payloads/map): while following, a pick is the identity's (fgtw op 23: into the space, to every device that follows it); else this device's (SYS_LANG op 0). `ferros-bridge diag "pref language <code>"` (`eng`, `mri`, … or `none`) and `"pref language_follow 0"` on the bench.
- **Read** by every process from its second preferences block (preferences 32-38 at G#FB0: in effect, this device's, the identity's, the follow switch), at draw time (ferros_lang `current`).
- **The words** are ferros_lang's (the settings pages, the attest screen, the keyboard) and fgtw::text's (the fleet's and identity's, shared with Photon, in Photon's wording where Photon has the message): whole messages with holes, every number in the person's base.
- **What the display draws.** One face, Oxanium +glyphs, by its character map with no shaping (measured with fc-query, 2026-11-10): Latin-1 and most of Latin Extended-A. Twelve languages draw whole. Russian and Ukrainian (no Cyrillic), Hindi (no Devanagari, and it needs shaping) and Vietnamese (no ơ ư, no precomposed tone letters, and no combining hook above, dot below or horn) do not: they are carried in full, are not offered on the page, and read as English while they are the setting. They need a face that covers them (and, for Hindi, shaping); a font is the owner's decision.

## Do not disturb (the identity's)

Do not disturb is the person's, not the device's (owner, 2026-11-11: "a fleet/identity preference so it follows the person"). No device keeps its own.

- **Kept** in the person's identity space (ferros_space `DND`), switched from the quick row of any of their devices: the map asks the identity service (payloads/fgtw op 24), which puts it in the space, hands it to their fleet and fgtw.org, and writes it to the kernel.
- **On each device** the identity service writes it to the kernel whenever it changes (preference 40, a call the kernel takes from the process named fgtw alone, as the language's), and the kernel keeps it in the settings document as `dnd_identity`, so the device keeps the person's last word thru a boot before the space is read. A Settings holder cannot set it.
- **Read** by every process from its preferences (`ferros_sys::dnd::on`). Nothing silences anything by it yet: what it holds back is decided when notifications exist (Photon).

## The sound mode (`device.sound`)

Sound, vibrate or silent, preference 39, set from the quick row thru the Settings capability and kept as every device setting is; since 2026-12-11 it follows the person ("What follows the person" above). Nothing plays a sound or a buzz by it yet (the audio and haptics drivers come first: AUDIO.md).

## The number base (`device.base`)

Every number a person reads is drawn in one of three bases (`Code/tatau`): arabic (decimal, with unit words), hexadecimal (linear, for coders) and DMS (dozenal magnitude: doublings). A fourth, DLS (dozenal linear: the value itself in dozenal with its SI unit, code G#8C), was removed 2026-12-16 (owner: "that should go so we then have DMS, Arabic and hex"): its code is no base now, so a device or an identity that had chosen it reads as having none and shows DMS until a base is chosen again.

- **Whose** (owner, 2026-11-22: "That's an identity preference, not Photon. Same with language."): the person's, kept in their identity space (fgtw::prefs `BASE`, ferros_space kind 14: tatau's code as a VSF `u`), the one store, as the language is. The device follows it while "follow my identity" is on (the default) and the identity has one, else it keeps its own (kernel `base.rs`); nothing ever writes the device's base back into the identity. Apps follow the device: Photon on ferros takes the device's base and language (std/photon, photon `set_host_numerals`), over its own fleet setting.
- **Kept** in the settings document as `base` (this device's own, tatau's code: 10 arabic, 12 DMS, 16 hex; absent means DMS, the house base), `base_follow` (1 the default) and `base_identity` (the identity's as its service last wrote it). A document from before 2026-11-22 carries `base` alone, which reads as this device's own, followed by default.
- **Loaded** by the kernel right after the vault opens; the base in effect is preference 0 and tatau's process-wide base, so everything drawn from then on reads in it (`kernel/src/main.rs`). This device's own, the identity's and the switch are read with SYS_BASE op 3 (`ferros_sys::base::state`).
- **Set** on the units page of the settings (SHELL.md), where each base is a row showing two seconds and a mebibyte written in it, and a tap chooses: while the device follows the identity, the choice goes into the person's identity space (payloads/fgtw op 35) and from there to every device of theirs that follows it, this one first; otherwise it is this device's own (SYS_BASE op 0). The identity service writes the person's base to the kernel at attest and whenever the space changes (SYS_BASE op 2). From the host: `ferros-bridge diag "pref base <code>"` (this device's own) and `diag "pref base_follow 0|1"`.
- **Drawn** as glyphs only where the font is ours and as words everywhere else. Ours: fluor with the Oxanium `+glyphs` face (the shell and the apps), and the glass console (the kernel's panic screen and notices, `ferros_glass`), whose 8x16 font carries the twelve digits, the radix point and the sign arrows rasterised from the same face at build time, a digit two cells wide; the glass writes its lines' typed numbers (`ferros_glass::Num`) in the base each time it draws. Terminals, bash and anything else without font control are not a supported surface for glyphs.

### The units (`tatau::units`)

What one is on every scale (owner, 2026-12-15 and 16).
Every unit is a product of whole powers of six constants, at offset zero: the bit, one cycle of the hydrogen-1 hyperfine line (f, vsf's Eagle second in cycles), light (c), Planck's constant (h, the cycle's and not the radian's ħ: "nobody actually likes radians"), Boltzmann's constant (k) and the electron's charge (e).
Mass alone is a count, how many protium atoms; energy, force and pressure come from the line's photon and never from the atom, whose rest energy is 2^47.18 photons, the one measured constant.
A unit is a row of those powers (`Unit`), and its size against the SI unit a driver measures in is derived from the constants' own digits as a count of doublings in fixed point (`lb`, `Unit::lb`): a DMS reading is the value's doublings less the unit's, an addend and never a factor.

| scale | one is | in SI | the SI unit reads |
|---|---|---|---|
| information | a bit | | a byte 3 |
| duration | 1/f | 0.704 ns | a second 30.40 |
| frequency, bit rate | f | 1420 MHz | a hertz −30.40 |
| length | c/f | 0.2111 m | a metre 2.24 |
| speed | c | 2.998e8 m/s | −28.16 |
| acceleration | c·f | 4.258e17 m/s² | −58.56 |
| energy | h·f | 9.412e-25 J | a joule 79.81 |
| power | h·f² | 1.337e-15 W | a watt 49.41 |
| force | h·f²/c | 4.459e-24 N | a newton 77.57 |
| pressure | h·f⁴/c³ | 1.001e-22 Pa | a pascal 73.08 |
| temperature | h·f/k | 0.06817 K | a kelvin 3.87 |
| mass | a protium atom | 1.674e-27 kg | a kilogram 88.95 |
| charge | e | 1.602e-19 C | a coulomb 62.44 |
| current | e·f | 0.2276 nA | an ampere 32.03 |
| voltage | h·f/e | 5.874 µV | a volt 17.38 |
| resistance | h/e² | 25 812.8 Ω | an ohm −14.66 |
| capacitance | e²/(h·f) | 27.27 fF | a farad 45.06 |
| inductance | h/(e²·f) | 18.17 µH | a henry 15.75 |
| magnetic flux | h/e | 4.136e-15 Wb | a weber 47.78 |
| flux density | h·f²/(e·c²) | 9.284e-14 T | a tesla 43.29 |

- **Signed.** Every scale but size and duration can lie below its unit, and always shows its arrow: `↑` at the unit or above, `↓` below.
- **Below one** the whole part is the floor and the fraction counts up from it ("A it is"): 50 Ω is 9.01 halvings and reads `↓Stela·Stelor`. The arrow belongs to the whole part; a fraction digit always adds, as a clock's minutes do.
- **Fraction digits** by what a person notices on the scale (`Unit::frac`): one for durations, sizes, counts and a radio's power; two by default (0.48 %); three for temperature, air pressure and mass (0.04 %). A twelfth of a doubling of a frequency is a semitone.
- **The linear bases** keep SI: arabic with its prefixes (`350 mA`; a temperature in degrees Celsius), hexadecimal the value in the SI unit. Customary units are not built (owner: "I'll ship it without until someone asks").
- **Not defined:** light as the eye weighs it (the candela) and angle; coordinates stay degrees, minutes and seconds.
- **The page's key** (owner, 2026-12-16), between the bases and the readings: the twelve digits with their names, a stem a row; how a measure reads (its unit's doublings), the arrows and the digits after the point, a share, and what arabic and hexadecimal show; under the readings, what f, c, h, k and e are. Six messages (`Msg::UnitsDigits` to `UnitsLinear`), English in every language until translated (owner: "english only"): each language's arm hands them to en.rs. The full lesson is Photon's Base page; it is not on ferros.
- **On the units page**, under the bases: this device's own readings, one row a scale (the time since power on, its memory, the cell's voltage, current and power, the WiFi carrier, the battery's temperature), each in the base in effect with the scale's name and what one of it is beneath. Drawn again at the facts' bell. The battery's and the links' own pages still write whole milli-units with their SI names in every base; they have not been moved to these readings.

## Names under circles (`device.labels`)

Whether the map writes a circle's name under it: one byte, 0 off (the default: icons identify) or 1 on, preference 1 in every process's block. Set from the same back of the device's circle, kept and applied exactly as the base is.

## Brightness (`device.brightness`)

Brightness is a whole number of stops below the brightest white, 0 to 8, one byte, preference 3 (absent = 2). It is set on the device's back as a row of nine dots, dimmest on the left.
- **Step 0** puts white at half the panel's peak: the owner's "max white one stop under max". On this unit's E-white peak of 1178 cd/m², that is 589 cd/m².
- **Each further step halves white:** 294, 147, 73, 37, 18, 9, 4.6 and 2.3 cd/m².
- **The panel's own brightness** stays at its high-brightness peak while that peak is within 16× of white, the headroom the working format holds. Below that, it comes down so its peak is exactly 16× white, set from the measured DBV table.
- **The display server** rebuilds its one table (tanh into the peak, white exactly on target) and republishes the frame when the preference changes. On the X3 the rebuild takes about a millisecond.

Measured on the phone, 2026-10-22:

| Step | White | E peak | Panel |
|---|---|---|---|
| 0 | 589 | 1178 | HBM |
| 2 | 147 | 1178 | HBM |
| 5 | 18 | 294 | DBV 2126 |
| 8 | 2.3 | 36 | DBV 831 |

## The display's white (`device.white`)

Owner, 2026-12-04: "add two options under appearance in addition to the current absolute ODT". One byte, preference 11 (ferros_sys `PREF_WHITE`), kept as `white`; set on the Appearance page as a row of three radios under the brightness, or from the host with `ferros-bridge diag "pref white <n>"`.
The names are the owner's of 2026-12-05 ("Paper is the better word for the full mode, and ambient belongs to the middle one"): mode 1 was named colour and mode 2 relative until 2026-12-05, mode 2 paper until 2026-12-04.

- **0, absolute** (the default): E white at the set stop thru the panel's ODT, as always.
- **1, ambient** (colour until 2026-12-05; owner, 2026-12-04: "There's absolute (no adjustments), colour, and then paper", then "absolute to colour to relative, they should say those three"; until then "ambient white point"): the room's light on the UI, the white point following it and the slider setting the level. The display estimates the room's illuminant in VSF RGB from the TMD3719 under the glass and multiplies every working value by it, channel by channel (owner, 2026-12-04: "It's simple math. We calculate the colour in VSF RGB of the illuminant in the scene and multiply."), the white at the slider's stop (payloads/display ambient.rs; COMPOSITOR.md "The room's white").
- **2, paper** (until 2026-12-04 "ambient white point and brightness", then "paper" for a day, relative until 2026-12-05): the same, and the white's level follows the illuminance as a sheet of paper's would, the illuminance over π (500 lux about 160 cd/m²) all the way down, from the AoC's own lux, which reads in the dark (owner, 2026-12-04: "I set it to paper and going into a dark room the screen is not black"). The brightness slider is set aside while paper is set (owner, 2026-12-04: "When set to relative, the brightness slider should def grey out"), kept for when it is left (the map then sets the slider to the white the paper mode left): a dark room gives a dark screen. The panel's full code is the room's white, with no highlight headroom (owner: "Should be no highlight headroom either"); values above white clip. Only the colour tapers to E in the dark; the level does not.
  Since 2026-12-08 paper's white goes thru the same law as the slider's (payloads/display panel.rs `paper_v`, then `brightness_f`; the owner: "paper should def max out where absolute does and have the high end rolloff so we don't crush highlights."): it stops at absolute's brightest white (smoothly, no kink), the panel never goes under an eighth of its peak, every dimmer step is the pixels', and light past white rolls off into the headroom. Until then paper set the panel's full code to the room's white and clipped above it (his word of 2026-12-04, "Should be no highlight headroom either"), which in a dim room took the panel to its dimmest setting (DBV 196, 1.9 cd/m²) and showed him the deck's blacks a dark grey green where absolute showed black. Why the dimmest setting did that is not measured.
  While paper the brightness controls are greyed and take no finger (owner, 2026-12-04: "When set to relative, the brightness slider should def grey out"): the Appearance page's slider, drawn grey at the kept value with "the room sets it" under it, and the quick row's brightness ring, drawn off (a tap still opens Appearance). The slider's kept value is untouched and it answers again the moment the mode changes (payloads/map quick.rs `bright_inert`, payloads/display quick.rs `look`). The ring took no pull either until 2026-12-13 (owner: "Dragging down on the brightness circle when in paper mode should switch to ambient and then set the brightness manually"): since then a drag down from it, once the finger is below the circle's bottom edge, sets the mode to ambient (kept at once, and told to the fleet as the page's choice is) and the level is the finger's from there (quick.rs `pull_to`). The nine dots on the device's back (below) are gone since the slider of 2026-11-12.

In a dark room, or under a filament, the estimate's weight falls and the white goes back to E at the set stop smoothly. A window that declares its colour absolute (the camera's preview, a picture, a video: WINDOWS.md "Absolute windows") keeps E at the set stop whatever this says.

Byte 11 was slot 3's surface generation for a display from before 2026-11-12 until the same day: both preference blocks were otherwise full. Bytes 8 to 10, the other slots' generations, were retired 2026-12-09 (preference 8, `circle_edges`; 9, `circle_filter`, since 2026-12-13; 10, `place_depth`, the same day).

## How a process sees and changes them

- Every process reads the current values from its own grants page (`ferros_sys::device_base`, `ferros_sys::pref`): the kernel rewrites that block in every live process the moment a value changes.
- Changing one takes the Settings capability (`ferros_sys::set_pref`): init holds it and passes it to the map, whose device circle is where settings live.

Developer output keeps its own convention (`G#` hexadecimal, `A#` decimal, CLAUDE.md): it is read by developers in terminals and logs, not by the person holding the device.
