---
name: owner-decision-tmd3719-direct
description: Owner, 2026-12-05 - ferros will not use Google's AoC driver for the TMD3719 (it keeps the IR diodes for its own proximity, clips wideband, hunts gain); drive the chip's registers directly from the AP
metadata:
  type: project
---

Owner, 2026-12-05, on learning the AoC's TMD3719 driver keeps IR1 and IR2 for proximity baselining, clips the wideband near 74 raw and hunts its gain at the ladder's light: "if google is actually using the chips internal proximity whatever, it's not good and we won't be using it."
Decision: the front sensor is driven by ferros over its own bus (the registry names it: the AoC's i2c0, address G#39, 400 kHz), all eight channels ours (clear, red, green, blue, leakage, wideband, IR1, IR2), gain and integration ours; Google's driver and its report go. The gain table Google calibrated per unit (`<channel>_gain<n>_ratio` in the registry) is kept as data.
**Why:** the matrix's knife edge is the missing infrared; a per-unit calibration with the owner's lights needs the chip's counts, not a derived report.
**How to apply:** the route is SENSORS.md "The way in", second option (the AP drives the sensor's bus); the first step is reaching the AoC's I2C controller from the AP with the AoC's ALS driver stopped, then the chip's ID register. See [[front-sensor-calibration-plan]].
