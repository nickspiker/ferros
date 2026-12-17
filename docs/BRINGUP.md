# BRINGUP: the three boards, line by line

Owner, 2026-12-17: "I'd also like a full bringup list for our three targets and status for each line item, then we can prioritize and knock some shit out."

husky is the Pixel 8 Pro, akita the Pixel 8a, komodo the Pixel 9 Pro XL. This list was first read from the area docs, the memory notes and commit messages on 2026-12-17, not re-run on the devices; a cell is corrected when a run says otherwise. The area doc holds each line's detail. akita has not been on the bench since about 2026-12-08, so nothing built in December has run there.

**runs**: a recorded run on that device. **partial**: some of it runs. **built**: built, never run there. **none**: not built. **blocked**: cannot go on until something else does, or at all. **?**: no record.

## Bring-up

| Line item | husky | akita | komodo |
|---|---|---|---|
| Boot from the bootloader | runs (seed in slots, 12-11) | runs (hv gate, slot b, 11-06) | runs (seed alone in slot b, 12-16) |
| Seed / one vault | runs | built (the older kvault only) | runs |
| Slot marking | runs | runs | runs |
| Own restart thru the seed | runs | built (still thru the bootloader) | runs |
| Kernel install over the cable | runs | built | runs |
| A/B updater | partial (written 12-09; the new slot proving itself unrecorded) | built | blocked (no komodo release) |
| Installer (ferros-flash) | runs (locked install 12-05) | blocked? (an 8a refused unlock 12-15, which unit unrecorded) | none (no board manifest) |
| Board in the release | runs | built (published, never installed) | none (approved 12-17, FLASHER.md step 3) |
| Memory map / frame pool | runs | runs | partial (husky's ranges, no memblock proof) |
| SMP | runs | runs | runs |
| CPU clock policy | runs | runs | partial (policy off, the big core held at 3.1 GHz) |
| Idle / power gating | runs | partial (CPU_SUSPEND refused) | none |
| Thermal | runs | runs (one reading) | partial (zones read once per BOOT.md; no chip reading found 12-17) |
| UFS | runs | runs | runs |
| Panel / modeset | runs (every mode) | runs (120 Hz) | partial (60 Hz, kept as the bootloader left it) |
| GPU | runs | runs (husky's firmware) | runs |
| Deck GPU compose | runs | partial (the deck's compose unrecorded) | runs |
| Touch | runs | runs | runs |
| Killswitch chord | runs | built | built (untried) |
| Restart chord | runs (production) | built (its hv needs a rebuild) | built (untried) |
| USB device / cable | runs | runs | runs |
| USB host mode | none | none | none |
| Battery gauge | runs | runs | runs (read only) |
| Charger control | partial (timer and 3 A; steps unrun) | built (no akita table) | none; husky's routine fails there every 8 s and fills the log |
| PMIC rails / meters | runs | runs | partial (meters skipped) |
| WiFi | runs | runs | runs (joined at the glass) |
| IP stack | runs | runs | runs |
| Bluetooth | partial (scan and connect built, run unrecorded) | partial (firmware up, no scan) | partial (firmware up, no scan) |
| NFC | runs | runs | none (its ready read resets komodo) |
| Cellular modem | runs (registration and data) | partial (no SIM) | none (S5400, other pins) |
| eSIM | partial (GetEuiccInfo1; no SGP.22 client) | none | blocked on the modem |
| GPS | runs | runs | blocked on the modem |
| Speakers / amplifiers | partial (hand spawn only) | ? | none |
| Microphones | partial | ? | none |
| Cameras | runs (four RAW; the tele has no focus) | runs (three) | none |
| Laser ranger | runs | no such part | ? |
| Torch | built (the capsule is stored; no run recorded) | built | none |
| Accelerometer / gyro / gravity | runs | runs | runs |
| Light / proximity | runs | partial | runs (no raw light) |
| Barometer / magnetometer / spectral | runs | ? | ? (listed, not read) |
| Haptics | partial (registers verified, a buzz unrecorded) | partial | none |
| Fingerprint | blocked (FINGERPRINT.md: the secure world holds the bus) | ? | blocked (FINGERPRINT.md, the same wall and a closed sensor) |
| TPU | partial (firmware answers, no inference) | none | none |
| Entropy / ira | runs | runs | partial (jitter fails its test, the TRNG alone) |
| Time: RTC, sync, zones | partial (zones read; sync unrun) | partial | none (the RTC read is skipped) |
| Attest / unlock | runs | runs | runs |
| ferros anchor (op 37) | built | built | built |
| Fleet session | built | built | built |
| Phonebook announce | runs | built | runs |
| Kists / stower / warrants | runs | runs | partial |
| Heal of missing components | partial (the lack found 12-17, the fetch unrun) | built | built |
| Photon | runs | runs | starts, cannot reach the network (v0.163.0); v0.163.1 waits on a stow |
| Android start (hv) | runs | runs | none (no hv) |
| Deck / map | runs | runs | partial (clock and WiFi circles) |
| Wallpaper / icons | runs | runs | blocked (needs a release or the heal) |

## Calibration

Owner, 2026-12-17: "then we have calibration stuffs too. the pixel trace on the screen to see if it lights or not to get our mask right, camera cutout, all that. spectral profile for cams, display, audio profile with the calibrated mic". The method for the display's lines is BOARDS.md "Every new model, profiled on the unit before release"; each needs the owner's hands or instruments at the device.

**measured**: done on the unit, the result where the code reads it. **taken**: another board's or a vendor's value in use, unmeasured.

| Line item | husky | akita | komodo |
|---|---|---|---|
| Mask outline: each corner's dead pixels, row by row | measured (11-08; the left corners traced, the right mirrored, checked in the dark) | partial (no trace; the radius fitted by eye) | taken (husky's map) |
| Mask outline: the glass radius fitted over the trace | measured (80.5) | partial (95.25, fitted by eye) | taken (husky's 80.5) |
| Mask outline: the camera hole's dead pixels, row by row | measured (11-08; rows 33 to 116, checked by the white ring) | measured (11-08) | taken (husky's map) |
| Mask outline: the hole's knockout circle and bottom row | measured | measured | taken (husky's) |
| Side keys: the power key's top and bottom row | measured (11-06: 933 to 1124) | measured (11-06: 629 to 797) | taken (husky's rows, kernel board.rs) |
| Side keys: the rocker's top and bottom row | measured (11-06: 1279 to 1660) | measured (11-06: 932 to 1271) | taken (husky's rows) |
| Side keys: which key is which pin, and the chords | measured | built (same pins, untested) | partial (pins read; chords untried) |
| Light and proximity sensor's place under the glass | ? | ? | ? |
| Refresh rates counted | measured (every mode) | measured (60, 120, 30) | none (60 Hz only) |
| Emission duty against brightness (photodiode) | measured (12-05) | partial (the knee found; per rate unmeasured) | none |
| Luminance, transfer, primaries' spectra (i1 Pro) | measured (10-17, 10-22: 227 spectral readings) | measured (11-08: 234 spectral readings) | taken (Google's brightness table) |
| VSF RGB to the panel from the measured profile | measured (10-24) | ? | none |
| Display power per rate and brightness | measured | partial (a dark screen only) | none (meters skipped) |
| Touch edges against the glass's map | ? | partial (owner's taps; contacts and edges left to do) | ? |
| Camera colour (the IDT per camera) | measured (owner's captures of 10-21, four cameras) | taken (Camera2 matrices, no sensitivity; waits on a spectral calibration) | none |
| Camera flat field, black per half | partial (blacks measured; no flat field capture) | ? | none |
| Camera focus calibration | partial (the factory's read at the desk, 11-22) | ? | none |
| Light sensor against the Sekonic | partial (first fit 12-04; the report's fields not all named) | none | none |
| Magnetometer | none (reads uncalibrated) | ? | ? |
| Speaker and microphone response (calibrated microphone) | partial (the sweep tool runs with the device's own microphones; no reference microphone profile) | ? | none |
| Speaker protection (factory V/I record) | none (needs an oracle capture) | ? | none |
