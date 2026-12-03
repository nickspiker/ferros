---
name: laser-ranger-vl53l8cx
description: The Pro's laser ranger (ST VL53L8CX at G#29 on the main camera's bus) ranges from ferros since 2026-11-30; 8 x 8 at 8 Hz; the depth puck; boot 1.4 s at bus divider 1; its firmware in the vault, never the repo; the 8a has none
metadata:
  type: project
---

Owner, 2026-11-30: "Does this thing have a laser distance focusey thing?" then "Sounds like a good puck idea." The Pro's main module carries ST's VL53L8CX (Google's tof-tarasque, LDAF) at G#29 on hsi2c_1, powered with the main module (kernel camera_power.rs drives its reset gpp15-0). The 8a has none (its "LDAF" rail name is a shared config).

- **Driver**: payloads/camera/src/tof.rs, ST's ULD (BSD-3, stm32duino/VL53L8CX) ported: boot, firmware download, NVM offsets + default crosstalk, 8 x 8 (`resolution`, calibration sent unaveraged), rate, results walked. The firmware (86016 B), config (972, its one macro byte = 2), xtalk (776) and NVM command (40) live in the Pro's vault as `cam.tof.*`: extracted from vl53l8cx_buffers.h, never committed.
- **Ops**: RANGE 13 (one-shot, logs frames), RANGE_OPEN 14 / RANGE_FRAME 15 (held until a frame past `after`) / RANGE_CLOSE 16 (the session thread owns the module). A camera OPEN stops a session first; PROBE/RANGE answer 5 while one runs; idle `UNASKED_US` stops it. camtest fourth byte G#10 = RANGE, G#11 = session.
- **Boot time (measured 2026-12-03)**: 8.6 s at first; the firmware's 84 KiB over the bus was 93 % of it (the chip's own bring-up ~0.3 s). Batched TX FIFO feed → 4.4 s; bus divider 1 (TIMING_FS3, ~4x the kernel's 7 ≈ 200 kHz; the chip takes 1 MHz) → 1.37 s, checksum passes, 64/64 zones good. `Bus::divider` sets it for the ranger only and restores.
- **Power (rough, 2026-12-03, active clock profile both ways)**: ranging session about +480 mW whole-device over idle-after; rails L26S_TS2_AVDD ~49 mW + L12S ~48 mW on, S1S_VDD_CAM 21→47 mW. Most of the rest was the driver's 64 Hz ready-poll (since changed to sleep until the frame is due). By the rails alone (b1270): the module + ranger cost about 135 mW ranging (S1S_VDD_CAM 21→62, L26S 47, L12S ~48). The ranger's own rails: 8 Hz 95 mW, 1 Hz 66 mW: ~4 mW per Hz over a ~62 mW floor (ST autonomous mode: ranging core sleeps, MCU + rails don't). 1 Hz buys a third, not 8x; ST's SLEEP power mode between reads is the lever (not built). The Depth puck ranges 1 Hz small, 8 Hz large (v1). The interrupt line (ldaf-irq) is not wired.
- **Depth puck** (payloads/pucks/src/depth.rs, option blake3 "ferros puck depth", wants puck + camera): owner's design, "I'd do an 8x8 and just normalize it. then center it inside the circle. put the min dist up above in the arc the 8x8 doesn't draw in and max dist in the bottom arc". The ranger is grouped under the camera right ("it's 'seeing' in a sense"). Stowed on the Pro v0 2026-12-03.
- **Open**: the zones' orientation on the glass (cover one side of the lens to check); Lumis "a center laser range and show that position as a mark on the slider" (owner: "Possible", not committed to); autofocus later, "not sure yet".

**How to apply:** the stored `camera` driver on the Pro may be my test build (native capsule); backups in keys/husky/capsules-before-tof-2026-11-30 and -12-03. Test with `camtest 08000010` (RANGE) and `A0000011` (session, 160 frames).
