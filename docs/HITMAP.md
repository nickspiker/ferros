# The global hit map

The owner, 2026-11-27: "what if we have a global hitmap too and then we can manage it and call the app or deck or whatever"; then "I think it would still be plentyfine to use a u16 and just do our own bookkeeping. it's almost a nice place for a teency hash map with collision ness, anyway, I think we build it! It sounds really delightful. Accesability and test hits, yes. and we just treat it like the alpha or the RGB".

One map of the glass (a u32 a pixel since 2026-11-28, "The map" below) that says what every pixel is: the system's place, the deck's circle, and inside an app's window the app's own widget.
The display keeps it and answers from it: the debug view sees it, a touch is routed by it, accessibility and the test harness address widgets by it.

## Where it starts (2026-11-27)

- **The display's map** (hit.rs, COMPOSITOR.md "The hit map"): a u16 a pixel, written by the compose front to back when the layout changes, holding the system's places (`SYS` + code), the deck (`PLANE`, `REGION`, `CIRCLE` + index) and an app's window as one id (`WINDOW` + surface).
- **The app's map** (fluor's `HitId`, u16, `claim_hit` front to back, the owner's "if it's showing on screen, it NEEDS to be hitting the hitmap, if it's already opaque and won't show? SKIP!"): one a pixel of the app's frame, inside the app's process; the display never sees it.
- **Touches** do not pass thru the display: every client reads the touch server and asks op 27 whether a finger is its own; fluor's host makes the coordinates frame-local and indexes its own map.
- WINDOWS.md already names the two levels: "the display's map picks the window, the app's own fluor map picks the widget".

## The design

### The map (owner, 2026-11-28)

One u32 a pixel, zipped: the high half the owner (`WINDOW` + surface, `SYS` + code, `CIRCLE` + index, `PLANE`, `REGION`, `NOBODY`), the low half the owner's own id there (an app's widget from its plane; 0 for the display's own things and for a window without a plane).
It is written in the compose, front to back, in the same walk that claims the pixels: where a window claims a run, each pixel's word is its owner with the window's shown plane at the same pixel index, a widening u16 to u32 copy a run.
The owner half is the display's alone, never read from a plane: an app names only its own widgets, inside pixels the display decided are its.
A window's ids follow its frame: every present of it writes its own ids again over the rows it composed (hit.rs `ids_row`), while the owners (the deck, the bars, the other windows) stay on the layout-change path.
A touch is one load; nothing is translated in the compose, and the list's global ids come from the table only when op 89 asks.
On husky the map is 16 MB (1344 x 2992 x 4 bytes).

### The id is a channel

