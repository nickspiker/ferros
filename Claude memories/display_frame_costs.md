---
name: display-frame-costs
description: Measured 2026-12-03 on the Pro: what a display frame costs on NEON (full scene ~40 ms, a puck box 2 to 5 ms, a region call 11 to 28 ms, a pan a shift) and why the deck idles at 9 to 10 frames a second with pucks
metadata:
  type: project
---

The display's own console accounting on the Pro, 2026-12-03 (b1270, the owner's deck of about 28 circles and 7 pucks):
- A puck's redraw between frames is a clipped replay of the whole scene into its box: 2 to 5 ms each ("puck boxes, 64: ... scene 2070 us across the cores, 97k to 200k pixels"). The Depth puck at 8 Hz large, the Timer and the Clock ticking made 64 boxes every 2.3 s, so the deck idled at 9 to 10 display frames a second and about 4.8 W whole-device (the camera session's rail meter).
- A frame where the circles move under a turning or zooming camera (a rotate, the pack's travel after it) replays the full scene: about 40 ms a frame ("before the bars 39 ms, 0 calls"). A pan shifts the published canvas instead, so it runs at the panel's 120 Hz. This is the owner's "rotate and it goes SUPER SLOW, the auto fit drops to like 5, then I pan and it's back to 120".
- A region call (the settings pages, op 15) publishes the whole window on NEON: 11 to 28 ms each whatever the batch holds. The Log page's first build redrew on every console line, and each redraw made the display log a long pass, which rang the console bell again: a loop at 10 frames a second. Fixed the same day (one draw per console move; the card and rows bounded to the band).
- The panel was at 120 Hz throughout (display op 7 answers 120): what reads as "not 120" is the display's work per frame, not the panel.

**Why:** the pack is already computed once (jam::pack) and the travel is springs; the per-frame cost is the display's scene raster, so "skip the touchy calc" (the owner, 2026-12-03) does not apply there. The lever is the GPU composing the scene and the windows ([[gpu-online]] "GPU-cached buffers measured": caching is a 5% lever, the publish off NEON the large one).
**How to apply:** before tuning a motion for smoothness, read the display's "long pass", "puck boxes" and "frames/s" lines for that gesture; a motion that redraws moving pucks or turns the deck cannot pass about 25 frames a second on NEON today. Count pucks and their rates when the deck idles hot.
