---
name: feedback-cache-page-buffer
description: Owner, 2026-12-05 - a Settings page is drawn once into a buffer the GPU moves; only the rotating top text and live controls redraw, in their own layers; the page redraws on content or scale change
metadata:
  type: feedback
---

Owner, 2026-12-05, on the Settings scroll capped near 110 by the map redrawing the whole page's text each frame: "aside from the rotating top text, each page (except when scaling) stays the same so we can cache and move that whole buffer."
**Why:** the compose path is the GPU's (see [[feedback-gpu-final-compose]]); the CPU's per-frame cost must be the band coming into view and the live parts, not the page.
**How to apply:** a page is one layer, drawn once, composed by the deck kernel at the scroll offset; redrawn only when its content or the scale preference changes; the rotating top text, a slider under a finger, the Log page's rows are their own small layers over it. Measure the CPU draw per scroll frame beside the frame rate.
