---
name: owner-decisions-2026-12-11-lettering
description: GPU lettering from signed-distance glyph tables; keys and letters on the GPU in one step; tables shipped as previous-pixel differences, raw on disk after install
metadata:
  type: project
---

The owner's decisions on sampled lettering, 2026-12-11 (some relayed by the ferros session, the last two typed to the puck-layers session).

- Glyph tables are signed distance from the outline's edge, made by us and shipped, never generated on the device ("WE generate them and ship them. Of course we keep them uncompressed on disk"). 64 texels an em accepted ("you think 64 is enough? then I'm down!"); glyphs cropped to their boxes.
- The go: "do that for the text, wherever or everywhere or however you want, I'll take a look on the glass once you get it installed and then we can go from there."
- The keyboard: keys on the GPU in the same step as the letters ("keys on the GPU in the same step"), not letters over CPU-drawn keys first.
- Overlapping (kerned) glyphs: the max of the two distances ("Just set to max of the two and ignore it?"), which is the union's distance field.
- Shipping: the table stored as differences from the previous pixel so whatever packs the release compresses it, then the uncompressed cropped glyphs written to disk at install ("if we ship and do the diff from previous px for our maps, the ROM should compress that itself well, then we just put the uncompressed cropped glyphs on disk during install"). He prefaced it "in my mind could be wrong". No new compressor.
- Where a table lives follows [[owner-decisions-2026-12-08-fonts]]: the attest face's in the display capsule, the others in the vault with their faces.

**Why:** lowest latency at a key and at boot ("I'm just trying to make latency as low as possible"), one nice system keyboard used everywhere.

**How to apply:** tools/glyph-table is the generator. Not ruled by him: the distance's span (8 texels built), weights from one table by moving the threshold (he called it "a nice bonus"), pages past 256 glyphs. Measured 2026-12-11 on Oxanium's 1.3 MiB page: zlib 443 KiB raw, 338 KiB as left differences (a quarter smaller; the plane predictor is no better).
