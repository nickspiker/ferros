---
name: present-stage-on-gpu
description: Owner, 2026-12-04 ("Cool. Build it!"): apps render G2t16 working values only, never panel codes; the present stage on the GPU turns the composed canvas into panel codes once per frame (ambient adaptation, ODT, power law, dither, a per-window absolute select); the app-side bake of 2026-11-12 goes; NEON keeps a per-frame ODT as the fallback
metadata:
  type: project
---

Decided 2026-12-04 after the ambient display build showed its cost: since 2026-11-12 every app baked its own pixels into panel codes (the bake request, op 65, the BAKED flag), so any change of the ODT, a white point or a brightness stop, meant every app redrew (EV_BAKE) and the wallpaper read again; the ambient adaptation had to be gated at a cone-gain move of 2^-7, a step by the owner's rule.
- **The design:** every app's surface is G2t16 (alpha and darkness in VSF RGB, gamma 2, white at Q14, the headroom above), composed front to back with `under` as now; the present stage on the GPU does the rest per frame: the adaptation (cone-space 3 by 3 blended by the estimate's weight), the ODT (husky, akita), the panel's power law, the four-phase dither, with a per-window select so a window shown ABSOLUTE (op 22's mode byte bit 5) gets identity and the absolute white level in the paper mode. The bake request is answered as identity for old capsules, BAKED surfaces pass thru during the transition, fluor stops baking. NEON keeps a per-frame ODT (the pre-November present) for frames the GPU does not take.
- **What falls out:** every white point or brightness change is per frame and C¹ by construction; screencaps are working values; the panel is the display's alone, so one app binary runs on any panel (Jeff's 8a and the Pro share capsules with no rebuild).
- **Status (2026-12-04 night):** built (payloads/display present.rs, gpu_kernel.rs `present`, bake.rs the identity; fluor's scratch frames G2t16; op 65 answers the identity; `window::PANEL` for Cal's raw panel codes). The canvas holds g2t codes (2^16 tanh v). Stored on the Pro and compared against the old display at the same brightness: deck 90 % of pixels within one code, a page 99 %; the green glows over the wallpaper lose the wallpaper's red (out-of-gamut green clipped after the mix, not per layer). Not measured: the GPU kernel's cost (Pro left USB), Cal 10 and basecalc 0.3.3 built not stowed.

**Why:** the bake was the right trade while NEON composed every frame; with the GPU composing, a 3 by 3 on the way to the panel costs nothing and the bake only costs.
**How to apply:** the ODT and any colour adaptation live in the present stage; never add a baked path back. See [[ambient-display-modes]] and [[display-frame-costs]].