An app's id plane is laid out as its pixels are: the panel's size, the same index (a surface's coordinates are the screen's), the same scroll ring.
The compose treats it as it treats alpha and colour: front to back, `under`; where a layer owns a pixel (the same test the window map uses: G2t16's α not 0, bit 63 clear for the others) its id is the pixel's id, and nothing behind is read.
A pixel see-through in the app's picture is see-through in its ids too, so what is seen and what is touched never disagree, and no window can claim a pixel it does not show.

### Where the plane lives

The display serves it (built 2026-11-27): an app asks with op 88 naming its surface, and the display gives it a run of the display's own pool read-write (SYS_SHARE `give`, as ip gives its socket rings), at k runs into the pool for surface k, cleared first.
A view the other way, the app's memory given to the display, was the first design; the kernel gives a run only from a server to the caller it answers, and apps are the display's callers, never the reverse.
The run: a head of 64 bytes (its first u32 the plane that goes with the frame shown, 0 or 1), then two planes of u16 ids in screen coordinates; the app writes the next frame's ids into the one not shown, then names it in the head, so the ids read belong to the picture on the glass.
Its size is the panel's (proof: it can never bind anything the panel shows); the pool grows to hold the runs of the surfaces that asked, and a surface slot keeps its pixels alone (32 MiB on husky, full already).
A plane counts only while the surface's holder is the one it was given to (the windows' bell's generation), so a dead app's ids never show for the next.

### The bookkeeping

Global ids are u16, handed out by the display; a small table maps each to (surface, the app's own id) and back (the owner: "a teency hash map with collision ness"): open addressing, linear probing, doubled when half full (hit.rs `Table`).
The display's own ids (`SYS`, the deck's) keep their numbers, all under G#2000; an app's are given out from G#2000 up as first seen, and an entry goes when its surface changes hands (`sweep`, at each list).
The debug view needs no table: it colours each pixel by its word (the owner and the app's id), so the painting threads share nothing.
The global id is what the debug view colours, what the accessibility and test ops name, and what the display says when a touch lands.

### What reads it

- **The debug view** (op 58, the fourth phase): every app's widgets in their own colours beside the system's places, instead of one colour a window.
- **The view is the GPU's (2026-12-13; host only, not run on a device).** Owner, of the CPU's paths behind the compose: "All the things". Two things changed. The view's phase is painted by one GPU job as it comes round (display gpu_view.rs, gpu.rs `view`): invocation n reads word n of the map and stores its colour, the same hash and palette as the loop it took the place of (tools/compose-check: 0 of 3000 words differ over three palettes); the map lies in the display's GPU block for it (gpu_layout.rs `deck_layout`'s `hit`), and with the GPU side not up the phase is not painted, no CPU paint behind it. And the view no longer sends every frame to NEON: the deck's job and the windows' write the other three phases as on any frame, the circles stay the GPU's, and the overlay stays in its layer.
- **The fade view** (op 101 `[what u8: 0 off, 1 on, 2 toggle, 3 ask]` → [0][on u8], the system's or anyone on a development build, as op 58; owner, 2026-12-11: "a debug option next to the hitmap view toggle to do a .saturating_sub(1) for every time we show that phase so I see redraws come up bright and anything not redrawn slowly clips off to black over several hundred frames"): while on, each time a phase is about to be shown every channel of every pixel of it goes down 1 of its 10-bit codes (hit.rs `FADE_STEP`; the first build took 4, and the owner: "I thought I said -1"), held at zero, so white is black after 1023 showings of its phase. Off it is one load a showing, and going off owes every phase the whole screen. The subtract is the CPU's over the whole phase and its time is in the frame line ("fade view darkened"). Built 2026-12-11, not run on a device; the map's Developer row is not built. Since 2026-12-13 the step is a GPU job over the phase, waited for (payloads/display gpu_fade.rs, gpu.rs `fade`; owner: "let's move the redraw fade in dev options a GPU step. the CPU takes fucking forever": the loop on the render thread was 84 ms a showing on the Pro); there is no CPU step behind it, so with the GPU side not up the view darkens nothing.
- **Touch routing:** a finger down is answered with (window, the app's own id, frame-local x and y); the id says what was touched, the coordinates how (a drag, a pinch, a scroll still need them). An app without a plane keeps today's path: its window as one id, and coordinates.
- **Accessibility and tests:** an op lists the ids on the glass (global id, window, the app's id, its bounding box), and one taps by id: the test harness says "tap Mahere's search field", never "tap at 412, 1880".
- **The killswitch:** the system knows what every touch landed on whatever an app does; the bars and the deck never ask an app.

### The cost

- The plane is u16 a pixel: 8 MB a plane at husky's 1344 x 2992, two a window.
- The owners stay written only when the layout changes; an app's ids are copied into the map's low half at each present of its window that says it wrote them (op 22's `IDS` bit, at rest only, below), over the rows that present composed, so a finger down, the debug phase and the list op each read the map alone.
- The GPU compose writes no ids on the GPU (GPU-COMPOSE.md decision 10): its rows' ids are written on the CPU after the kernel, as the NEON compose writes them.

### The deck's rows are owed while it moves (2026-12-23)

The owner, of the deck in his own use: "still some stuttering here and there".
That day's frames said why: a whole frame of the deck took the GPU about 6 ms, and the map's rows for it, written on the publish workers and waited for, took 1 to 2 ms when every worker ran and 6 to 28 ms when one did not.
So a deck job of a moving frame (the camera op's flag) writes none of the deck's rows: they are owed (hit.rs `deck_job`).

- While rows are owed, a lookup of a deck row (ops 27 and 41) is worked out from the scene for that one pixel (`deck_at`): the bars' id, behind the quick row, the open circle's page, the circles front first, the plane, by the same chords the map's rows are cut with. The list (op 89) builds its deck rows the same way.
- The scene's circles are kept in two lists, one in front and one the next scene is written into, with a count of scenes: the lookups run on the receive thread and read a whole scene or read again.
- The first deck job of a frame that is not moving writes every owed row with its own. A motion whose last frame is flagged moving leaves the rows owed, and the lookups stay right.
- Written at once all the same: the docked keyboard's rows (the windows'), every row with an app in front, and every row while the development view shows the map.

### The plane is the map, written at rest (owner, 2026-11-28)

The owner: "no memcopy. also, no hitmap needs drawn whilst a finger is down, AFAIK so that should save us some speed upon scrolling. Same with glide to stop, tap stops the glide so no need to update that part of the hitmap as they may tap on the helm or dash."

- **No copy.** fluor's `claim_hit` writes into the plane's back half directly, with the panel's stride and the frame's offset, and the present flips the head word; the per-present copy in the ferros host (`HitPlane::write`, stage 1 as built) goes. The hit map becomes a borrowed slice with a base, a stride and an offset, pointed at the plane when there is one and at fluor's own map when not (the desktop hosts).
- **Ids are written at rest only.** While a finger is down the widget that took the down owns the gesture until the lift, so no new down can land anywhere else; during a glide a tap stops it, and the display can answer that down with the gliding region's id (every row of a scrolling pane is the pane, for the purpose of stopping it) without a current map. So the hit channel is a no-op during motion and is written the frame after the lift when nothing glides, or the frame the glide stops; the helm and the dash never move and stay right. The display's own `ids_row` copy at present follows the same rule.
- **A second finger is drawn on demand.** The owner: "Second touch does need to have a hitmap in some cases. I think the best strategy is to draw it on demand. Physiologically when the second finger goes down if whatever you're doing lags 1 frame because we need to figure out if the same puck owns it or another does to determine either scale vs orient, etc." When a second finger lands while the map is stale (motion since the last write), the display asks the window for its ids now (a bell to the app, the plane written in that frame) and routes the second down one frame late: the same owner as the first finger means a pinch or a turn on it, another owner means a second gesture.
- **The touch routing reads the shown plane,** never the one being written, which the head word already gives.

#### As built (2026-11-28, host-tested, not yet run on a device)

- **The borrowed map** (fluor `paint::HitMap`): a frame's hit map that derefs to `[HitId]`, so every rasterizer, widget and app that takes `&mut [HitId]` (`claim_hit`, `claim_hits`, `Shown`, Photon's own `&mut chrome.hit_test_map`) takes it unchanged. Its memory is its own (the desktop and Android hosts, a display without op 88), or lent with a base, a stride and the frame's origin (`lend`, unsafe, the caller's contract that the run is the map's alone while lent). Every rasterizer indexes `y * w + x` with the frame's own width, so only a run whose stride is the frame's width is lent: a frame as wide as the panel (every app on the glass today; fluordemo's 448-wide frame keeps its own map and shows as one id). `DefaultChrome::hit_test_map` is a `HitMap` (`DefaultChrome::hit_map`), and `FluorApp::hit_map` hands it to the host (default `None`: the host keeps to `hit_test_map` as before).
- **The present** (fluor host/ferros `HitPlane`): the plane is asked once at start (op 88) and the app's map lent the plane shown. A frame that writes ids is lent the plane not shown, cleared over the frame's rects and claimed there; after the present the host's release fence, then the head word names that plane (`flip`), then the map is lent the plane shown again, which the pointer and the app read between frames. `HitPlane::write`'s row copy is gone; nothing of the ids is copied anywhere on the app's side.
- **Written whole without a copy** (fluor host/panel.rs `HitRest`): a plane written two frames ago lags what the other plane's frames changed, so each plane keeps the box it owes (frames that wrote no ids add what they changed to both; a frame that writes a plane adds the app's own damage to the other). A frame that writes a plane draws its owed box with the app's rects as one box (rects that overlapped would be drawn twice), so the plane comes out exactly as a whole frame's claims would leave it; a host test walks 2^11 random frames (fingers, scrolls, wanted ids, passes with nothing of the app's) and checks the plane named after every write against the frame's ids. The cost of no copy: the first frame that writes the other plane after a gesture draws what the gesture moved a second time (a delta copy from the shown plane would be cheaper; the owner said "no memcopy").
- **The rest rule's inputs** (all state fluor already keeps, no timer): a finger down is `FerrosShell::finger` or either slot of `pinch` set (the touch server's contact records); a scroll is the app's `scroll_hint` taken for the frame; a glide is scroll frames with no finger down (fluor has no glide of its own: an app's fling, Photon's `list_fling`, shows as scroll hints). A frame writes ids when it has no scroll and no finger is down, or when they are wanted (below). A frame that writes none claims into the map's own memory, which nobody reads, and neither moves nor clears any map. The lift's own pass draws the rest frame when the app's frame there does not scroll; when a glide ends with no frame of the app's, the first pass after its last scroll frame finds the shown plane stale with no finger down and draws the owed box alone (the frame loop's existing pass, not a timer).
- **A down on a stale map** (no finger down, the plane shown stale: a glide) presses nothing: the arbiter gets `HIT_NONE`, the app still hears the press, which is what stops its glide, and the lift fires nothing, so the map from before the glide never fires the widget that was under the finger then. Moves and the lift of a gesture that began on a fresh map are measured against the map the down found, which nothing rewrites while a finger is down.
- **The display** (payloads/display main.rs `IDS`, `ids_bit`): op 22's mode byte, bit 4 (ferros_sys `window::IDS`), is the show's: this frame wrote its ids. It is taken off before the mode is kept (kept, it would differ show to show and every show would raise the window and lay the stack out again). A present with it copies the window's ids into the map's low half over the rows it composes (`Write::Ids`); one without it writes nothing into the map (`Write::Nothing`); a layout change still writes whole rows (`Write::Rows`), reading the shown plane, the last rest write. Touches (op 27, op 41) read the map, whose low half comes from the shown planes only.
- **A second finger** (fluor host/ferros `on_contacts`): one that lands while the plane shown is stale sets `ids_wanted`, so the next frame that does not scroll writes the ids though fingers are down, and shows with `IDS`: the display's map says what both fingers are on one frame late. The display can also ask, on the window's op 62: `EV_IDS` (kind 9, a payload kind with no bytes, so an older host steps over it; ferros_sys `window::EV_IDS`), which fluor's host answers the same way.
- **What is not built: the display's bell for a second finger.** The display has the channel (op 62, held per window, `events::post`), but no finger reaches it: every client reads the touch server itself and asks op 27 per contact, so the display never learns a second finger went down (Stages, 4). The smallest addition, once the display routes downs: on a second down whose window's last present lacked `IDS`, `events::post(k, generation, (EV_IDS as u16) << 8)`, and route that down after the window's next present with `IDS`. Until then the app's own second down is the trigger, and fluor's pinch is the window's (it scales the whole frame), so no widget inside the app is told which owner a second finger has: a per-widget second gesture has no consumer in fluor yet.
- **Apps:** basecalc (std/basecalc) hands its `HitMap`; Lumis (std/lumis, 0.2.82, 2026-12-03) hands one and claims its controls from lumis_core `ui::hits` (the sliders, arrows, buttons, counter block, calibration buttons, clips rows, the image, the menu rows), its touches still on their own path; Photon (its `DefaultChrome`) and Kūaha (its own `Vec<HitId>`) hand none until they add `FluorApp::hit_map` (Photon: `Some(self.chrome.as_mut()?.hit_map())`; std/photon already passes it thru), so on this host they keep their own map and show as one id each on the display's map, where stage 1 copied their ids in.

## Stages

0. **The design** (this file), for the owner to mark up.
1. **The plane** (built 2026-11-27; rebuilt on the zipped map, 2026-11-28, not yet run on a device): display op 88 gives a surface's holder its plane; fluor's ferros host asks at start and copied its `HitId` map into the plane not shown at every present (fluor src/host/ferros/mod.rs `HitPlane`), until the stage below. Apps with a map: basecalc, Photon (its chrome), Kūaha. Mahere's ferros build has none yet (its touches are its own two-finger solve).
2. **The table and the debug view** (built 2026-11-27; rebuilt on the zipped map, 2026-11-28, not yet run on a device): the fourth phase coloured by each pixel's word, so every app widget shows in a colour of its own; the table hands out ids for the list.
3. **The list and tap** (built 2026-11-27; rebuilt on the zipped map, 2026-11-28, not yet run on a device): display op 89 `hits` (the system's, or anyone's on a development build): every id on the glass with its surface, the app's own id, its box and a pixel inside it; `ferros-bridge input hits` prints it, `ferros-bridge input tap #<id>` taps that pixel (payloads/capture prints long replies 256 bytes a line, then `end`).
4. **Touch routing by id:** the display answers a finger down with (window, id, local x, y); fluor's host takes the id from it.
5. **Pucks:** a puck's square gains an id plane beside its pixels, sampled with them into the circle, so a face's parts are addressable too.
6. **The plane is the map, written at rest** (built 2026-11-28, host-tested, not yet run on a device; "As built" above): fluor's `HitMap` lent the plane, no copy; ids written at rest only, the owed boxes drawn so each plane is whole; op 22's `IDS` bit and the display's copy on it alone; a down on a stale map presses nothing; a second finger on a stale map writes the ids the next frame, `EV_IDS` answered. Not built: the display's bell on a second down (stage 4 first). Photon and Kūaha need `FluorApp::hit_map` to keep their ids on the display's map.

## Open

- A plane in the slot (once slots grow on demand) or a view: the view first, since it is built.
- The handle's per-word select: `Handle::write64` runs `ldp` (the select), `and`, `str` for every word, and `write_words` is that per word, so a masked app's present is three instructions a word thru the slowest path (the owner, 2026-11-28, of the pad's 32 MB frame: "the ldp base mask step in the present sucks. Yeah, that needs to go"). The pair lives in its registers until the next select (SANDBOX.md "The forms"), and the access form takes any width, SIMD included: a run selects once and stores a q register a step. Then damage: a present carries only the rows that changed.
- Whether the deck's circles take the app path too (the map writing its own plane) or keep the display's `CIRCLE` ids.
