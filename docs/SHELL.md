# SHELL — what the owner sees when ferros wakes

## The spec (owner, 2026-10-21)

**Your phone is a map of your life.**

Every person, message, photo and app is a circle on one plane. Zoom out and you're on deck: a quiet map where the only things lit are the things that changed since you last looked. Zoom in and you're reading the thread, in place. Nothing ever moves, so after a week you navigate by memory, not by search. There are no notifications, no feeds, no badges. Apps run in sealed circles and lose the right to speak unless a human is behind the message. An agent on the device, not in the cloud, is the only interface you talk to, and it keeps a log of everything it did for you. No lock screen, because the phone already knows it's you. Boots in under a second to the same map every time.

One line: **a phone where nothing moves, nothing shouts, and you always know where you are.**

This replaces the 2026-10-16 design, in which the deck (then the home screen) was a status line over a list of people and apps were a second screen of rows. What carries over unchanged:

- **Design the wake, not the boot.** A wake happens a hundred times a day and is deliberate (power pressed, proximity far). The screen shows state, not a menu.
- **The OS's own record is the only launcher.** App circles come from the vault's `sealed` list; nothing else may appear as an app.
- **No "secure" badge, ever.** The map states facts; it does not reassure.
- **First boot** pairs with a device you trust before anything else. On the map that is the one circle there is.

