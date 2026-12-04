---
name: front-sensor-calibration-plan
description: The owner's plan (2026-12-03) to calibrate the TMD3719 under the OLED and the rear VD6282 ourselves: Sekonic as truth, tungsten for IR, RGB panels for the matrix, then a per-pixel panel leak map per primary, with paper, skin and the VCSEL bounce
metadata:
  type: project
---

Owner, 2026-12-03 ("Google did a shit job"): ferros calibrates its light sensors itself.
- **Truth:** a Sekonic spectrometer (380 to 780 nm). It does not reach the IR, so a real tungsten lamp (a heavy bulb, no phase-cut flicker) is the IR source: Planck fitted to its visible scan gives the temperature and the curve extends to silicon's cutoff; dimming it changes the IR share, and the slope across settings gives the IR leak per channel. RGB panels with Sekonic-scanned emission carry the visible matrix fit (IR-corrected RGB to VSF RGB, VSF's LMS as the observer). Six channels used (clear, red, green, blue, wideband, IR). Clear and the Sekonic's lux set the absolute scale.
- **The display is not a source** (no perfect reflector), but the panel's own light is subtracted by difference: each light read with the screen black and with a white field at a known DBV.
- **Exclude the proximity VCSEL** from the data: the AoC samples ALS between bursts; each capture logs the proximity block so overlap shows.
- **Capture tool:** the Cal kist (black screen, capture button, live readouts near the bottom scaled by the unit, exposure state and a saturation mark) over a light mailbox from the sensors process; one console line per sensor with every raw float. Absolute value = counts / (gain x integration time), unclipped until the AoC's lowest gain bottoms out; the OLED's few percent transmission keeps direct sun in range.
- **Later, the panel leak map:** light red, then green, then blue, pixel by pixel (patches first, single pixels inside the radius where a patch still reads) outward from the sensor until below the dark-room floor; the same against white paper and against skin (the owner's belly); the VCSEL bounce against the same; a few chosen materials to lock it in. Separates the internal leak from glass reflection from what proximity sees.
- **Not possible today:** changing the VCSEL's drive or the ALS gain (the registers are the AoC driver's; the AP has no bus to the sensor). An IR blaster from the VCSEL is out (no carrier modulation).

**Why:** the datasheet responsivity is the bare die; under the OLED the stack's transmission reshapes it and passes IR well, so per-unit calibration is the only honest path to a white point (True Tone) and a trustworthy proximity.
**How to apply:** measurements go thru the Cal kist's console lines; keep raw floats in the AoC's order until the fit names them. See [[display-frame-costs]] for why the capture must not redraw on a timer.

**Measured 2026-12-04 (the grid sweep, keys/husky/cal-2026-12-04/):** the leak is one bump peaking near x 425 y 199, half-max 42 to 63 px, gone by 60 px; the raw report's channels are 1 clear, 2 red, 3 green, 4 blue, 5 IR, 6 wideband, 7 the packed gains, 8 the integration µs; red reads only on the channels (lux clamps at zero); blue leaks a quarter of red or green; the reference fields need a settled gain word. The registry push now lifts the ALS gain cap to 11 everywhere (payloads/sensors usf.rs OVERRIDE); Google's own leak model is a luma histogram over one rectangle (335 to 465 by 120 to 270) with polynomials in luma and DBV.
