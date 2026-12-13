# Puck layers: an arrow per item, a hard interior, an analytic ring (design, the owner's go 2026-12-09)

Status: the owner's go 2026-12-09. Steps 0 to 3 and 5 are built and checked on the host (order of work, below); none has run on a device yet.

The owner, 2026-12-09:
- "It's like arrows. ... point a section of memory to a puck, then it's responsible for its area and always keeping its frames ready, prolly two so it can write to one, then flippity so we get a clean arrow pointing to its buffer, then the GPU can smashey. same with every other layer. and since circles, can't we and not box?"
- "not bottom first, bottom is a layer. Top down bud. Proof tho, I could be wrong."
- "if we cheat with the glow and make sure it always has at least 1px of goodness around it we can assign a hard edge so the interior pixels of that kist/puck/contact/item/whatever maps to its memory and it also knows to apply a circular anti-aliased glow to match. that's what I meant by arrows, and ideally in a scanline non fixed width way but not sure that's a good idea and I also don't know enough about this GPU so you tell me."

## Why: what a dragged puck costs today

The Calendar under a finger on the Pro (ordinal 14, the kept drag lines): 13 frames a second, 2.6 to 2.7 puck boxes a frame at 8.9 to 10.2 ms each.
The display's breakdown of a box: 6919 us whole, 5141 us of it the scene replayed on the CPU inside a 360000-pixel box, 945 us the publish, 6 us the puck's own pixels.
So the cost is the CPU drawing everything else again around the puck (background, glows, the other circles), once per phase that lacks the new square.
The boxes a frame: the dragged calendar (a new square every frame), the clock (it asks for every shown frame and draws at each), and any third puck that changed (puck.rs `phase_due`).

## The model

### The deck's stack, front to back (owner, 2026-12-09)