What the spec retires: the unread *count* on the resting face (a count is a badge — the resting face shows the map with what is lit, and nothing numeric), and the open question of whether a lit screen gates before showing names (there is no lock screen: identity is the device's, through the ira and the proximity-gated wake).

## How it maps onto ferros

**The plane.** One world-space plane; every circle has a position in it. The view is a camera over the plane — pan and zoom — and the camera is the only thing that moves.

**Nothing ever moves** is a storage invariant, not a rendering choice. A circle's position is written to the vault once, when the circle first appears, and never rewritten. That is what makes navigation by memory possible, and it is enforced where positions live rather than hoped for where they are drawn.

**A circle** is: an identity, a kind (person, thread, photo, app), a fixed position, a size, a label, and two times — when it last changed and when it was last seen.

**Size is time** (owner, 2026-10-21). The whole map is one day. Each circle's area is the projected time a day spent on that thing, so the circles together cover the time spent on the phone and **the air between them is everything else** — sleep, a walk, the people in the room. The owner's layout rules, *more air is better* and *keep it simple*, stop being a preference and become literal: a life less taken by the phone draws a quieter, emptier map. It also shows the attention economy for what it is without a word of commentary — an app that takes three hours a day is a large circle, and you watch it shrink when you take the time back.

- Radius goes as the square root of time, not as time: the eye reads area, and a linear radius would draw something used twice as much four times as big.
- Size and position are separate. Position comes from what a circle relates to and is written once; size follows time and breathes. *Nothing moves* means a thing is always where you left it — its centre stays put while it grows or shrinks, as a tree does — so each circle is placed with air to grow into.
- Projected time is slow: a rolling average over weeks, measured on the device from what the owner actually zooms into and how long they stay. The map changes like a season, not a feed. A new circle starts small and earns its size.
- The time measurements never leave the device. They are the most personal data on it.

**Importance is the ring** (owner, 2026-10-21). Time measures attention, not love, so importance gets its own channel: the circle's outline weight, in a few discrete steps — none, thin, heavy — since nobody reads seven stroke widths apart. Someone called once a month becomes a small circle with a heavy ring: little time, much meaning, both shown and neither overwriting the other. Brightness was rejected for it: the map's one signal is that lit means changed, and permanently bright important circles would be a standing shout — and, on an OLED, a standing drain.

Each channel carries one meaning:

| channel | meaning | source |
|---|---|---|
| position | what it relates to | placed once, never moves |
| area | time spent | measured by the device |
| ring | importance | declared by the owner |
| glow | state: changed since last seen | events |

The device measures what you do; you declare what matters. When a circle lights, it glows; its graphic and its ring stay as they are.

**Built in: one circle, system settings** (owner, 2026-11-04: "For the baked in circles, there should be one. System settings, that's it. You want a clock? INSTALL IT YOURSELF!!!"). It has one side, the OS settings page (owner, 2026-11-05: "that should only have one side, it's the OS settings page"); opened, its page is inscribed in the circle an app lives in (the display's hairline circle, `ferros_sys::active_circle`), as every active app's is ("each active app has the same theme, circle inscribed"). Every other circle is an app the person stows; the base OS knows nothing about it until then. The apps planned below (Photon, Mahere, Lumis, Opsin) are stowed, never preloaded.

**An app is its icon** (owner, 2026-10-21). On the map each stowed app's kist (GLOSSARY.md: the signed capsule as this device checked, compiled and sealed it) is a *kist circle*; two fingers on one move and size it, pushing the others aside (owner, 2026-11-07). An app's circle shows the app's icon and no name: "icons identify just fine." Names under circles are an option in settings, off by default. This reverses the 2026-10-16 design's "No icons", which belonged to a list of rows, where a name was the whole row. Icons come from each app's own codebase — Photon's and Mahere's PNG, Lumis's Android launcher WebP, Opsin's VSF — and `tools/app-icons` brings each into linear VSF RGB, scales and cuts it to one circle there, and bundles VSF RGB gamma 2 codes into the display server at build time, so the phone decodes nothing. The PNG and WebP sources are sRGB and enter through vsf's colorimetric `SRGB2VSF_RGB`, so their white lands slightly off VSF's axis, as vsf intends.

**The graphic never changes; the glow says the state** (owner, 2026-11-08: "we'll use the glow to indicate state. Circle graphic always stays the same for recognizability"). An icon is always drawn in its own colours, so a circle is recognised by its look at every moment; whether it changed since it was last seen shows as its glow (a layer of its own colour and α, composed under the circle like any other). This replaces "grey at rest, colour when lit", which a session recorded from a 2026-10-21 "sure on colour" the owner did not mean that way; the bundle's photopic grey (tools/app-icons) is no longer drawn.

**A kist circle's glow is its state** (2026-11-11; KISTS.md "Kist states", ferros_glow): running at 500 nm, stopped at 600 nm, not running as a ring of darkness, for you at 400 nm (nothing sets it yet); the settings circle glows at 703 nm, VSF's red primary.

**Lit** means changed since last seen. Seeing a circle — zooming in until it can be read — updates its last-seen time. That is the only signal on the map: no counts, no badges, no motion.

**Apps lose the right to speak.** The only path that may update a circle's last-changed time is a message a human originated, arriving through Photon. An app has no channel to light its own circle; that is a property of the shell, not a permission an app could request.

**Zoom is semantic.** Far out, circles are points and only the lit ones show. Closer, they carry names. Closest, a circle opens into its content where it stands — the thread is read in place, not on another screen.

**Touch.** One finger pans; two fingers pinch to zoom. The touch server already serves held contacts with position and pressure, so a pinch is two held contacts and the distance between them.

**The agent** is its own process: the one interface the owner talks to, on the device, with an append-only record of everything it did. `ferros_ledger` (a categorised event chain, VSF from entry zero) is the natural home for that record.

**Under a second, the same map.** The map's state — positions, last-seen times, the camera — lives in the vault, and boot opens it and draws the last view. That is the existing one-second boot budget, spent on the map.

## Who draws what

The display server paints; the shell owns the map; Photon serves people and threads; the vault serves app circles and holds every position; the touch server serves contacts; the agent is separate.

The 2026-10-16 split — the shell sends draw operations one per call, the display server paints them — is right for rows and wrong for this. A pinch-zoom over hundreds of circles at 120 Hz would be hundreds of calls a frame. Since nothing moves, the scene is almost static and only the camera changes, so the proposed split is a **retained scene**: the shell hands the display server the circles once and again only when they change, and per frame sends only the camera — three numbers. Frame pacing then stays in the process that already owns the panel's tearing-effect signal.

## First slice

1. The display server learns a retained scene: an op to upload circles in world coordinates, an op to set the camera, and a circle primitive in its fluor renderer.
2. The shell reads the touch endpoint: one-finger pan, two-finger pinch.
3. A plane of real circles — the vault's `sealed` apps — at positions written to the vault once and never moved.

That is the whole idea in miniature: a plane, nothing moves, fingers move the view, the data is real. Lit circles, semantic zoom, Photon's people and the agent follow.

## Open

- **Growth against neighbours.** A circle that grows a great deal over months can outgrow the air it was placed with. Whether that is resolved by placing generously enough that it never happens, by a rare settling the owner asks for, or by letting circles overlap is open.
- **Placement.** Who decides where a new circle lands, given it can never move afterwards: the owner, placing it once by hand, or the system, deterministically — say, beside what it relates to, a new thread next to its person?
- **What lit looks like** at the deck's scale: brightness, a glow, or the only colour on an otherwise grey map. It renders through the pinned gamma2tanh profile either way.
- **The clock** (eagle time, dozenal) and whether the map shows it at all, or the agent answers when asked.
- **Capture.** The 2026-10-16 design put it on a hardware chord, never behind a list. Nothing in the spec contradicts that; Lumis would open from it.

The 2026-10-16 mock is `tools/shell-mock` (fluor, headless, the panel's real geometry; `cargo run --release -- <out dir>` writes PPM frames), and the 2026-10-16 deck still runs on the phone as `payloads/shelltest` through the display server's `display` endpoint (DISPLAY.md), in Oxanium.

## Proposal: places, the device's own circle, and settings that live where they act (2026-10-22, for the owner's decision)

Reasoned from the spec above rather than from phone conventions: no app grid, no back button, no status bar, no notification shade, no settings tree.

### An app is a place, and opening it is arriving

Zoom is already semantic: closest, a circle opens into its content where it stands. Take that literally for apps. Lumis is not launched; you approach it. As the camera closes on its circle, the circle shows the app's live surface inside its own outline. When the circle fills the screen, the app has the screen and the touches, and pinching out is how you leave. There is nothing to go "back" to, because you never went anywhere: the map is still there under your fingers. This needs one mechanism, not four: the display server composites an app's surface into its circle's screen rectangle, and touches inside a circle that fills the screen go to that circle's process. Every app gets entry, exit and its place on the map from the shell, for free and identically.

### Every circle has a front and a back

The front is what the thing is: the thread, the viewfinder, the map. The back is the facts about it, the same for every circle: who signed it and its ihi; which capabilities it holds, hardware by name; how much time it takes (its area, as a number in the device base); when it last changed and why. Turning a circle over is one gesture everywhere (proposed: a two-finger twist, the one motion that pan and pinch never make). This is where an app's permissions live: not in a settings menu far away, but on the back of the thing they govern. A circle's back is read-only facts plus the few choices that belong to it. Revoking a capability is one of them, and it takes effect at the app's next start.

**Decided 2026-11-12: no back; a card on the Deck.** Of four ways to see a kist's info (twist a circle to flip it, drag it to the centre, an info circle in the quick row, Settings → Deck where each row opens the thing's card), the owner chose the last: "just 4." So no circle turns over, and a circle's facts and choices are on its card in the settings circle's Deck page (owner, same day: "make sure the settings/items page lists kists and pucks. we may add more stuff to the home screen like contacts and shit so I want to make sure it says items in settings, not kists"). What the card shows is KISTS.md "The deck and the card".

### The device is a circle too, and it is the settings

The phone itself is the first circle on the map: the one the spec says first boot places, where you pair with a device you trust. It has one side, the device's settings (owner, 2026-11-05; until then a dashboard of facts on its front, the settings on its back).

Its pages are Photon's split (photon docs/settings-panel.md), a ring a swipe goes round:

| Page | What it holds now | Later |
|---|---|---|
| Appearance | the look's one page (owner, 2026-11-12: "the more granular screen settings page, which I wanted to combine a few things, brightness, theme, other look related items"): theme (four swatches), brightness (a typed setting, QUICK.md "Quick pages"), the UI scale, names under circles, the temporal dither (from Developer, 2026-11-12); a tap on the quick row's brightness ring opens it | |
| Numbers | the base: four rows, each two seconds and a mebibyte written in it, so the choice is made by seeing | |
| Keyboard | layout: Dvorak or QWERTY | shape writing |
| Security | fgtw::security's rows, the same Photon draws (owner, 2026-11-24: "so ferros and Photon render the same"): lock, revoke or reinstate each other device, shred, unbind this device (AUTH.md "The Security page"); then attest at boot, on and off by an approve on the attest screen (AUTH.md "Approve on the attest screen"), the theft warning under it; then "allow unlocking", the bootloader's OEM-unlocking flag (SETTINGS.md "Allow unlocking", FLASHER.md "Updating while locked" (b)), on and off by an approve on the attest screen, with what each means under it | |
| Deck | everything on the deck as a circle, by kind: the kists (opened, apps), then the pucks (live circles never opened: the clock), each a card under its section's heading: its picture with its state's glow and its loading pie, its name, its state and version, its actions as pills (Stop, Update with its size, Unstow); a card opens that thing's card (KISTS.md "The deck and the card", "Cards"); the pandok under the list, a card for each kist not on the deck or newer than the one there, to stow from and update; a kist offered over USB above everything, a card with Stow and Cancel | contacts as a kind |
| Power | proximity wake | |
| Connections | the links' states, each a door to its link's page; the NFC page holds the tags kept to attest with (add a tag; the person's tags, the same list on every device of theirs, each with when it was kept, whether it opens this device yet and a remove; the warning under them; AUTH.md "Attest with a tag", "A tag is the person's") | choosing a WiFi network, Bluetooth accessories |
| Sound | between the battery and the torch (owner, 2026-11-24: "Not sure why that's under developer options and not sound", then "yes, add a sound page"): the speaker, microphone and buzz tests (AUDIO.md "The Sound page's tests"), nothing of them kept | the sound mode, volumes |
| About | version, press to ready, since power on, battery, processes, the vault, the chip | validate-on-demand for the firmware |
| Developer | hit map, panel channels (red, green, blue), release look, light scope (the dither went to Appearance, 2026-11-12); the hit map, the channels and the release look on development builds only, none of them kept past a reboot (the speaker, microphone and buzz tests were here 2026-11-22 to 2026-11-24, now on Sound) | |

A production build (FERROS_PRODUCTION, cfg `ferros_production` from payloads/map build.rs, as the kernel's) has no Android page: the ring is one page shorter and the page's paths are compiled out, since a production kernel no longer acts on what they ask (FLASHER.md "Production images").

The page's title is large at the top, its neighbours' small and dim either side; a swipe across goes round the ring, a tap on a neighbour's title goes there. Under a lifted finger the strip snaps to a page, its offset halving each frame (floored, so it lands), and a fling scrolls a page longer than its band at the speed it had under the fingers, losing a pixel a frame; both counted in the panel's frames, not in frames drawn (owner, 2026-11-05). Until 2026-12-12 the fling's speed was the largest of the last three passes' movements ("Fingers and the content" below).

The page picker (owner, 2026-11-08: "a vertical scrolling settings picker that comes up with just titles when you click on the title so you can easily scroll thru all the pages and pick one, rather than swiping left/right each page"): a tap on the title replaces the page with every page's title, one a row down the page's band, the open one white, scrolled so it stands in the middle; dragged up and down the list scrolls and flings as a page does (a pixel a frame lost, counted in the panel's frames); a tap on a title opens that page and puts the list away, a tap on the title again puts it away unchanged. Swiping across still goes round the ring.

Developer is a page on development builds. On release builds twelve taps in a row on About's version line make it one (kept in the vault); a hint shows from the fourth tap and counts down, and any other tap starts the count again. No time window. Under its "require attest" guard (below the version line on a release build), the twelfth tap asks for an approve on the attest screen instead, and Developer becomes a page once it is approved.
While the page is there the device is in developer mode, and a kist offered over USB (`ferros send`) that passes every check is stowed without the Stow tap (KISTS.md "Stowing", auto-stow, 2026-11-17).

On development builds the page also has the display's own views (owner, 2026-11-11: "a channel picker in debug that enables/disables red/green/blue of the panel output so I can look at channels. Prolly same dev spot as the hitmap and I think that's a good spot for the release look, we can have it always be off and show orange, upon tap in UI it goes black and stays until a reboot"): under "hit map", "panel channels" with a checkbox each for red, green and blue (all on; an off channel is code 0 on every pixel the panel gets), then "release look", unchecked with its box and label in the development orange while the orange shows; one tap and the glass takes the release look, the box checked and taking no more taps; "until a reboot" under them, since none of it is stored. COMPOSITOR.md, "The panel's channels and the release look", has how.

### Fingers and the content (proposed 2026-12-12; built, not run on a device)

The owner, 2026-12-12, from the Pro: "we have some touch scale mismatch issues on scrolling. Should always track the release, not jump when you raise a finger. Not sure where that logically leaves us with three fingers but you tell me."

**The rule (proposed, for the owner to confirm).** The content's transform is continuous across every change in the set of fingers down.

0. **While the set of fingers is unchanged, the content follows them.** One finger is a pan by the finger's travel, a pixel a pixel. Two or more are the best-fit similarity over all of them: a pan by their centroid's travel, a zoom by the ratio of their mean distance from the centroid where the view zooms, a turn by their mean twist about it where the view turns. Three or more fingers are not a special case: the same sums over more fingers.
1. **When a finger lands or lifts, nothing moves.** The reference (the centroid and spread the transform is measured against) is taken again from the fingers now down, at their places now, with the transform kept. The fingers that stayed first carry the content from where they were the pass before to where they are, so no pass of their travel is lost either.
2. **When the last finger lifts, the motion carries on from where it was tracked to, at the speed the content had**: its travel over the loop's last four passes divided by the shown frames those passes took, so in pixels a shown frame, the unit every motion after a lift is stepped in. No step in position at the lift, and no movement kept from before a finger change that the content did not make.
3. **A page that only scrolls** follows the centroid along its scroll axis under the same re-anchoring. At an end of the page the reference is taken again there, so a turn back moves the page at once.

**What was wrong** (payloads/map/src/main.rs as of 95e37bfa; found in the code, none of it measured on a device):

- **The speed at a lift was in the wrong unit.** A drag kept each loop pass's movement (`dys`, `dxs`, `pans`) and the lift took the largest of the last three as pixels a frame (`release_settings`; the plane's lift in the main loop), while the fling is stepped once a shown frame (`step`, `coast`). A pass is one frame only when its draw fits in one: a pass that took k frames flung the content k times faster than the finger had gone, k² times as far. The largest of three also starts above the finger's speed whenever the finger was slowing, and doubles when a touch report falls every other pass. This is the jump at the lift, on the pages and on the plane, and the most likely thing the report means: the deck's frames are the long ones (a scene drawn whole), so it is worst there.
- **A page was measured from one finger's landing** (`drag_settings`: `cur − start` of the one finger down, added to the scroll at the touch's start). With two fingers down the page set the UI scale and scrolled nothing; when one lifted, the page jumped by everything the other had moved since it landed, and locked across or up and down by that stale travel, so a pinch let go one finger at a time threw the page or the strip.
- **The plane kept movements from before a finger change.** `pans` was written only by a one-finger pan, never cleared by a pinch: a pan, a second finger, a still pinch and a lift flung the plane at the old pan's speed.
- **The one finger left from several took a new hold from a stale place**: `grasp(start)`, the point it first landed on, though the plane had moved under it since. A circle now standing there was picked up, with its drop targets, in place of the plane the fingers had been moving.
- **The third finger was dropped** on the plane (the first two slots made the pinch), and on a page three fingers left the page for the plane.
- **Past an end of a page** the scroll was the clamped travel from the landing: a finger that went on past the end had to come all the way back before the page moved again.
- **The page stepped by the slop** (24 pixels) as the finger crossed it, being set from the landing.
- **A quick swipe across** was judged by v(v + 1)/2 with v in panel frames, though the friction is a pixel a tuned frame (60 a second): on the 120 Hz panel a quarter of the reach the rule of 2026-11-06 means.

Not wrong: touch coordinates are panel pixels end to end (payloads/touch's records, the map's `cur`, the display's ops), every op of a scroll band carries the band's scroll (`Batch`, since the fix of 2026-12-08), a one-finger pan of the plane is `Cam::delta` of the finger's own travel (within a 256th of a pixel a pass), and a pinch on the plane keeps the world point under the centroid under it.

**Built** (payloads/map/src/gesture.rs, pure, with host tests in the file run by tools/deck-fit; main.rs `page_fingers`, `impl gesture::Content for Map`, `release_settings`, the main loop):

- **The settings pages and the page picker**: `Hold::pass` every pass from the landing. One finger: the strip or the scroll by its travel exactly, or a slider's knob under it. Two or more: the same by the centroid, and the UI scale by the spread (the pinch of 2026-11-05, now over every finger), the content row under the centroid kept under it as the page grows. The lock (across, or up and down) is decided when the centroid's travel since the touch began passes the slop, so a pinch whose centroid stays put locks neither. Three or more fingers no longer leave the page.
- **The plane**: the fit is over every finger down in both passes (`gesture::fit`; two fingers give the numbers the old code did). Fewer fingers than before keep what was held, the plane or the circle; more decide again (one circle if every finger is in it, else the plane). A lift after any plane gesture, a pinch too, goes on at the plane's own speed; a pinch that ended still leaves none.
- **The speed** (`gesture::Speed`): each pass's travel with the shown frames between the two touch reads (the frame wait's count either side), the last four passes summed. This replaces the owner's rule of 2026-11-05 ("maintain the max of the last three distance of finger movements") with the mean, since the max is itself a jump in speed at the lift; if flings now feel short, the friction is the one knob (`coast`), not the speed.

**Not changed, and worth knowing:**

- The map reads the touch server's HELD (op 1) once a pass, so a finger that lifts and another that lands in the same slot between two passes reads as one finger that jumped; the plane follows it. Only CHANGES (op 0) tells them apart. Not seen, and only possible in a pass long enough to hold a lift and a landing.
- The plane's zoom stops dead at its limits (`zoom_limits`, a clamp) and a pinch's zoom and turn have no carry after the lift; only the pan has.
- Fingers closer than 8 pixels across move nothing on the plane, as before.

**To try on the glass:** a slow drag of a long settings page, then lift without a flick (it should stop where it is, or glide at the finger's speed, never leap); the same on the deck's plane with pucks showing; two fingers on a page, lift one, keep dragging with the other (no step, the page carries on); pinch a page (the row between the fingers stays between them); three fingers on the plane (pan, zoom, turn as two do); a pan, then a second finger, hold still, lift both (no fling).

### Approving on the attest screen, and "require attest" (owner, 2026-11-24)

The owner: asking for a protective setting "should immediately lock the device anyways and drop to the attest screen, pending success to apply the setting and the button instead of attest ... should say 'approve' or similar and keep the user locked out if fail"; and "for any debatable settings you could add a toggle that requires attest, and to untoggle, of course requires an attest but then after that your kid can change it all day long until you toggle 'require attest' on again."

- **Protective changes are approved on the attest screen itself**, never on a second entry screen: attest at boot (on and off, the Security page), Android on (the Android page's agreement, and on again), unbind this device (the Fleet page; owner, 2026-11-24: "1 device, 1 identity ... I need to unbind first, then she needs to bind it to her fleet"), bind device (the Fleet page's add: owner, 2026-11-24, "the fleet page does nothing unique until you press 'bind new device' or similar, then it does the scan/tap enable, all that"; the page is passive until then). The tap locks nothing (owner, 2026-12-08: "So back button needs to actually go back, not drop the user at the attest screen if they decide not to approve a change."; from 2026-11-24 until then it locked the device at once): the attest screen comes up over everything saying what is asked, its button reading approve, the one button of the screen. The handle typed there is compared with the person present's and the kernel applies exactly that change, the screen going and the person where they were; a failed try leaves nothing applied and the request still waiting on the same screen, for any number of tries, and the helm's Back cancels it and leaves the person where they were (owner, 2026-12-08: "if they type it wrong or tap it shouldn't cancel. just back should cancel."; until then a failed attest dropped it and there was no way to decline). AUTH.md "Approve on the attest screen" has the whole of it, including which changes wait for the owner.
- **Debatable settings carry a "require attest" checkbox beside them**: the battery page's charge cap and developer mode under About's version line (a release build); the Android page's start into had one until 2026-12-12, when the setting was removed. On in one tap; while on, changing the setting is an approve; off is an approve too, and after it anyone holding the device may change that setting until it is turned on again. Tightening needs no attest because it is always safe. The guards are a device setting (`guards`, SETTINGS.md). AUTH.md "Require attest" lists what is built and what is proposed for the owner to choose.

That is the whole of settings: the device's own choices on the device's own circle, and each app's choices on its card under the Deck (2026-11-12, above; not on the app's circle). Nothing is deeper than a card.

The device circle never lights. Lit means a person sent you something, and the device is not a person. Low battery is the one fact that matters without being looked for, and it is not a circle's business: it belongs to the wake, the one moment a glance is certain.

### What each app brings, in the order the device can carry it

1. **The device circle and its back**, all local: the first place where tatau's four bases are chosen and seen. It proves the place mechanism with nothing borrowed.
2. **Lumis.** The camera works cold: a live viewfinder in its circle, a tap to take, the frame kept as VSF with the camera's own IDT. The camera code moves out of the kernel's diagnostics into a driver process that serves frames, and Lumis holds that capability. The hardware chord for capture (2026-10-16) opens Lumis from anywhere.
3. **Opsin**, the recording side: what Lumis kept, viewed in its true colour (the IDT and the pinned panel profile), once sound or a sequence of frames is there to record.
4. **Photon**: people and threads as circles, placed beside each other once and never moved. It needs WiFi (up), photon_core (host-tested), and the owner's enrollment. Each person is a circle; a thread opens in place.
5. **Mahere**, the map: needs position (GPS, not yet up) and its tiles.

### The open questions above, answered as proposals

- **Placement:** the system places, deterministically and beside what a thing relates to: a thread inside its person's neighbourhood, a photo near the camera's circle. Only the owner places by hand, when they want to. Asking a person to place every circle would put a decision in front of every arrival.
- **Growth against neighbours:** place with air for a circle to reach roughly four times its starting area (twice the radius) before it touches anything. Beyond that, let it overlap, drawn beneath the smaller circle. Moving something would break the one promise, and an overlap breaks nothing.
- **What lit looks like:** the circle glows (owner, 2026-11-08); its graphic stays exactly as it is. No badges, no counts, no motion.
- **The clock:** not on the map. The time of day is the agent's to answer and the wake's to show for a moment, written as a share of the day in the device base.
- **Time measured for size:** dwell, meaning how long a circle fills the screen. Kept on the device, averaged over weeks, never sent.

## Built (2026-10-22)

The proposal above, with the owner's gestures ("two finger scale/move for edits and back to a normal two finger vs one finger for the back"):

- **The device's circle** sits at the centre of the map with ferros's logo as its icon. It never lights.
- **One-finger tap** on a circle arrives at it: the next frame has the circle filling the width with its front showing. A tap in the air around it goes back to the whole map. Moving away (a drag or a pinch) also leaves.
- **Nothing animates and nothing is timed** (owner: "no animations ... instant, always, no timers"). A tap is fingers down and up without moving past the slop, however long they rested.
- **Two fingers** pinch to zoom and twist to turn the map, about the point between them. The turn is a unit vector (cos, sin) in Q14 that each twist composes onto by one complex multiply, so nothing needs a sine. The icons turn with the map.
- **Two-finger tap** turns a circle over to its back. Another turns it back.
- **The device's front** is the dashboard: battery, press to ready, since power on, USB, processes, keys in the vault, and the number base. It draws again when the facts' bell rings (`SYS_BELL` 6: the battery's share or charging, the processes, the vault's keys, the chip's heat) and as each second since power on turns (2026-11-10; once a second until then), every number in the device base, as glyphs. The facts come from the kernel's `SYS_FACTS` (process.rs), which needs no capability: none of them is a key, a handle or a serial.
- **The device's back** is the settings:
  - the four bases, each a row of two seconds and a mebibyte written in it, with the current one marked;
  - names under circles, on or off;
  - arrange by hand.
  
  Taps go through the Settings capability, which init now passes to the map.
- **An app's front** is its icon filling the screen, with "not here yet". Its back is its share of your time, whether it is stowed, what it waits for, and its capabilities (none yet).
- **Arranging by hand:** two fingers that land on a circle move it with their midpoint and size it with their spread. A tap in the air ends it, and every circle that moved is kept in the vault under `map.place.<name>`: x and y (world units ×256, zigzag) and the radius, as EWE integers. From then on a kept place wins over the seeded one. The map reaches the vault only through a Store capability scoped to `map.` (process.rs `STORES`, `SYS_STORE`). It names keys relative to that scope and cannot name anything outside it.

Everything in the map is integer. The camera centre is in world units ×256 and the zoom is 16.16. Pinches use integer square roots.

**The display server's cost, measured.** A dashboard frame took 2.7 s when it was composited straight into the framebuffer. That memory is non-cacheable, and every blend reads the pixel under it, at about 300 ns per read. Three changes brought it to 64 ms:
- composite in a cacheable back buffer at the top of the display heap (grown to 32 MiB), then copy the finished frame out in 2 ms;
- draw circles as integer spans, blending only at the rim;
- write the black ground outright where nothing is painted.

A fourth change came later: the black pass is gone. The layer is BGRX, so the panel never sees alpha, an empty pixel already shows black, and black under an antialiased edge adds nothing to its colour. The pass cost 15–25 ms and changed no visible pixel. A deck frame is now under 20 ms, and a dashboard frame 57 ms (38 ms of it scene work hidden under the overlay, which could be skipped).

**The clock, measured properly.** The 576 MHz the display once measured was its share of the core, not the clock. `diag dvfs` asks ACPM's DVFS channel (channel 0, `acpm_dvfs.c`'s protocol) for every domain's rate:
- the kernel and every process run on CPU0, in the little cluster (CPUCL0), at the bootloader's 1425 MHz, and an add loop measures 1426;
- `diag "dvfs set 2 1704000"` moved it to 1705 MHz measured.

The big clusters (CPUCL1 1065 MHz, CPUCL2 1164 MHz) run nothing of ours yet: bringing up the other cores is the larger lever.

Each frame is now one call (op 15, a batch): the overlay's text and discs, then the camera op with its keep flag. A call to an endpoint wakes a server that is asleep between polls, so the reply no longer waits for the server's next tick.

## Tonight's build (2026-10-22 night)

**Gestures** (owner, same day):
- **One finger** dragged from a circle moves that circle; dragged from the air, it pans.
- **Two fingers** both inside one circle move, size and turn that circle. Otherwise they pinch and twist the plane.
- **Circles push each other** instead of overlapping, and a push carries on through the neighbours. Every move is kept in the vault when the fingers lift. There is no arranging mode any more.
- **Circles wider than three quarters of the screen are places, not objects:** the fingers move the plane there, so a zoomed-in view can't trap them.
- **Tap** arrives. The power key turns the screen off and on.

**Settings on the device's back:** the number base, names under circles, and brightness (nine dots, a stop apart; SETTINGS.md).

**Ramps** is an app (payloads/ramps): vertical ramps with 4 px white lines, one column alone on a tap.

**How a frame is drawn now** (payloads/display/src/draw.rs, neon.rs). All integer, on the X3 (KERNEL.md):
- **Damage rectangles:** only what the last frame and this one drew is cleared and published.
- **Discs:** antialiased without a square root. Span edges are walked down row by row, and an edge pixel's coverage is the first-order distance (d² − r²)/2r, with one reciprocal per disc.
- **Icons:** sampled from a mip chain with bilinear filtering, two channels per multiply, on padded levels (no bounds tests). Premultiplied front-to-back compositing.
- **Sprites:** each circle is drawn once while it holds still and blitted on pans. Centres are snapped to whole pixels so the two always line up.
- **Publish:** the 10-bit publish runs in NEON, 16 pixels per step: table lookups by TBL, the dither as one add.
- **Present:** each frame goes into the next temporal phase and is armed without waiting, so consecutive frames carry consecutive phases.

Measured with the map's bench start (`FERROS_MAP_START=bench`):

| | A510 at 1.4–1.7 GHz | X3 at 2.9 GHz |
|---|---|---|
| Pan frame | 135–185 ms | **10.7 ms** (93 fps) |
| Pinch with twist frame | 257–305 ms | **29 ms** (34 fps) |

**Development loop:**
- `tools/husky-shell.sh display|map|…` builds, stores and restarts the processes in about 7 s, no reboot (kernel `diag restart`).
- `tools/husky-screen.sh` grabs the frame: the raw words, the panel's codes, and an sRGB view.
