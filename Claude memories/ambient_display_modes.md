---
name: ambient-display-modes
description: Owner, 2026-12-04: Appearance gets two options beside the absolute ODT: the white point following ambient, and white point plus brightness ("paper", white at illuminance over pi); the newest sample per composed frame, no ramps; the estimate's weight tapers C1 toward E in the dark and under high IR
metadata:
  type: project
---

Owner, 2026-12-04, after the illuminant calibration ("add two options under appearance in addition to the current absolute ODT"):
- **Three states under Appearance:** absolute (today's ODT, E white at the set stop); ambient white point (a von Kries 3 by 3 in cone space from E to the ambient white, in front of the ODT); white point and brightness ("paper": the white level from the illuminance, illuminance over pi, 500 lux giving about 160 nits, replacing the fixed stop, C1).
- **The estimate:** the newest raw light sample, each channel divided by its gain factor, the panel's own light at the sensor subtracted (the leak kernel times what the display shows in that square centimetre at the current brightness, a sum the display makes per frame), then the measured 3 by 4 matrix to VSF RGB (keys/husky/cal-2026-12-04/matrix-aoc-report-to-vsf-rgb.txt; the kernel from the grid sweep). Model-tier constants for now, a per-unit override from the vault later.
- **Timing:** the newest sample, the next composed frame; nothing animated, no ramps, no timers (the owner, the same day). Confirmed in the build of the present stage (2026-12-04 night, [[present-stage-on-gpu]]): every change is taken, no gate (the 2^-7 cone-gain and 1/32-stop steps are gone), as present-stage parameters; no app redraws, the wallpaper is not read again.
- **Tapers:** the estimate's weight is a sigmoid on the channel counts against the quarter-count quantum, so a dark room lets go of the white point smoothly toward E and the brightness mode stops at the lowest stop set; under a high IR ratio (the AoC's float 10 above about 1.5, a filament) the weight leans toward E too, until the bus route gives the IR term.

**Why:** the eye gives up colour adaptation in the dark and the measurement gives up too; a threshold would be a step the eye feels. Paper is the model: a sheet in the room's light.
**How to apply:** build in the display (the estimate and the adaptation) and the map (the Appearance switch); see [[front-sensor-calibration-plan]] for the measurements this rests on.

**Per window, not global (owner, 2026-12-04: "think about camera and how we may want to honor absolute profiles and not honor the screen rendering preferences but only for that window section"):** a window may declare its colour absolute (a camera preview, a picture, a video; the UI never does); its pixels go thru identity instead of the adaptation and keep the absolute white level in the paper mode, within the working format's headroom, while the deck, the pages and the quick row around it follow the room. The display gains a window op for the bit; Lumis sets it for its preview and pictures (the camera session's side).

**The three names and the relative rule (owner, 2026-12-04, on the glass):** the modes are absolute, colour and relative (the third was "paper" for a night). Relative follows the room's illuminance all the way down, like a sheet of paper in a dark room, from the lux value, which stays usable where the channel counts are noise; the brightness slider is no floor in relative and every brightness control (the Appearance slider, the Back page's dots, the quick row's pull) greys out while it is set, the value kept for when the mode leaves. Colour tapers to E on the counts' confidence; in a 15 to 20 lux room it holds E by design, which looks like "doing nothing".