"we draw the trim, helm/console/controls, then pucks, then glow, then bkgd":
0. **The trim**: the black edge of the glass, its mask and hairline. Frontmost; where it is whole nothing behind is read (gpu.rs `front_glass` already puts it ahead of the bars).
1. **The Helm, the console and the controls**: the bars and what rides them (today's front layer, `front_update`), an open circle's text when one is up, and on the deck what the map draws in front of it, its drop targets ("The deck's overlay", below).
2. **The pucks**, each its own item; where two cross (a travel, a hold's leftover), the smaller in front ("Interesting, smaller one in front, cool. I'm good with that.").
3. **The glows**, each its item's, under every item.
4. **The background**: the page, then the wallpaper. The page holds what the CPU still draws of the deck (the circles that are not pucks yet, with their icons and names, the plane's marks); the wallpaper is the person's image under it, seen wherever the page is clear.

### An item

An item (a puck, a kist's circle, a contact) is a circle d pixels across (radius r = d/2) with three zones:
0. **The interior**, inside r − 1: a hard-edged one to one map to the item's buffer. Each glass pixel is one pixel of its buffer: no blend, no filter, nothing behind it read.
1. **The ring**, from r − 1 to r, a pixel wide and inside the item's own d × d: where the circle's antialiased edge is made. It reads the item's own edge pixel and what is behind (the glow, the page, the wallpaper) and puts the one under the other by the edge's coverage, so no stair-step of the hard interior shows thru a part-opaque glow.
2. **The glow**, from r out to its reach (r/frac past the edge, draw.rs `glow_log`): analytic in the distance from the centre, a layer of its own colour at its own α, as the CPU draws it now; under the ring it holds its value at r.

The interior is where nearly all the pixels are, and it needs no compositing. Order matters only in the ring and the glow.

### An item's fill (2026-12-10; host only, not run on a device)

The owner, on the calendar repainting its whole square on the CPU at each step of a drag: "Or we compute the spiral entirely on the GPU every frame and the CPU literally does lettering and lines."

Under a square's pixel the kernel puts the plane's colour (`PLANE_LO`, `PLANE_HI`). A square may come with a **fill** instead (ferros_puck::fill; `call::SHOW` goes on `[kind][the fill]`): numbers from which the pixel under the ink is worked out at each glass pixel of each frame, so the puck draws only what it letters and the rest of its face moves at the panel's rate with no square behind it.
- **One kind so far**, the calendar's week spiral (`WeekSpiral`: seven rays, a spiral's line, two circles, a shaded ground in the hole and on the ring, black between). The sum is in ferros_puck::fill's own text and docs/PUCKS.md "The fill on the GPU".
- **Where it lives.** Entry i of the fills, `FILL_WORDS` u32 straight after the arrow table's entries (gpu_layout.rs `fill`), written with item i's entry (puck.rs `table`, gpu_fill.rs `words`); the item's `FILL` word says it has one. The words are the sum's constants at the scale the circle is shown at, so a line is as wide on the glass at every zoom.
- **Where it is worked out.** gpu_deck.rs `fill`, inside `item`, at the pixel's place in the square: the glass pixel's own index one to one, else the resample's transform, the same place the ink is read at. Its pixel is opaque and goes under the square's (`under`, the one kernel), then the item's coverage as before.
- **A third kernel** (`DF`, gpu_layout.rs `DF_AT`): the deck's kernel with circles and fills. A job runs it only when a circle that reaches its rect has a fill (gpu.rs `deck`); the kernels without (D, and DI with circles) are the words they were.
- **No address from a puck.** A fill is floats and one colour; the kernel reads its entry and nothing else on its account. The ground's lanes are masked to 16 bits and the lines' coverage is held at whole, so any bits at all give colours inside that puck's own circle and nothing more. The lines' pixel is premultiplied by the display from the puck's colour and opacity.
- **On the CPU.** `WeekSpiral::px` is the same sum in the same f32. The display uses it when it draws a square into the canvas itself (`draw_into`: a square not yet named or mapped, the kernel with fills not loaded, the circles fallen to the CPU), a puck when the display refuses a fill, and tools/compose-check as the kernel's reference.
- **Checked on the host**: the kernel's fill in valhall's emulator against `px` at eight faces and patches, each lane within 2 steps of 65535; the deck's frame with two filled circles (one to one, and resampled at a turn and a scale) against the CPU's, every word within a panel code.

### The buffer: exactly d, at a floored corner, a fixed stride (owner, 2026-12-09: "the square to size sounds good"; "you know I like to floor things")

- **The side is the shown diameter, d**, as today's square. The ring lies inside r, so nothing of the item lies outside its d × d.
- **At a whole-pixel corner**: the square's corner on the glass is x0 = ⌊cx − r⌋, y0 = ⌊cy − r⌋, and the circle's centre is the square's centre by construction (x0 + d/2). A puck always draws whole-pixel aligned; the view carries no fraction. Glass (x, y) is buffer (x − x0, y − y0) at a stride of d: two 32-bit loads, written out.
- **At the circle's turn**, as today (the view's `c`, `s`; rt.rs `show_with`).
- **Always opaque inside**: a square is cleared to α 0 before the puck paints (`px.fill(0)`), so the interior goes `under` the circle's plane colour, a constant from the uniforms, with no memory read.
- **Square, not scanline**: a fixed stride, no span table (the reasons are below, under "Square or scanline storage").
- **What the floor costs at rest**: a circle at rest sits up to a pixel from its exact place. The map's landings are on whole world units already (1.4 pixels a unit on the 8a), so its pack lands each circle on the whole pixel the floor gives, and a settle ends exactly there, with no last jump. In flight a circle between pixels is resampled (below), so slow motion stays sub-pixel smooth until it lands. Circles that touch may sit up to a pixel closer or farther apart; a pixel of overlap is inside both rings, never in an interior.

### While a circle is resized, turned or in flight

- **The puck redraws at the new size.** The display tells a puck its view whenever the size moves by a pixel or the turn by half a pixel at the rim (puck.rs, "The view"). The puck's next square is drawn at the new size and turn, and from then on the map is one to one again.
- **Between the change and that square, and only then, the display resamples** the last square: bilinear, scaled, the turn undone, as `draw_into` does now, in Q16 fixed point (floors). One flag per item in the arrow table says which, set when the circle's geometry no longer matches its square and cleared when a square at the geometry lands. It is uniform across a warp, so a warp never runs both.
- **Which motions need it**: a pinch on a circle, a zoom or turn of the deck (every circle on the glass, until each puck redraws), and a circle in flight between whole pixels (a travel, a settle, a pan by a fraction). A pan by whole pixels moves only the arrow's x0, y0: still one to one.
- **During a zoom at 120**, the pucks are resampled for as many frames as each takes to redraw, as every frame of a zoom is today.

### The per-pixel test: integers, no rounding

The owner's ring trick from Photon (fluor src/paint/shape.rs, `t = (r_out2 - dist2) * inv_diff`; src/paint.rs in fixed point): coverage linear in the squared distance across the ring, so no root anywhere; and here no float either ("Fuck. we're using some IEEE in here and it likes to round only").

For square pixel (i, j), in doubled coordinates from the centre so the half-pixel centre is exact for odd and even d:
- X = 2i + 1 − d, Y = 2j + 1 − d, q4 = X² + Y²: exact u32 for any d the glass holds (|X| ≤ d, so q4 ≤ 2d²);
- interior: q4 ≤ (d − 2)², coverage whole;
- ring: (d − 2)² < q4 < d², t = (d² − q4) · ⌊2^32 / (4d − 4)⌋ >> 17, fluor's linear ramp in Q15. The product stays under 2^32 because d² − q4 < 4d − 4; both steps floor. The ramp is linear in q4 where the distance is not, off by under 1/(4r) of a pixel across a one-pixel ring (r_out² − q = (r_out − ρ)(r_out + ρ), and r_out + ρ is 2r to within a pixel);
- outside: q4 ≥ d², not written;
- **the curve, the owner's toggle** ("Needs a toggle. I need to see the two but you're probably right."): fluor's linear t, or its smoothstep t²(3 − 2t) in Q15 (`ferros_puck::draw::edge`'s curve, slope 0 at both joins, so C¹ where the ring meets the interior and the glow). Both are computed and one is chosen by a select on a uniform, so one kernel serves both. The smoothstep's products stay under 2^32: t² < 2^30, then (t² >> 15) · (3 · 2^15 − 2t) < 3 · 2^30. It is a setting on the device, on the Appearance page under "Temporal dither": a mark "Smooth circle edges", on (the smoothstep) by default, off the linear ramp. It is preference 8 (`ferros_sys::PREF_EDGES`, `circle_edges` in the device document), so it reaches production with the release, and the display passes the byte to the kernel as the `CURVE` uniform at each job;
- the item's every lane times the coverage, >> 15, floored. In the interior the coverage is exactly 2^15, so the pixel is the buffer's to the bit.

Where a float must still become an integer (the present's bake, the box launch's row from its workgroup), the recorder floors: `F::to_u32` truncates (a floor for the non-negative values it gets) and `F::floor` is FROUND toward −∞ (crates/valhall lib.rs `Round::Rtn`). Only float adds and multiplies round to nearest; the test above uses none.

**The glow past the ring.** `glow_log` (draw.rs) is a function of q − r²: its α falls by the same step every octave of it, from full peak at the edge to exactly zero at r(1 + 1/frac), no root and no table. Under the ring it holds its value at r, so the ring's uncovered share shows the glow, never the page thru a gap. The ring reads the item's edge pixel at its coverage, under it the glow, under that the page and the wallpaper, and stops where opaque. No hard interior edge is visible thru a part-opaque glow, because the glow is behind the antialiased edge, never in front of a hard one.

**Branchless, per the hot-path rule**: every lane computes q4, t and the curve, and the results are chosen by selects on the masks (`ssa::U::select`), never by a branch per pixel.
The reads are the one place a branch could pay:
- **Branchless**: every lane also reads behind (the glow, the page and the wallpaper); `under` keeps an opaque top, so the words are the same, at about 2 more reads per interior pixel.
- **One warp-level skip**: the reads behind under `ssa::when` on "not opaque" (the deck's kernel stops behind an opaque warp this way now). A warp of 16 interior pixels skips them; a warp that touches the ring reads them for its lanes. Per pixel the path stays select-only; the branch is per warp, and only around loads.
- Measured both ways by compbench mode 25 (A against E below); the display takes the warp-level skip until the numbers say otherwise.

### A puck's buffers, in today's terms

- **Where they are.** The puck's slot of the pucks' window (`PUCKS_WINDOW + j * PUCK_BYTES`, the kernel's `PUCKS` table), its frames given by the kernel from the pool as the puck asks (`puck_size`, SYS_DMA x1 = 6), its base never moving.
- **Two buffers already.** rt.rs `next_offset` places each new square clear of the one the display holds, so the slot holds two squares. A masked puck paints first in its arc's scratch and copies in thru its handle (`Square::write_words`).
- **Unchanged.** The puck allocates nothing new; the copy stays on the puck's own core.

### The flip: the arrow

- **The puck's side**: the SHOW it already sends (offset, side, the turn) is the flip, and its doorbell, so the display never polls a word.
- **The arrow**: one entry per item in a table in the display's GPU block: the square's GPU address, its side, its turn, and the circle on the glass (corner x0, y0, diameter d, turn, plane colour, whether the map is exact).
- **Written** by the render thread at the top of its pass, where it takes squares today (puck.rs `due`). No job is in flight then, because every deck job is waited for, so no job ever reads half an arrow. **Read** by the deck's kernel.
- **The answer** to the SHOW comes when the display takes the square, as now: from then on the other buffer is the puck's to write again.

### The sampler: a resampled square read where it lies (2026-12-11)

Owner, 2026-12-11: "could we point the item interior at the last known good map that's padded to make our sampler happy and always keep it pointed so we can throw the deck items around and not worry about the buffer?" Built on the host, not run on a device.

- **The square's rows are padded.** A square `d` a side lies in its slot with its rows `ferros_puck::row(d)` pixels apart: `d` up to the next multiple of 8, a multiple of 64 bytes, which is what the Pro's texture unit needs of a plane (docs/GPU.md, gputest's input 17, run 6: a square 1347 a side with rows of 1352 read to the bit, the padding never read). The puck draws its `d` by `d` face as before and the runtime spreads the rows (`rt::show_filled`; basecalc does the same in its own writer). The pixels past `d` in a row are nothing and nobody reads them.
- **A new SHOW.** `call::SHOW` is code 3. Code 2 (rows `d` apart) is refused, so a puck built before this shows its name and no sheared square. Every puck is built and stowed again with the display.
- **A texture an item.** In the display's block after the arrow table (gpu_layout.rs `TEX_TABLE_AT`): a resource table of one entry, one sampler (linear, in texels, held at the edge), and for each item a texture descriptor and a plane whose texels are the square itself in the GPU's view of the pucks' slots. gpu.rs `deck` writes them from the arrow table before each job, so they point at whatever square the table names: the newest the GPU may read, which `puck::due` already holds at the last good one while a grown slot is not yet named.
- **The kernel** (gpu_deck.rs `item`): one to one is still a load, the pixel to the bit, now at the padded stride. Resampled is one `ssa::sample4` (valhall: one texture instruction for the four channels, the handle a value, item i's texture) at the Q16 place plus half a texel, each channel back to 16 bits rounded. It takes the place of eight loads, eight selects and the weights by hand. DI is 804 words (905 before), DF 1125 (1231), the peak 53 and 54 registers.
- **What changes on the glass.** A place past the square's side reads the side's own pixel, where the loads read nothing: at a turned or scaled circle's rim the ring now fades the square's own edge colour, not a darker one. The filter's weights are the sampler's 8 bits rounded to nearest, where the loads floored them.
- **Checked on the host**: tools/compose-check's deck runs, the reference reading each square as valhall's `tex::linear` does, padding filled with noise. 10 and 9 of the owed words are one 8-bit code from the reference (0 and 6 before; not traced further, the bar is one code), none written outside a rect or a flip's circle.
- **Not known until a device runs it**: a texture instruction inside the items' walk and its conditional block (gputest's were straight line), and a plane whose texels lie in the pucks' window, not the client's own block (run 6's square was in the block).

### A GPU job still reading the old front

- **Today's order is safe with two buffers.** After the answer, the puck may write the square before the arrow's new target. Its last reader was a job of the previous pass, and the display waits every job before the next pass begins.
- **If jobs are ever pipelined** (submitted and not waited before the next take), the display holds the answer: it marks the retiring buffer with the seq of the last job that named it, and answers when the queue's `DONE` passes it (GPU-COMPOSE.md R1/R4 applied to a puck's buffer).
- **A third buffer buys no safety**, only that the puck never waits for the answer. The puck already paints in its scratch while it waits, so only its copy waits.

### How the GPU reaches a kist's memory under the fence

- **Today's view.** The display's GPU view (op 5, kernel `dv_stamp`) names window surfaces read-only by (slot, generation). The kernel stamps a surface only while a live owner holds it under that generation. A surface given back while viewed keeps its frames held and admitted until the GPU service says no table maps it (`dv_settled`; the proof is GPU-COMPOSE.md 2.2).
- **The change: puck slots join the view by the same rule.** Op 5 names puck slots with the generations the display already has from `BELL_PUCKS`. The stamp lists each slot's frames, as many as it holds, and the service maps them `PAGE_RO | NX`.
- **The new case: a shrink.** `puck_size` gives frames back while the puck lives. A viewed slot's dropped frames stay held until the settle.
- **When op 5 is called**: when the shown pucks change or a slot grows, never per frame. Until the view names a grown slot's frames, the arrow stays on the square it had.

### A square's frames (ordinal 15, 2026-12-09)

As first built, the second half of "When op 5 is called" was missing. Op 5 went out only when the set of (slot, generation) changed, and a slot growing changes neither. A deck job goes in thru the queue, not a call, so it carries no stamp and reads the tables the display's last call made. On the production Pro the deck packed into the screen, a circle grew, its square was drawn past its slot's first 2 MiB frame, and the next deck job faulted (TRANSLATION_FAULT at slot 1, G#250480). The circles then fell to the CPU for the display's life.

- **The count.** The kernel counts each change of a slot's frames (`PuckSlot::resizes`, u16, wrapping) and stamps it on every call the puck makes, in the two bytes that were zeros.
- **The stamp's count.** The display keeps the latest count per slot, never going back (`gpu::puck_seen`). It reads it just before each op 5: that op's stamp carried at least those changes (`PUCK_STAMPED`).
- **The hold.** A square handed over under a count past the last op 5's is not taken while the GPU composes its circle (`puck::due`). The GPU thread sends op 5 again; the square is taken at the next pass after. The puck waits in its SHOW call meanwhile, so the square the display has stays whole and is shown, resampled. That is the same lag as any slow puck: one op 5 per frame boundary the square crosses, not per size.
- **Why a later change cannot hurt a held square.** Growing appends frames. A slot shrinks only right after its puck is answered for a square at the slot's start, down to twice that square (ferros_puck rt.rs `show_with`), and that square is the newest the display has.
- **The check as well.** The service now answers op 5 with each puck slot's frames its tables map. A square must also lie inside those. If one is stamped and still does not, that should never happen: it is kept in the flash log (slot, frames needed, frames mapped) and that circle goes to the CPU for the scene.
- **At a failed deck job with circles**, the kept line names each square in the job's table: slot, where in it, side, frames needed, frames mapped.

## Every circle from a buffer at its size (2026-12-13; host only, not run on a device)

Owner, 2026-12-13: "We maintain at the VERY LEAST two buffers that has the icon in it, the first is the original 256x256 converted to whatever colourspace makes sense, likely g2t, then a second buffer that tracks the size of the deck item we draw the outer circle colour and trim first, then sample the image underneath the circle. This second buffer is what the live deck circle interior points to. We then make another buffer when the size changes, draw into that with the ring and icon to size and repeat until we get a buffer from the puck that's sized, ringed and ready."

- **What it covers.** Every circle of the deck that is not a puck's square on the GPU: a kist's icon, a puck's own icon until its square is ready, a loading pie, the slate, the ferros mark. Until this the scene drew each into the canvas on the CPU, from its sprite when it held still and straight from the icon's chain every frame while it was resized or turned (the Pro, 2026-12-13: a pinch's frames 8.7 ms of scene each, a circle's drag 5.5 ms).
- **The buffer** (payloads/display sized.rs): a square of canvas pixels at the circle's side d, rows as a puck's square's, in the sprite arena (the text layer's room in the display's GPU block while no region is up). The circle's body is drawn into it two pixels past its edge, so the edge the GPU makes lands on whole art.
- **The item** is a puck's with one bit more (gpu_layout.rs `item::OWN`): the kernel reads the buffer from the block, not from the pucks' slots, and takes its pixel as the canvas's own (no darkness to light, no plane under it). One to one while the circle is shown at the buffer's side and turn; thru the entry's transform and the item's texture while it is not. The pucks' entries and these are one table, the smallest first.
- **When a buffer is drawn**: when its circle has none; when what it shows changes (the icon, the theme, lit, the pie's shares); and in a frame the map does not call moving (the camera op's byte 13, bit 1), when the circle's side or turn is no longer the buffer's. A moving frame draws no buffer for a size: the GPU samples the one there is.
- **The table's bound** is every circle a scene can hold (`ITEMS_MAX` 2^8, a circle's index being a byte), where it was the sixteen pucks. Every pixel of a job that runs the walk still tests every entry: the tile lists ("How a pixel finds the items over it") are owed, and the Pro's numbers with some thirty entries say how soon.
- **A full arena.** A circle with a buffer of what it shows keeps it, sampled; one with none is drawn at half the side, and half again, until it fits. At rest the arena is then started over at the next scene, which is asked for, once: an arena full again straight after is too small for the view and stays as it is.
- **Flights.** The display refuses a flight from images (op 45, status 3) while any circle is composed this way: the canvas holds no circle to take an image of, and a flight's frames are sampled and presented on the CPU. The map then flies by whole frames, each composed on the GPU with the circles sampled from their buffers. The page growing in its circle as a sampled buffer is owed, with the removal of the flight's CPU code.
- **Still drawn by the CPU into the canvas on a whole frame**: every circle and glow while a region is up or the GPU does not compose circles.
- **Always thru the sampler** (2026-12-13, owner: "Force all thru the sampler always but do a test with a 1:1 nearest and a 4:1 bilinear"; host only, not run on a device). The one to one loads are gone from the kernel's item: every circle's inside, a puck's square and the display's own buffer alike, is read thru the sampler and the entry's transform on every frame, at rest too. A square shown at its own side and turn has the transform of no change (origin 0, a texel a pixel), each pixel's place a texel's centre, which the linear filter gives back to the bit (tools/compose-check: the circles that were one to one are still exact). The filter is linear; display op 86's 11 makes it nearest and 10 linear again, a measure. The emulator's nearest filter is Mesa's account, not yet set against the Pro as the linear one was. The circles' corners and sides are still whole pixels: placing them finer is the next step.
- **Placed finer than a pixel** (2026-12-13, owner: "do implement the subpixel. the soft look will be nice since it'll blend with how it looks already"; host only, not run on a device). While the GPU composes the circles a circle's centre is where the camera puts it, to a 256th of a pixel, and its radius is its own: the centres' snap to whole pixels is gone from the scene's two loops (it stays for the capture's own drawing and with the GPU's circles off). An entry holds the whole pixels that hold the circle (`item_box`: the corner floored, the side the diameter rounded up and one more), the circle's centre from that corner and its radius in half pixels as f32 (`CX2`, `CY2`, `RAD`, where `DD`, `INNER` and `RECIP` were), and the transform as f32 texel places (`item_place`, the one function for a puck's square and the display's own buffer). A pixel's coverage is its centre's distance inside the radius, a pixel's worth whole, by the smoothstep or linear as before; the circle's edge moves with the circle and not a pixel at a time. At rest the display's own buffer is drawn again for the circle as it lies, part of a pixel and all, so the sampler reads texels' centres and the icon is sharp; while it moves the buffer it has is sampled where the circle is. A puck's square is the app's: its circle is at the square's centre, so at rest it is read up to half a texel off its pixels and is a little soft until that is settled (see below). A whole-pixel shift of the canvas is not taken while the GPU composes the circles: none of them is in the canvas, and they do not move by whole pixels. A flip's job writes inside the circle of the entry's box a pixel wider all round (`arrow_square`), which holds the circle wherever in a pixel it lies. tools/compose-check: circles at parts of a pixel and odd radii beside the whole ones, the reference the kernel's f32 steps, 1 and 6 words off by one code in the two presents, none outside; the tile lists with every circle anywhere in a pixel, 3374197 pixel hits, none missing.
  - Open: a puck's own pixels at rest. Its square's centre lands on a part of a pixel, so the app's text is filtered between two texels. Either the camera's rest lands on the grid, or a puck's circle takes the nearest whole place at rest (a step of at most half a pixel at the motion's end), or it stays soft; the owner's to see on the glass.
- **The glows** (2026-12-13, owner: "glows need worked out on a GPU kernel"; host only, not run on a device). A glow table after the fills (gpu_layout.rs `GLOWS_WORD`, `glow`: 2^8 entries of 16 words), its count in `ONLY_D`'s second word, written with the arrow table from the last scene's glows (sized.rs `glow`, told once a scene in its order, the ones that reach no pixel of the glass left out). The kernels with circles walk it after the circles' walk (gpu_deck.rs `glow`), each glow `under` the accumulator while it is open: draw.rs `glow_log` at the pixel, the same profile (full from the edge to q0, down by the same step every octave of q, none at the reach), the colour at α = peak times it, then the state's multiply as black at α = dark times it. q comes as (D − r)(D + r) in f32 with D the pixel's distance from the centre, so the edge holds to D's last bit at any radius; the log is the special function unit's. The scene draws no glow into the canvas while the GPU composes them, and their boxes are owed as before. A job runs the kernel with circles where a circle or a glow reaches its rect. tools/compose-check: four glows (one with a multiply and a centre on a half pixel, one about a circle off the glass, one with a multiply and no light) under the circles in every run with circles, 16780 reference pixels inside a glow, every word within the tool's allowance, the f32 edge the whole numbers' edge at every pixel. DI 1058 words, DF 1377, peak 54 registers.
- **Checked**: tools/compose-check runs two such circles among the cases (one to one at 24; shown at 28 from a buffer of 22 turned 0.4 radians), part clear so what lies behind is checked thru them: every word within the tool's allowance (0 and 1 words off by one 8-bit code in the two presents), none written outside. DI 822 words, DF 1141, both peak 54 registers.

## The deck's overlay: the drop targets in front of every circle (2026-12-10)

The owner, 2026-12-10: "The about, kill and unstow options are not in front of all the deck items..."

- **The cause.** The map sends its drop targets (payloads/map targets.rs `drop_draw`: each one's word, disc and edge) as the first ops of the deck's frame, and the display drew a plain frame's ops straight into the canvas. That put them in front of every circle the CPU draws there, a kist's included. A puck's circle the GPU composes is not in the canvas: the deck's kernel puts the arrow table's circles in front of the canvas, so each such puck covered a target it lay under.
- **The order kept.** The targets are controls (the stack's item 1): in front of every circle, the dragged one included, as they were over the canvas's circles all along (first in the frame is frontmost). A kist's circle and a puck now pass behind a target alike.
- **The layer.** While the GPU composes the pucks' circles (`gpu::arrows`), a plain frame's page ops before its camera op are kept apart (`OVER_NEW`) and drawn into a layer of their own at the frame's end (display main.rs `over_frame`), which the deck's kernel reads as its text layer: in front of the arrow table's circles, the canvas and the wallpaper, behind the bars and the trim. No new op, no new kind of layer and no new memory: the layer is the scrolled page's ring (`deck_layout`'s fourth), idle while no region is up; a region asked takes it back (`over_drop`), and the overlay's next use clears it once.
- **Drawn only where it changed.** The ops go thru the open circle's own diff (`ops_frame`, `front_frame`'s body): a frame that sends the same ops again draws nothing, so a drag with the targets grown whole draws none of them (until now their six discs were drawn into the canvas again every frame); while they grow, each frame clears and draws their three boxes.
- **Read only on its rows.** The kernel's `TEXTB` uniform names two bands of rows, and a warp on a row outside both reads nothing of the text layer. The overlay names the rows its ops reach in the top half of the glass and those in the bottom half (the targets: the top's disc, the two corners'), so the rows between cost nothing; an open circle's text names every row, as before. The kernels grew by 14 words each, their registers as they were (22 and 54).
- **The cost, argued, not measured**: on the Pro's glass the three targets grown whole reach 466 rows at the top and 466 at the bottom of 2992. On those rows a pixel reads 8 more bytes, and where a target is opaque (about 0.68 Mpx of those rows' 1.25 Mpx at full growth) it no longer reads the canvas and the wallpaper behind it. GPU-COMPOSE.md 6.14's early stops put a layer's read near a third of a nanosecond a pixel: about 0.4 ms more read, 0.2 to 0.45 ms less (without and with a wallpaper), so a whole-glass job moves by under a few hundred microseconds either way. Read on every row instead, the layer would cost about 1.3 ms a whole-glass job, which is why the bands are there. The CPU's side: growth frames clear the targets' three boxes in the layer (0.87 Mpx, 7 MB) before drawing them as before; frames at rest save the draw.
- **Without the GPU's circles** (no GPU, the hit map's view, a flight's image being made, a region up): the ops go into the canvas as before, where every circle is and they are in front of them all. No deck frame falls to NEON since 2026-12-10 (GPU-COMPOSE.md 6.16), so the redraw of the ops into the canvas for one that did (`OVER_HELD`) is gone: a frame the GPU does not take is not composed, and the overlay stays in its layer for the frame that is.
- **A band or a scroll band in a plain frame** (ops 20, 93) sends the ops after it into the canvas: the overlay keeps no band, and no client sends one on the deck.
- **Hits.** The targets were never in the hit map and need not be: the finger that lights one is the drag's own, already the map's, and `drop_over` tests it against the targets' discs before anything else, whatever lies under it. So a target is in front of every circle for a touch as for the pixels.
- **The capture** (op 30) composes the overlay in front of the canvas as the kernel does. It still shows nothing of a puck's circle the GPU composes (the canvas holds none of it): as before this change, not changed here.
- **Checked on the host**: tools/compose-check runs both kernels with the text layer on every row, on two bands with rows between, on one band and on none, with and without circles: every word equal to the reference, none written outside. Not run on a device.

## Do circles on the deck overlap? (from the map's code)

- **At rest, never; they touch.** After a hold, `push_apart` (payloads/map main.rs) pushes every overlapping pair apart until they touch with a hair of air (`AIR`, 4 world units Q8), the held circle never moving. A pack (jam.rs, the Lubachevsky-Stillinger compression) lands each circle on whole world units "touching without overlapping", where under `TOUCH` (1/16 pixel) of overlap counts as touching, and it logs the most overlap left.
- **Under a finger, briefly.** `push_apart` runs at most 8 rounds per move ("a few rounds settle it"), so in a crowd a moved circle can overlap its neighbours by what 8 rounds did not drain, until the next move or the lift.
- **In a travel, yes.** A pack, Back or Again sets every circle travelling to its landing on its own path (`travel_to`), and I found no collision step in it, so paths can cross and circles can pass over each other mid-travel (to confirm on the glass with a pack from a crowded deck).
- **In a zoom, a pan or a turn of the camera, no new overlap.** Every circle's place and size scale together about the camera, so contacts stay contacts.
- **The display already has the order for an overlap**: the circle under a pixel is the smallest first ("the smaller is drawn on top", map main.rs `Deck` hit test).

So interiors are disjoint everywhere except a hold's leftover and a travel's crossings. At rest, order matters only where two rings meet at a contact (a few dozen pixels a contact: two 1-pixel rings crossing) and where glows overlap rings and each other.

## Front to back, and the proof

The owner was unsure of the order and asked for a proof. With the hard interior it reduces to the ring and the glow, and top down still wins there.

**One puck's flip** damages its circle, inside its own d × d (its glow does not change with its face). The Calendar at 600 pixels across has 280908 interior pixels and 1884 ring pixels, 282792 in all (counted by compbench mode 25's own test). Reads below are layer pixels read, two 32-bit words each, with the one to one map (one buffer pixel a glass pixel).

**Top down** (`under` from an empty accumulator, stop where opaque, the warp-level skip):
- interior: the front layer (1, PASS mid-glass) and the buffer (1), then opaque: 2 × 280908 = 561816;
- ring: the front (1), the buffer's edge pixel (1), the glow (analytic, no read), the page and the wallpaper (2): 4 × 1884 = 7536;
- warps that straddle the ring read behind for all their lanes: about 2 × 16 × 2 × 600 rows ≈ 38400 more at most;
- in all about 0.61 million reads and 282792 writes into the phase.

**Bottom up** (the painter's order): the wallpaper, the page, the buffer, the front at every pixel, nothing able to stop early: 4 × 282792 = 1.13 million reads, and a blend for every layer.

**What the numbers say.** Top down reads about half as much here. Under the interior it reads nothing behind however many layers are there: with the page split into glows, icons and circles, bottom up reads all of them and top down none.
The bigger saving is not the order but the path: one GPU job over a circle instead of the CPU's replay of the scene in a box, once per phase.

**Expected time, with the one to one map; an estimate to be measured**:
- the deck's whole-glass job is 2.7 to 3.1 ms for 4.02 million pixels (GPU-COMPOSE.md 6.13), about 0.7 ns a pixel, reading the front, the canvas and the wallpaper at most pixels and running the present;
- a flip's job reads 2 layers at nearly every pixel, about what the deck's job reads, and runs the same present, so about 0.7 ns a pixel: 282792 pixels ≈ 0.2 ms of GPU;
- plus the queue's round: the deck's small jobs at rest measured 380 us at the least (GPU-COMPOSE.md 6.13), so 0.4 to 0.6 ms a flip from the call to the job's end;
- against 9 to 10 ms of CPU per box today (2.7 boxes a frame: 26 ms), about twenty times less per circle, and one job a flip instead of a box per phase lacking it;
- while a circle is being resized (the resample), the interior reads 4 buffer pixels instead of 1: about 0.35 ms of GPU, for those frames only.

## How a pixel finds the items over it

**Built 2026-12-13 for whole frames and flips alike (host only, not run on a device).** Measured on the Pro with 196baf12, every pixel of a job testing every circle and every glow: the scene 16 to 600 us a moving frame, the GPU about 7.4 ms a whole frame's job, the publish about 20 ms, some 48 frames a second.
- **The tiles** (gpu_layout.rs `TILE_LOG2` 6, `tile_lists`): the glass in 64-pixel tiles. Each tile is two words, where its list starts and how many circles and glows it names; a list is u16 places in the arrow table (its order, front first), then in the glow table. A circle is named where its disc reaches the tile; a glow where its ring of light does, so a tile wholly inside a circle holds none of that circle's glow.
- **The room** is after the deck's layers in the block (`deck_layout`'s `tiles`), sized from the glass for every tile naming every circle and every glow, so no list is ever cut and nothing is refused: 2 MiB on husky (987 tiles), the block still 2^28.
- **Made before each job** for the tiles its rect touches (gpu.rs `deck`), by three passes over the tables with no scratch. One bound for the walk (`ITEMS_MAX` passes at most, ended at the list's end or an opaque pixel): valhall's loop is a loop, so the several recordings by bound the notes below speak of were not needed.
- **The kernel** reads its tile's words and walks its circles, then its glows (gpu_deck.rs `record`). DI 1091 words, DF 1410, peak 54 registers.
- **Checked**: tools/compose-check makes the lists for every deck run as the display does, with every word as before (0 and 1 words off by one code in the two presents), and checks the lists alone on a 500 by 333 glass (8 by 6 tiles, neither side a whole number of them) with up to 40 random circles and glows a run, over the whole glass and over random rects: 2625857 pixel hits, none missing from its tile's list, every list in its table's order, 2.31 entries named for each one that hits.

- **A flip's job** names its items in its uniforms, from the scene's geometry the display already keeps (`GEOM`): this circle, and any circle whose ring or glow reaches into it (the neighbours it touches), smallest first. No search per pixel.
- **A whole frame** (a pan, a turn, a zoom, a travel) uses a list per 64 × 64 tile (COMPOSITOR.md rule 2's tile). Each tile holds an offset and a count into one list of item entries, smallest first, built on the CPU when the scene changes. The Pro's 1344 × 2992 glass has 21 × 47 = 987 tiles. A pixel reads its tile's entries and tests only those, one integer multiply-add each in doubled coordinates (q4 above) against (d − 2)² (interior), d² (ring) and the glow's reach squared.
- **The walk's bound.** valhall's loops (`ssa::iterate`) take their most passes at record time. So that no list length becomes a ceiling, the kernel is recorded for several bounds (2, 4, 8, 16 and on) and the display picks the one for the job's longest list. A travel crossing many circles picks a longer one for those frames.
- **Today's ceilings stay where they are**: sixteen puck entries in the display (`puck::N`) and sixteen puck slots in the kernel. This design adds none.

## Square or scanline storage, and what this GPU can do today

The owner asked about scanline, variable-width storage. My answer: keep square buffers, and measure the launch, not the storage.

- **The memory at stake is small.** A 600-pixel circle's square is 2.88 MB; the circle alone is 2.26 MB. Spans save 0.62 MB a buffer (21 %), 1.2 MB a puck for both, inside a 64 MiB slot whose frames come from the pool as asked.
- **What spans cost.** With spans, each pixel's address comes from a table (its row's start and first column) read first: a dependent load before the pixel's load, which the square's fixed stride does not need. The puck also paints into an odd shape instead of the square it paints now.
- **What actually costs GPU time is launching invocations that do nothing.** A box job over 600 × 600 launches 22800 warps of 16 (38 blocks a row, the last one partly past the side). The 21 % outside the circle exit after one test. A block table (each 16-pixel block touching the circle: its row and block) launches 18212 warps, the outside ones never. That is a table of blocks to launch, not of storage, and it reads one warp-uniform word per invocation.
- **Decided** (the owner did not dispute it): square buffers at a fixed stride. Mode 25 still measures spans (B) beside the square, so the choice stands on the Pro's numbers.

### valhall's kernels today (crates/valhall `ssa`)

- **Loads**: `load` (32 bits), `load16`, `load8` at a uniform's base + (a register index << shift) + an immediate. The index may come from an earlier load, so a table-then-pixel dependent load is expressible now. A G2t16 pixel is two 32-bit loads, as the deck's kernel reads the canvas.
- **Branches**: `when`, a real branch that a warp skips when none of its lanes needs it. The deck's kernel stops reading behind an opaque warp with it.
- **Loops**: `iterate(max, ...)`, each lane stopping on its own, the bound fixed at record time.
- **Workgroups** with shared storage (`workgroup`, `shared_load`, `shared_store`).
- **Not there**: no texture-unit op in the recorder, so a bilinear sample is four texel loads and the weights by hand, as `draw_into` does on the CPU.

### The measurement: a compbench mode

Mode 25 of payloads/compbench (src/circle.rs the scene and its CPU reference, src/kernel.rs `record_circle`) composes a 600-pixel circle into one phase over a full-screen front, glow, page and wallpaper, 2^10 jobs each way. It reports the round's and the GPU's µs per job (least, median, 99th, most), and checks every variant's words against the box's before timing. tools/compbench-check checks each kernel, emulated, against the CPU (`compbench-check 64 circle`):
- A (`CIRCLE_BOX`): the square at a stride of d, the box launched, the integer q4 test, the one to one interior;
- B (`CIRCLE_SPANS`): span-packed storage, the box launched, each lane reading its row's span (warp-uniform) and then its pixel;
- C (`CIRCLE_BLOCKS`): the square, launched by a block table (only the 18212 blocks of 16 touching the circle, against the box's 22800);
- D (`CIRCLE_RESAMPLE`): A with the Q16 bilinear sample in the interior (the resize case), timed at one to one and turned by 1.5°, to price the one to one map against resampling;
- E (`CIRCLE_EVERY_LANE`): A with every lane reading behind, against A's warp-level skip of the reads behind.

On the host (2026-12-09): every kernel emulated matches the CPU to the bit, the smoothstep and the linear ramp both, the resample at one to one and turned, 282792 pixels inside and nothing written outside. The kernels are 327 to 430 words of code, peaking at 24 to 30 registers. The GPU times are the Pro's to give.

If C beats A by little, the box launch with a test stays. B is only worth it if C or A show a bandwidth bound that 21 % of memory would move.

## The four phases, the 10 Hz flip, and what goes

- **The phases stay**: compose once, dither four times (COMPOSITOR.md rule 7). A flip is published like every other content: one job over the circle into the next phase, armed at once (`publish_next`'s path), and the other three phases marked dirty over the circle (`PHASE_DIRTY`), filled before they are shown.
- **The 10 Hz flip stays a pure idle dither.** A puck's rate is its own flips', each shown at the next panel frame, and never changes the flip's rate.
- **The page draws no disc where a puck's circle is**: the glow runs to its edge as now, and the puck's layer makes the disc and its ring.
- **Goes**: per-phase puck boxes (`phase_due`, `PHASE_SEQ`), the canvas's memory of squares (`CANVAS`, `canvas_holds`), the clipped replay for a box (`CLIP_PHASE`, `BOX_SUM`, `DRAG_BOX`), the quick flip (`quick`, `finger`, `moving`, `call::MOVING`; an old puck sending the bit is ignored). The clipped replay of an older frame inside a box is also the likely source of the rare box artifacts, so those go with it.
- **`LAST_FRAME` stays** as the page's own last ops, replayed only when the page itself changes (a glow, a binding, a puck gone). A puck's flip never replays it.
- **NEON keeps today's path** for when the GPU is not serving (after a jump, op 86 off): `draw_into` and the boxes, at 10 Hz as now. (As planned then. Since 2026-12-10 the deck has no NEON publish at all, GPU-COMPOSE.md 6.16: while the GPU does not serve, no deck frame goes out. `draw_into` and the boxes remain as the CPU drawing a circle into the canvas, a layer the GPU composes: a loading puck, a square not yet named or stamped, the circles after a job with them failed, a flight's image.)
- **No CPU drawing of a puck's square (owner, 2026-12-13)**: "A circle the GPU cannot read yet shows its icon until it works." Until then a circle the GPU did not compose was sampled into the canvas on the CPU (`puck::draw_into`, by bands or into a sprite, and its box drawn again from the last frame at each flip): a second way to draw the same circle, and the hand-over between the two was where a circle could be dropped with no line. That path is gone from the display, with its list item, its sprite and its record of what the canvas held. A circle whose square the GPU may not read (not named in its view yet, handed over since the stamp, on a fill with no kernel for it, the GPU's circles off, a flight's image, which the CPU draws whole) is drawn by the scene as a kist's: its puck's own icon, or the slate where it has none. A square that is its puck's first, or lies in another slot, generation or count of frames than the last, has the deck drawn again whole (puck.rs `due`), since only a whole scene asks the GPU for it; one more of the same kind does not. The hand-over's line on the console reads "goes to the GPU" or "shows its icon", and the kept lines for the lasting causes (the kernel with fills not loaded, the service not saying its frames, the circles fallen) say icons where they said the CPU. Where the text above and below says the CPU draws a puck's circle, that was so until this day. Not run on a device.

## What paces a puck that draws every frame

- **Under arrows, a puck's flips are its rate.** Each flip costs one circle job, so a puck that flips every frame holds the glass at 120 while it is shown (the held 120 Hz cost 0.37 W, measured earlier).
- **The clock flips every frame today because it asks for every frame** (`call::FRAMES`) and draws at each, so under arrows the loop would sustain itself: its flip makes a frame, the frame tells it, it draws again.
- **Its motion would ask for that rate.** The seconds ring's sweep edge at a 300-pixel rim moves 2π × 300 / 60 = 31 pixels a second, a half-pixel step every 16 ms (about 60 flips a second). The hex face's fastest ring turns every 16 seconds, 118 pixels a second.
- **The owner's ruling** (2026-12-09: "clock governed to 10fps is plentyfine when centered/focused and even 1fps when not centered/focused"): the clock leaves `FRAMES` and draws by its own deadline, at most 10 squares a second while it is large and 1 a second otherwise, never on a frame's tell. Large is the view's bit (at least half the panel across, ferros_puck::rt `View::large`): a tapped puck is flown centred and tangent to the panel's sides, so a centred clock is a large one. The view carries no "centred" bit; a clock zoomed past half the panel without a tap also gets 10, which is the owner's "focused". docs/PUCKS.md has it in the Clock's row.
- **`FRAMES` stays** for post-lift settles (the Calendar's), which end.

## What is measured to prove it

- **A kept line per gesture and per burst of flips** (the flash log, `ferros-bridge log kept`): `display: puck flips, A#n shown in A#t ms, A#r a second; A#j jobs, A#g us GPU a job, A#p kpx a job; render thread A#c us a flip`.
- **The idle ten-second line** gains the circle jobs and their GPU µs beside the deck's.
- **A kept line per scaling** (the owner, 2026-12-09, on a puck that lags a zoom: "I'd keep render stats fo sho"), from the first frame that shows a circle at a size its square was not drawn at to the first that shows none: `display: pucks scaled, A#n frames shown resampled in A#t ms; A#k squares answered, A#a ms each, A#m ms the longest; a square shrunk to A#s and stretched to A#g 256ths of its side at most`. An answer runs from the frame that first stretched a square to the next square taken, a hold for its stamp included ("A square's frames"). Shrunk past 512 (half the side) is where bilinear's four taps start to shimmer; the owner expects a lagging puck's next square to close the gap before that shows.
- **The compbench mode above** for the storage and launch question, on the Pro, before the display's kernel is written.
- **The bar**: the Calendar under a finger at the panel's rate, its jobs under 1 ms, the render thread under 1 ms a flip. If the rate stays near 13, the Calendar's own paint is the bound (its squares taken a second say so), and that is the puck's to make faster.

## Order of work, after the owner's go

0. compbench: mode 25, A to E. Built and checked on the host (above); the Pro's numbers wait for a run there.
1. The clock's pacing, per the owner's ruling: 10 a second large, 1 otherwise, by its own deadline (payloads/clock). Done.
2. The edge toggle: preference 8 in the kernel (bytes 8 to 10 freed from the old display's surface generations) and the map's mark on the Appearance page. Done; read by nothing until step 5.
3. Kernel: puck slots in the display's view (`dv_stamp`, held and settled as surfaces, shrink included). Done: op 5's `[q][q × (puck slot, generation)]` after its windows (ferros_sys `Queue::view_pucks`), the stamp's bit 5 with each slot's frames, admitted read-only; the GPU service maps slot j at `PUCKS_VA` + j × 64 MiB (G#50_3600_0000 on), its key carrying each slot's frame count so a shrink makes its tables again. The kernel and the service go to a device together, before any display that names pucks.
4. Pucks: the square drawn at exactly d for the circle at its floored corner (crates/puck rt). Needs no change: the view's d is already ⌊2r⌋ (display puck.rs `seen`), the side a puck draws at, and the corner is the display's (step 5).
5. Display: the arrow table in the block, the deck kernel's items (interior, ring, glow, smallest first; flip jobs over a circle, tile lists for whole frames), the page without the pucks' discs, publish into the next phase plus dirty, `CURVE` from the preference, the kept line. tools/compose-check against the CPU. Built (payloads/display), as follows:
   - **The arrow table** (gpu_layout.rs `ITEMS_AT`, `item`): an entry a circle, written by `puck::table` before every deck job from the last whole scene's circles (`puck::arrow`: corner, side, turn, plane) and each puck's newest square (slot, offset, side, turn), smallest first. One to one when the square's side and turn are the circle's; else the Q16 transform for the resample.
   - **The kernel** (gpu_deck.rs `record(true)`): between the scrolled page's ring and the canvas, a walk of the table (`iterate`, bound 16, puck.rs `N`), each circle by the integer test above, the plane under the square's pixel, every lane by the coverage, `under` the accumulator, ending where it is opaque. The square is read thru `PUCKS_VA` (step 3). The resample's four neighbours read only inside the square, else nothing, as `draw_into`.
   - **Two kernels**: the walk keeps its loop live across the pixel's other work and peaks at 54 registers (compose-check), the kernel without it at 22. So the deck records both, and a job runs the one with the walk only when a circle in the table reaches its rect (gpu.rs `deck`). Whether 54 registers cost the whole-glass frames with a puck on them is for the Pro's numbers; splitting such a frame into the plain kernel and circle boxes is the next step if they do.
   - **Tile lists are not built**: every pixel of a job that runs the walk tests every entry (at most 16 integer tests). The tile list waits for the Pro's numbers.
   - **The page**: a circle the GPU composes is not drawn on the canvas at all (its plane neither); its glow is drawn about the square's centre and radius (`puck::arrow_circle`), so it meets the ring the GPU makes. Under the ring the glow is not held at its value at r: the page shows there, as under the CPU's edge today.
   - **Which circles**: while the GPU serves the deck (`gpu::arrows`: the deck kernel with the walk loaded, a kernel with `BELL_PUCKS`), for each puck on the glass that is not loading and whose square lies inside what its slot holds now and is named in the GPU's view. A scene asks the view for the squares it would give the GPU (`gpu::pucks_want`, op 5 from the GPU thread, never a frame), draws them on the CPU until they are named, and is drawn again when they are. Not for the hit map's view nor a flight's images (NEON presents them). When the GPU stops composing them, or a job fails and NEON presents, the deck is drawn again with them on the CPU (`puck::check`); a failed job that composed circles (a square the GPU's view did not map: a service from before the pucks' view takes op 5 and ignores its pucks) keeps them on the CPU for the display's life, said once on the console.
   - **A flip**: a new square of a circle the GPU composes is one deck job over the circle's box into the phase the flip shows (main.rs, the flip's boxes, `publish10x4` from the canvas), nothing drawn on the CPU; each other phase gets its own at its flip, as the boxes did.
   - **A flip writes its circle alone** (2026-12-11; the owner, with the fade view on: "I'm seeing pixels outside the puck get drawn ... the square area around it appears to redraw the entire glow, wallpaper, all of it. I thought we were doing a pick and sample straight thru the internal section only"). As first built the job wrote every pixel of the circle's box with its margin, the corners and the margin composed again from the glow, the page and the wallpaper to the words they already held. Now the job's rect is the circle's own square and its uniforms name the circle (gpu_layout.rs `dslot::ONLY`, `ONLY_D`): the kernels with the circles write a pixel only inside d² (the interior and the ring), and a warp wholly outside does nothing. compose-check runs every case with circles again as a flip of the largest: the words inside equal the whole job's, none written outside the circle. Not yet seen on a device.
   - **`CURVE`**: preference 8 at each job, the smoothstep unless the person chose the linear ramp.
   - **Measured**: the kept line at a drag's lift, `display: puck flips, A#n shown in A#t ms, A#r a second; A#j jobs, A#g us GPU a job, A#p kpx a job; render thread A#c us a flip`, beside the boxes' line; and a ten-second line `display: puck flips A#f, A#j jobs: ...` while any flipped.
   - **Checked**: tools/compose-check runs both kernels in valhall's emulator against an integer reference of the stack (six circles: one to one, off the glass's edge, resampled at a turn and a scale, overlapping, side 2, odd and even; both curves; with and without the text, the ring and the wallpaper): every word equal, none written outside.
6. Retire the box path on the GPU path, keep it for NEON. Done with step 5: a circle the GPU composes is never drawn into a box on the CPU (no `draw_into`, no clipped replay, nothing of it in `CANVAS`), and a new square of one is flipped at the next panel frame whether a finger is on it or not (puck.rs `quick`), one job over its circle. The boxes, `canvas_holds`, the clipped replay and the finger's quick flip stay for the CPU's path (no GPU, a square not yet named, the hit map's view, a flight's images), and per-phase tracking (`phase_due`, `PHASE_SEQ`) stays for both, since it says which phase still lacks a new square. Still a whole redraw: a new square with the temporal flips off (preference 4, spatial only).
