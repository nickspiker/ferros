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
- **Touch routing:** a finger down is answered with (window, the app's own id, frame-local x and y); the id says what was touched, the coordinates how (a drag, a pinch, a scroll still need them). An app without a plane keeps today's path: its window as one id, and coordinates.
- **Accessibility and tests:** an op lists the ids on the glass (global id, window, the app's id, its bounding box), and one taps by id: the test harness says "tap Mahere's search field", never "tap at 412, 1880".
- **The killswitch:** the system knows what every touch landed on whatever an app does; the bars and the deck never ask an app.

### The cost

- The plane is u16 a pixel: 8 MB a plane at husky's 1344 x 2992, two a window.
- The owners stay written only when the layout changes; an app's ids are copied into the map's low half at each present of its window, over the rows that present composed, so a finger down, the debug phase and the list op each read the map alone.
- The GPU compose writes no ids on the GPU (GPU-COMPOSE.md decision 10): its rows' ids are written on the CPU after the kernel, as the NEON compose writes them.

### The plane is the map, written at rest (owner, 2026-11-28)

The owner: "no memcopy. also, no hitmap needs drawn whilst a finger is down, AFAIK so that should save us some speed upon scrolling. Same with glide to stop, tap stops the glide so no need to update that part of the hitmap as they may tap on the helm or dash."

- **No copy.** fluor's `claim_hit` writes into the plane's back half directly, with the panel's stride and the frame's offset, and the present flips the head word; the per-present copy in the ferros host (`HitPlane::write`, stage 1 as built) goes. The hit map becomes a borrowed slice with a base, a stride and an offset, pointed at the plane when there is one and at fluor's own map when not (the desktop hosts).
- **Ids are written at rest only.** While a finger is down the widget that took the down owns the gesture until the lift, so no new down can land anywhere else; during a glide a tap stops it, and the display can answer that down with the gliding region's id (every row of a scrolling pane is the pane, for the purpose of stopping it) without a current map. So the hit channel is a no-op during motion and is written the frame after the lift when nothing glides, or the frame the glide stops; the helm and the dash never move and stay right. The display's own `ids_row` copy at present follows the same rule.
- **A second finger is drawn on demand.** The owner: "Second touch does need to have a hitmap in some cases. I think the best strategy is to draw it on demand. Physiologically when the second finger goes down if whatever you're doing lags 1 frame because we need to figure out if the same puck owns it or another does to determine either scale vs orient, etc." When a second finger lands while the map is stale (motion since the last write), the display asks the window for its ids now (a bell to the app, the plane written in that frame) and routes the second down one frame late: the same owner as the first finger means a pinch or a turn on it, another owner means a second gesture.
- **The touch routing reads the shown plane,** never the one being written, which the head word already gives.

## Stages

0. **The design** (this file), for the owner to mark up.
1. **The plane** (built 2026-11-27; rebuilt on the zipped map, 2026-11-28, not yet run on a device): display op 88 gives a surface's holder its plane; fluor's ferros host asks at start and copies its `HitId` map into the plane not shown at every present (fluor src/host/ferros/mod.rs `HitPlane`). Apps with a map: basecalc, Photon (its chrome), Kūaha. Mahere's ferros build has none yet (its touches are its own two-finger solve).
2. **The table and the debug view** (built 2026-11-27; rebuilt on the zipped map, 2026-11-28, not yet run on a device): the fourth phase coloured by each pixel's word, so every app widget shows in a colour of its own; the table hands out ids for the list.
3. **The list and tap** (built 2026-11-27; rebuilt on the zipped map, 2026-11-28, not yet run on a device): display op 89 `hits` (the system's, or anyone's on a development build): every id on the glass with its surface, the app's own id, its box and a pixel inside it; `ferros-bridge input hits` prints it, `ferros-bridge input tap #<id>` taps that pixel (payloads/capture prints long replies 256 bytes a line, then `end`).
4. **Touch routing by id:** the display answers a finger down with (window, id, local x, y); fluor's host takes the id from it.
5. **Pucks:** a puck's square gains an id plane beside its pixels, sampled with them into the circle, so a face's parts are addressable too.

## Open

- A plane in the slot (once slots grow on demand) or a view: the view first, since it is built.
- The handle's per-word select: `Handle::write64` runs `ldp` (the select), `and`, `str` for every word, and `write_words` is that per word, so a masked app's present is three instructions a word thru the slowest path (the owner, 2026-11-28, of the pad's 32 MB frame: "the ldp base mask step in the present sucks. Yeah, that needs to go"). The pair lives in its registers until the next select (SANDBOX.md "The forms"), and the access form takes any width, SIMD included: a run selects once and stores a q register a step. Then damage: a present carries only the rows that changed.
- Whether the deck's circles take the app path too (the map writing its own plane) or keep the display's `CIRCLE` ids.
