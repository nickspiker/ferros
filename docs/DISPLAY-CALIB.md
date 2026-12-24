# DISPLAY-CALIB — the husky panel, measured

The google-hk3 panel measured with the owner's i1 Pro (calibrated spectrometer) through ArgyllCMS `spotread`, patches driven through ferros (`tools/display-calib.sh`; the readings are `data/oracle/display/husky-hk3/calib-20261017-1018.csv`). Raw 8-bit codes on the 8 bpc DSC link, DECON at 8 bpc with no DQE: this is the **panel's native response**, nothing of Android's colour management in front of it. Dark room, instrument face-down on the glass, centre of the panel, 2026-10-17.

## Luminance per DBV, full white

| DBV | measured | the driver's table |
|---|---|---|
| 196 | 1.93 nits | 2 |
| 400 | 9.24 | |
| 853 | 49.6 | (the AOD DBV) |
| 1353 | **133.0** | 140 (−5 %) |
| 2000 | 316 | |
| 3307 | 986 | 1000 (−1.4 %) |
| 4095 HBM | 1488 | 1600 (−7 %) |

The driver's nits table holds to within ~5 %; the top end reads 7 % under its nominal, which is the panel (temperature, age) or the instrument's absolute scale, not something ferros does. White drifts slightly cooler with brightness (y 0.329 → 0.323).

## The EOTF at 140 nits (DBV 1353)

A 17-step grey ramp, code 0 → 255. Black is 0.000 (OLED). Per-code gamma exponent (Y/W = (c/255)^γ): 2.17 at code 16, 2.19 at 48–80, 2.14 at 128–160, 2.08 at 240; least squares over codes 16–240: **γ = 2.185**. Against the sRGB EOTF the panel is **−53 % at code 16, −25 % at 32, −13 % at 48**, within ±6 % from code 80 up: the panel is a plain power law with **no linear toe** — deeper shadows than sRGB, the look Samsung tunes for. It is not gamma 2.0 either (VSF's), so a VSF → panel transfer is needed per channel: L = v² (VSF) → c = L^(1/2.185) (panel), one 256-entry (or 1024 at 10 bpc) table, folded into the gamma2tanh render.

## Primaries and white

| | x | y | Y at full code (nits) |
|---|---|---|---|
| red | 0.6800 | 0.3199 | 32.9 |
| green | 0.2510 | 0.7066 | 95.3 |
| blue | 0.1401 | 0.0444 | 7.87 |
| white | 0.3092 | 0.3239 | 133.0 |

Wider than DCI-P3 (P3: G 0.265/0.690, B 0.150/0.060 — this green and blue sit further out), red on P3's. White is **~6750 K**, a little below the D65 locus (0.3127, 0.3290) toward green-blue; it is not Illuminant E (⅓, ⅓), VSF RGB's white. Additivity: R + G + B = 136.0 nits against white 133.0, **+2.3 %** — a small panel non-additivity (current limiting under full white), fine for a profile.

RGB → XYZ at full code, cd/m² (1931 observer, from the xy and Y above):

```
X   69.92   33.84   24.83
Y   32.89   95.27    7.87
Z    0.01    5.71  144.53
```

## What it means for the pipeline (DISPLAY-DESIGN.md §6)

- **Transfer:** render in gamma2tanh (gamma 2 + roll-off), then the per-channel VSF→panel table above. Dither at 10 bpc keeps the shadows clean where 2.185 compresses them.
- **White:** two defensible choices. (a) Display white = panel white: VSF's equal-energy white renders as the panel's native 6750 K, full luminance, the usual "media white = display white" practice. (b) Adapt to E: scale channels so equal VSF RGB measures (⅓, ⅓) on the glass — costs ~15 % luminance and the panel's white never looks "white" next to anything else. Recommended: (a), stated in the profile so the maths knows.
- **Gamut:** a 3×3 from VSF RGB's monochromatic primaries (703 / 523 / 462 nm) to the panel's, evaluated under the observer VSF uses (Stockman–Sharpe 10°); the i1 Pro can save spectra (`spotread -O file.sp`) so the panel primaries can be placed under the same observer rather than through 1931 xy. Out-of-gamut handling is gamma2tanh's per-channel roll-off.
- **Brightness:** DBV 1353 is 133 nits on this unit; the shell's brightness policy works in nits via the measured table, not in DBV.

## The full profile (2026-10-22)

Measured with the same i1 Pro through `tools/display-profile.sh`: 227 readings, every one spectral (380–730 nm, 10 nm), the raw spotread output kept beside the CSV (`data/oracle/display/husky-hk3/profile-20261022/`: `readings.csv`, `spotread.log`, `report.md` from `tools/panel-white report`). The shell was off for the session (vault `home.off`), so only the kernel's measurement patch reached the panel: a disc 1 cm across (193 px at 489 ppi, checked with a ruler) at the centre, the instrument on it throughout. Same unit, same 8 bpc path as above, ABL's panel state.

**No limiter.** A full white screen gets what a 1 cm spot gets, at every brightness:

| DBV | 1 cm | 2 cm | 4 cm | full | full ÷ 1 cm |
|---|---|---|---|---|---|
| 196 | 1.9 | 1.9 | 1.9 | 1.9 | 1.003 |
| 400 | 9.2 | 9.2 | 9.1 | 9.2 | 0.997 |
| 853 | 49.9 | 49.8 | 49.6 | 49.3 | 0.986 |
| 1353 | 136.2 | 136.1 | 135.8 | 132.5 | 0.973 |
| 2000 | 324.6 | 324.9 | 325.0 | 318.2 | 0.980 |
| 2600 | 588.5 | 590.4 | 592.8 | 580.8 | 0.987 |
| 3307 | 984.2 | 989.1 | 1002.0 | 991.2 | 1.007 |
| HBM | 1471.9 | 1479.3 | 1500.2 | 1517.1 | 1.031 |

- **Full field:** at most 3 % lower than the window, at mid levels. This is the small sag the 2026-10-17 additivity reading saw (R+G+B 2.3 % over white, measured full field). In the window, R+G+B matches white to +0.1 % at DBV 1353 and −0.3 % at 3307. At HBM the larger areas read higher, which follows the order of the readings (the panel warming), not the area.
- **Held white:** 30 s of full white loses 0.2 % at DBV 3307 (989 → 987) and 0.9 % at HBM (1511 → 1498). That is a slow thermal drift, not a step.
- **Average picture level:** the 1 cm white disc on a surround from black to full white varies within ±1 % at DBV 3307 and within 3 % at HBM.

Neither the panel nor anything left on from ABL limits brightness by area, level or time in this mode. Any HDR roll-off is ours to design.

**Gamma does not move with brightness.**

| DBV | channel | Y at 255 | γ (16–240) | worst step off the fit |
|---|---|---|---|---|
| 1353 | grey | 137.75 | 2.189 | 8.6 % at 16 |
| 1353 | red | 33.46 | 2.206 | 3.4 % at 64 |
| 1353 | green | 96.20 | 2.205 | 2.5 % at 64 |
| 1353 | blue | 7.92 | 2.247 | 9.6 % at 32 |
| 3307 | grey | 988.27 | 2.191 | 2.9 % at 176 |
| 3307 | red | 233.56 | 2.175 | 4.6 % at 176 |
| 3307 | green | 697.57 | 2.196 | 2.5 % at 208 |
| 3307 | blue | 54.17 | 2.166 | 7.0 % at 144 |

Grey fits 2.19 at both 133 and 1000 nits, confirming 2.185. The channels agree within about 0.03, except blue at 1353: it peaks at 8 nits there, where the instrument's noise dominates.

**DBV is a pure gain.** Brightness scales the whole curve without bending it, so one transfer table serves every brightness. The panel's code range is then the only budget the headroom spends: with DBV raised so that the peak is HBM's ~1500 nits, a 133-nit white sits at code (133/1500)^(1/2.19) × 255 ≈ 84 of 255 at 8 bpc, or ≈ 337 of 1023 at 10 bpc. HDR needs the 10 bpc path (and its dither) before it needs anything else.

**Near black (DBV 1353):** codes 1–3 read a flat ~0.013 cd/m², which is the instrument's floor, not the panel. Codes 4–12 read 6–15 % above the 2.185 line.

**Colours:** the primaries match 2026-10-17 to the fourth decimal and barely move with brightness (red x 0.6800 → 0.6792 from DBV 1353 to 3307). White at 1353 reads x 0.3101, y 0.3262 (window) and turns slightly greener at 3307 (y 0.3344), while grey 128 at 3307 stays at y 0.3259. Secondaries, the 50 % grey and every patch's spectrum are in the run, for building the panel's primaries under VSF's observer (Stockman–Sharpe 10°) rather than through 1931 xy.

**Drift:** white at 1353 read 136.02 at the start and 137.31 after 37 minutes (+0.95 %).

## 10 bits (2026-10-22)

The panel keeps 8 bits of a 10 bpc stream (DISPLAY.md). In the mode ferros runs (10 bpc blend + DQE dither on the 8 bpc link), with a correctly configured 10-bit layer, a grey ramp steps 0.4 % per 10-bit code (219.4, 220.5, 221.4 nits at codes 512, 513, 514; 223.1 at 516). The tone curve in 10-bit codes (`display-profile.sh run ramps10`, 193 readings):

| DBV | channel | Y at 1023 | γ (codes 64–960) |
|---|---|---|---|
| 1353 | grey | 136.18 | 2.209 |
| 1353 | red | 33.26 | 2.262 |
| 1353 | green | 95.55 | 2.226 |
| 1353 | blue | 7.96 | 2.265 |
| 3307 | grey | 983.33 | 2.191 |

The grey agrees with the 8-bit run (2.189 / 2.191). The channels' spread is the instrument's noise on dim patches: red's worst step is 16 % at code 64, where red emits 0.08 cd/m².

**Near black, measured where there is light to measure.** The i1 Pro's floor is about 0.01–0.02 cd/m², so at DBV 1353 the 10-bit codes under ~24 read noise. DBV is a pure gain, so the bottom codes were measured at DBV 3307 (white 983 cd/m²) and at HBM (white 1467) and compared with white × (c/1023)^2.19:

| 10-bit code | DBV 3307 | against γ 2.19 | HBM | against γ 2.19 |
|---|---|---|---|---|
| 8 | 0.0298 | +24 % | 0.0371 | +5 % |
| 12 | 0.0618 | +7 % | 0.0945 | +9 % |
| 16 | 0.1017 | −7 % | 0.1765 | +9 % |
| 24 | 0.2701 | +2 % | 0.4236 | +7 % |
| 32 | 0.4843 | −3 % | 0.7425 | 0 % |
| 48 | 1.1917 | −2 % | 1.7493 | −3 % |
| 64 | 2.2764 | 0 % | 3.4281 | +1 % |

A plain power law to at least 10-bit code 8 (1/1250 of white), within the instrument's noise there: no toe, no floor. The present stage's table is one power law over the whole range. Codes 2–6 stay below the instrument even at HBM.

**Decided (owner, 2026-10-22):**
- **The present stage.** 16-bit gamma-2 working values (white = Q14) go through one 1D table, shared by the three channels: square, tanh roll-off into the peak, 1/2.19. That gives 10-bit codes with fraction bits, dithered spatially and temporally (phase buffers flipped at 10 Hz, re-pointed rather than copied) to a 12-bit effective target, then packed BGRA1010102 for the hardware's 10 → 8 dither.
- **White is equal-energy E.** ~~Out-of-gamut colours move along the line to E at constant luminance until the lowest channel reaches 0.~~ Superseded 2026-10-24 (below): each channel clamps on its own, bottoms to 0 and tops to the panel's peak, done by the output tables rather than an instruction. No curve.
- **Headroom.** Max white is one stop under the panel's max (about 750 of about 1500 cd/m²). Below it the headroom grows with the panel's room, up to the working format's 16× (4 stops).
- **Blending** happens in gamma 2.

## Method notes

- The panel runs at 120 Hz; the i1 Pro's integration spans many cycles: white at 1353 read 132.82 (default) vs 132.77 (`-Y R:120`, refresh-locked) vs 132.84 (again); grey 128 30.16 vs 30.23. No beat problem.
- Patches need a static surface: the display server with a one-shot client (`shelltest 01`), then the kernel's `display fill` (gone 2026-11-22: the display server's own patch, op 52 mode 8, raw 10-bit codes with the server running, as tools/akita-profile.sh drives it).
- Repeat at a second brightness (2000 or 3307) before trusting the EOTF across the range: Samsung panels shift gamma with DBV (the AOR tables), and the AOD/LP mapping is a different curve altogether.


## Emission duty: the ~95 % notch is the panel's, not ours (2026-10-23)

**Below DBV ~1400 it drops (2026-11-03).** The owner saw under half the light-time in Android at its auto brightness (DBV 983); a sweep by eye with Android's backlight written directly: DBV 3307, 2000, 1490 about 95 %; 1236 about 85 %; 983 under 50 %. Panel idle (1 Hz auto rate) made no difference. This is the DDIC's low-luminance dimming: below its knee it lengthens the per-frame emission-off window (AMOLED off ratio) instead of lowering the pixel current, which goes non-uniform at low currents. The ~95 % ceiling itself is the pixel circuit: each row is dark while its drive transistor's threshold is compensated and its storage capacitor written, every frame. ferros keeps the panel at DBV 3307 for every step at or below the normal-mode top and dims in the pixel values (owner: "keep them all max"), so the duty stays at 95 % at every brightness.

The owner sees the HK3's emission at roughly 94-97 % duty at every brightness, Android included, never 100 %. Tested live with the owner as the detector (`ferros-bridge display dcs`), each variant sent whole with the level-1 keys: HBM mode at DBV G#FFF (G#53 = G#E0) — identical; normal mode with the dimming bit (G#53 = G#28) — identical; 60 Hz NS op mode (G#F2 01, G#60 18) — the off-window grew, so the notch is per frame; the HBM-style G#BD early-exit and frame-count table in normal mode (`BD 21 00 83 03 01`, the halved counts at G#BD offset 1E) — the panel took it, picture fine, notch unchanged. The driver (panel-google-hk3.c) sends nothing that names AOR, duty or PWM; the DDIC derives the emission timing from its own tables per mode. Conclusion: the gap is the pixel circuit's per-frame off-window (the scan), under the DDIC alone; no host-visible register moves it, and 100 % is not on this panel. Brightness is already set by the present stage (the table, the dither) wherever the panel's own DBV is not needed; the notch is not a dimming mechanism we could take over.


**Measured (owner, 2026-11-08, a BPW34 on line in, tools/lightscope, over a 1 cm white square from tools/dbv-slider): full duty down to DBV 1246; below it the duty degrades.** The same at 120 and 60 Hz and with high brightness mode on or off. By eye on 2026-11-03 (in Android): about 95 % at 1490, about 85 % at 1236, under half at 983, so the knee was known to lie between 1236 and 1490; the photodiode puts it at 1246. ferros still floors DBV at 3307; moving the floor to 1246 gives the darkest settings more codes at the same duty (the owner's call).

## Emission duty, 2026-12-05

The question (owner): the panel turns its emission off twice a frame (the TMD3719's blank sweep, SENSORS.md steps 2 and 3: two dips 4166 µs apart, 0.82 ms wide at half depth, at 3.9 to 4.05 ms and 8.1 ms after VSYNC; about 96 % duty on the BPW34 above).
Can ferros keep it lit, or set the duty itself?
Desk research only: Google's HK3 driver (`panel-google-hk3.c`, cited HK3:line; `panel-gs-hk3.c` the unbound port), its siblings in `google-modules/display/samsung/panel/` and `devices/google/*/display/`, the October oracle (data/oracle/display/husky-hk3) and ferros's own panel code.
Byte notation as DISPLAY-HK3.md: `@RR+oo: RR …` is `B0 00 oo RR` then `RR …`; U and L the level-2 keys `F0 5A 5A` and `F0 A5 A5`; LATCH `F7 0F`.

### 0. What sets the EM duty or the dimming frequency

No command in HK3's driver names EM, AOR, PWM or duty, and none is sent per DBV: across the oracle's brightness states (2, 140 and 1000 nits, HBM on, 3700, off, dimming on and off) Android sends only `51`, `53` and the `hk3_set_panel_feat` block (and the thermal `@67+03` once).
HK3's driver opens only level 2 (`F0`); it never sends the level-3 key `FC 5A 5A` or `F1`, so nothing it does touches a level-3 page.
The EM timing lives in the DDIC's own tables, loaded from its OTP at reset.
Three things in the sources do bear on it.

**The HBM switch in G#BD is a cycle-count switch (inferred, strong).**
`hk3_set_panel_feat` (HK3:675-712) sends `BD 21 X 83 03 Y` with X = 00 / 01 (bit 0 clear in HBM), Y = 01 in HBM and 03 otherwise, then the frame-count table `@BD+1E` (HS) or `@BD+4E` (NS): HBM `00 00 00 01 00 03 00 0B 00 17 00 77`, normal `00 00 00 02 00 06 00 16 00 2E 00 EE`, and the auto-rate targets and steps likewise (1 Hz: G#77 = 119 in HBM, G#EE = 238 normal; HK3:739-829).
In HBM the entries are 120/f − 1 for f = 60, 30, 10, 5, 1 Hz: ticks of 120 Hz.
In normal luminance every entry is doubled, 240/f − 2: ticks of 240 Hz.
NS (60 Hz op mode) counts the same ticks (HBM 118 for 1 Hz, normal 236), so the tick rate follows the luminance mode, not the op mode.
The DDIC's internal tick, the thing it counts while it holds a frame, is therefore 240 Hz in normal luminance and 120 Hz in HBM, and the two dips 4166 µs apart are that 240 Hz.
The reading (Samsung's usual design, not stated in the source): the tick is the EM (AOR) cycle, two per 120 Hz frame in normal luminance and one in HBM.
The sibling s6e3fc3 does the same openly on its PROTO1.1: `s6e3fc3_1_pwm` in HBM, `s6e3fc3_4_pwm` otherwise (`@65+1F2`, `@65+1D2`, `@65+233`, `@65+238`).
Which of X bit 0 and Y selects the cycle count is not known; the driver always changes them together with the halved tables.

**ferros's HBM is half of Android's.**
ferros's `set_panel` (payloads/display/src/main.rs) sends `U 53 E0 51 0F FF L` and TE2, and leaves G#BD in its normal form (IDLE_10 or REFRESH_120, `BD 21 01 83 03 03` and the doubled table); tools/dbv-slider's `h` is `53 E0` alone.
Android's `BR_HBM_on` sends `BD 21 00 83 03 01` and the halved tables before `53 E0`.
So every ferros measurement "with high brightness mode on" (the BPW34 2026-11-08, the blank sweeps of 2026-12-05) was HBM luminance on the normal-mode tick: the two dips per frame are what ferros asked for, not necessarily what the panel does in Android's HBM.
The October test that sent the HBM-style G#BD block in normal mode was judged by eye, which cannot tell 120 Hz from 240 Hz, so it did not decide this.

**The EM registers of the sibling DDICs, never written on HK3.**
s6e3fc3-p10 and lynx's s6e3fc3-l10 write `@66+DF: 66 71` or `66 4C`, "EM off setting", per refresh rate.
comet's ct3c (panel-gs-ct3c.c `ct3c_freq_change_command`) writes "EM Off Change", `@65+1B4` (120 Hz) or `@65+1D4` (60 Hz), sixteen 16-bit values falling from G#990 to G#A4 (the 60 Hz ones about twice as large): a per-brightness-band off length, longest at the bottom, short but not zero at the top; the AOR shape that DISPLAY-CALIB.md measured as the duty falling below DBV 1246.
HK3's driver never writes G#65 or G#66; whether the HK3 DDIC has the same block at the same offsets is unknown until it is read (experiment 0).
One more candidate in HK3 itself: "Delete Toggle", `@94+58: 94 0B F0 0B F0` for panels before EVT1.1 only (HK3:1627-1629); the Pixel 7 Pro's s6e3hc4 sends `94 0C 60 0C 60` under the same name.
G#BF0 = 3056 is past HK3's last line (vtotal 3030 = G#BD6) and G#C60 = 3168 past s6e3hc4's, so the two words read as a start and end line placed off the frame: a mid-frame toggle switched off by moving it out of the scan.
What the toggle toggles is not stated; production panels (EVT1.1 and later) get no write, so their OTP value is either already deleted or a toggle Google wanted.

### 1. Is 100 % there?

Nothing in the driver or its siblings shows a 100 % duty or a "no dimming" state.
`53` bit G#08 ("dimming") is Samsung's smooth DBV transition, not PWM (tested 2026-10-23: no change); ACL (`55`) limits current, IRC (`@92+200`, `@68+2F3`) compensates the panel's IR drop, ZA attenuates zones, OPEC saves power on still images: none is EM.
HBM is the closest Google ships: one cycle a frame instead of two (the tick above), still with its off slice; ct3c's table keeps a non-zero off length in its brightest band.
The AoC's DisplayInfo message carries a "PWM mode" field, −1 on husky (SENSORS.md), so Google's sensor stack knows panels with PWM modes; husky's driver has none to report.
So the measured 96 % is not a dimming setting left on; at most the second cycle is.

### 2. What the off slice is for

In the HK3's LTPO pixel (a 7T1C-class Samsung circuit, by type, not from a schematic) each row's EM line opens the path from the drive transistor to the OLED.
Once a frame, as the scan reaches the row, EM must be off while the gate and anode are reset, the drive transistor's threshold is sampled (diode-connected) and the data is written; with EM on the OLED would conduct an uncompensated current during programming and the threshold sample would be wrong.
That slice is structural: removing it breaks the scan and the compensation, not just the dimming, and its timing is the gate driver's (the "LTPS" block, G#CB in the siblings; HK3 writes only `@CB+23F` and `@CB+245` for its E7 material).
Its necessary length is a few to some tens of line times (2.75 µs a line at 120 Hz), well under the 0.82 ms the sensor sees; the sensor's dip is wide because the off band moves down the panel row by row thru the sensor's field (SENSORS.md step 3).
The second cycle in each frame programs nothing: rows are written once a frame.
It is the AOR's second pulse (flicker at 240 Hz rather than 120 for the same off ratio) and, in an LTPO panel holding a frame at 10 or 1 Hz, the cycle that keeps the drive transistors' bias refreshed between writes; that the auto rate counts in these ticks fits.
So the second cycle is removable in principle (HBM does without it), at the risk of 120 Hz flicker at low DBV and of luminance drift or steps while the panel idles at low rates; the first is not removable.
Which dip is which (inferred): the sensor sits at the top of the panel, which the scan reaches just after VSYNC, so the dip at 8.1 ms, whose tail runs past the edge, is the programming slice and the one at 4 ms the inserted cycle.

### 3. The experiment (as planned; run below)

All through the display server's ops (tools/akita-profile.sh's way): op 9 a raw DCS write (each packet its own op, the unlock sent as a packet), op 10 a read (it brackets with U and L), op 7 120 manual 120 Hz, op 8 the idle scripts, op 52 mode 8 the white patch.
Measure with the 2026-12-05 setup: the patch at raw 10-bit 1020 over the whole panel, brightness preference 62 with white absolute (so paper's ambient loop does not re-send `53` and `51`), the `tmd3719-sweep` feature's coarse sweep (0.3 ms windows, 0 to 8072 µs; it runs at the sensors process's start, so set the panel first), and the BPW34 with tools/lightscope for the duty and the fundamental (240 or 120 Hz).
Record per run: the dips per 8333 µs, each dip's bottom and width, the plateau count (a light change).
Run at manual 120 Hz (op 7 120) so every frame is a full frame and the sensor integrates 120 times a second; the baseline sweep first.

Experiment 0, reads only (changes nothing).
For each: op 9 `F0 5A 5A`, op 9 `B0 hh ll RR`, op 10 `RR n`, twice, keeping the second (akita's DDIC answered a read with the previous one's result).
`BD` at G#01, 4 bytes (expect `81 83 03 03` or `01 83 03 03`); `BD` at G#1E, 12; `94` at G#58, 4 (the toggle: a pair at or past G#BD6 is deleted, a pair inside the frame is a live toggle); `65` at G#1B4 and G#1D4, 15 at a time to 32 (a falling sixteen-entry table like ct3c's would be the AOR table); `66` at G#DF, 1; `CB` at G#23F and G#245, 1.
Then op 9 `F0 A5 A5`.

Experiment 1, Android's HBM block (the tick at 120 Hz).
Op 9 each, in order: `F0 5A 5A`; `BD 21 00 83 03 01`; `B0 00 10 BD`; `BD 22`; `B0 00 82 BD`; `BD 22 22 22 22`; `B0 00 1E BD`; `BD 00 00 00 01 00 03 00 0B 00 17 00 77`; `BD 21`; `60 00`; `F7 0F`; `53 E0`; `51 0F FF`; `F0 A5 A5`.
(HK3's `hk3_set_panel_feat` with HBM, early exit and manual 120 Hz, HS, as the oracle's `BR_HBM_on` sends it, `53` after the block.)
Expected if section 0 holds: one dip a frame, the fundamental at 120 Hz, the duty about 98 % if each cycle keeps its off length (or 96 % in one wider dip if the DDIC keeps the off ratio).
Either way the light sensor gets one dark slot a VSYNC, which suits its one integration per VSYNC.
Then 1b, the same block with `53 20` and `51 0C EB` (DBV 3307): whether one cycle holds outside HBM, and whether the light changes (the normal-mode tables may assume two cycles); watch for flicker.

Experiment 2, the toggle (only if experiment 0 reads a pair inside the frame).
Op 9: `F0 5A 5A`; `B0 00 58 94`; `94 0B F0 0B F0` (Google's own bytes for this panel); `F7 0F`; `F0 A5 A5`.
Sweep: if the 4 ms dip goes, the toggle was the inserted cycle.
Restore by writing the read-back bytes the same way.

Experiment 3, G#65 (only if experiment 0 finds an AOR-shaped table): shortening its top band is the direct duty control; the sequence to be written once the table is read, and brought to the owner first.

Restore, any experiment: op 7 120 then op 8 10 (ferros's REFRESH_120 and IDLE_10 send the normal G#BD block back), and a brightness preference change (re-sends `53`, `51` and TE2).
Fully: the screen off and on with the power key; the kernel's panel switch pulses the reset, the DDIC reloads its OTP, and the display's `panel_on` sends its init (payloads/display/src/modeset.rs).
Every write here is to volatile level-2 registers; none is an MTP or flash write, and level 3 is never opened.
If experiment 1 gives one cycle, the follow-up for ferros is to send the whole HBM block in `set_panel` (as Android does) whenever it sets `53 E0` (and the normal block when it clears it); 1b says whether normal luminance can have one cycle too.

### 4. Run on the Pro (owner's go, 2026-12-05)

The door was there: the display server's op 9 (a raw DCS write) and op 10 (a read, bracketed by U and L) thru capture.bin, with `B0` offsets sent as their own op 9 packets; no kernel change and no reload.
The instrument: the `tmd3719-sweep` feature, widened for this run to the whole frame (0.1 ms window, 128 steps of 65 µs from the VSYNC edge, 0 to 8268 µs) with its gain code picked from the brightness preference (7 at the peak, one more per halving of the native white).
The sweeps, the reads and a summary line each are in /mnt/Harbor/Android/husky/cal-2026-12-05/duty-sweeps/ (steps 00 to 19, in the order run).
"Duty" below is the sensor's view: the area of the dips against the plateau, a frame; it reads lower than the BPW34's 96 % (the window's own 0.1 ms and the band of rows the sensor sees), so compare the states with each other, not with the photodiode.

**The reads (experiment 0).**
`@94+58` reads `0B F0 0B F0`: Google's "Delete Toggle" is already in this panel's OTP, so experiment 2 had nothing to delete and was not run.
G#65 reads zero at G#1B4 to G#1FF and G#233 (no ct3c-style table there).
G#66 holds, from G#0E, twelve big-endian DBV breakpoints: 196, 298, 408, 559, 766, 1050, 1213, 2181, 2989, 3306, 3308, 4095, and the same twelve again from G#24; 196 is the normal minimum, 3307/3308 the HBM edge, 766 the AOD low bin, and 1213 the duty knee measured on 2026-11-08 (1219 to 1246).
So G#66 is the DDIC's brightness-band table (inferred: the bands the AOR follows); its values after G#3C (16-bit words near G#1C00 to G#2500, then 14-step byte ramps) are not decoded, and nothing was written there.
`66@DF` reads G#4C, the same byte as s6e3fc3's "EM off setting", but here it is one step of a ramp (G#D0 onward climbs by 14), so it is not that setting.
G#55 (ACL) reads 0.

**The selector is G#BD's second byte, bit 0.**
Bisected on the panel at DBV 4095, manual 120 Hz, everything else as REFRESH_120 left it, one write and a latch (`F7 0F`) at a time:
- `BD 21 01 83 03 03` (ferros's, Google's normal mode): two dark slots a frame, 4166 µs apart (steps 10 to 15).
- `BD 21 01 83 03 01` (only Y to the HBM value): still two (step 15).
- `BD 21 00 83 03 03` (only X bit 0 cleared): one slot a frame (step 16).
- The frame-count table alone (`@BD+1E`), early exit off (X = 81 and E = 00), the fixed TE (`B9 51`): no change (steps 11, 12, 14).
So X bit 0 set means two emission cycles a 120 Hz frame and clear means one; Y and the halved tables are the auto rate's counts, which follow it (section 0's reading of the tables held, its guess at Y did not).
Android clears the bit with HBM; ferros's `53 E0` never did.

**Each state (white, the whole panel; depth as the dip's floor over the plateau, the black floor 2 to 3 counts).**
- ferros as it runs (auto rate with a 10 Hz floor, early exit, TE2 changeable), steps 00 to 03:
  DBV 1577 (brightness 200): dips at 3.9 and 8.2 ms to 61 % and 45 % with a shoulder after each, and the light 16 % lower from 5.6 to 7.7 ms, about 88 % (gain code 10 put the plateau at 127 of the window's 148, near its analog limit, so this one is to be repeated at a lower code);
  DBV 2609 (138): two dips at 3.9 and 8.1 ms, each to 35 %, 0.72 ms below half depth, a shoulder on the way up, 88.8 %;
  DBV 3294 (115): the same shape, to 30 to 37 %, 87.0 %;
  HBM as ferros sends it (62, DBV 4095): the same, to 30 %, 0.72 ms below half depth, 87.4 %.
- Manual 120 Hz, two cycles (step 05): the dips move to 0.33 and 4.49 ms and go dark, to 1 % of the plateau (4 counts against the floor's 3), 0.52 ms below half depth, 86.2 %.
- Android's HBM block, X bit 0 clear (steps 06 to 08): at DBV 4095 one dip at 0.39 ms to 3 %, 0.52 ms below half depth, the mid-frame slot gone, 92.9 %; at DBV 3307 in normal mode the same (one dip to 2 %, 92.9 %) at the same plateau as two cycles at DBV 3294 (47 against 46 counts: no change of light); at DBV 1577 one dip to 41 % and the light 14 % lower in the frame's second half, 89.0 % (the same caution on the gain).
- The shape of a dark slot (step 05, the second slot; each point a 0.1 ms window): 66, 57, 42, 21, 9 counts from 4101 to 4362 µs; 6, 4, 4, 6 to 4622 µs; then 14, 32, 51, 64 to 4817 µs.
  The fall and the rise are alike, about 0.2 ms each as the window sees them, so about 0.1 ms of the panel's own beyond the window's 0.1 ms; the flat dark part about 0.2 ms, the slot about 0.45 ms in all.
  The owner's capacitive tail is in that 0.1 ms each side; it is symmetric, so the turn-on is as slow as the turn-off.

**Why ferros's own state looked shallow.**
The dips in ferros's running state (and in SENSORS.md steps 2 and 3) are not partly dark: the TMD3719 integrates once per TE2 edge, and with TE2 changeable the edge follows the panel's own frame starts under the auto rate and early exit, so its phase against the emission cycle wanders and the 16 summed integrations smear each slot to a third of the plateau and 0.72 ms.
With TE2 fixed (option G#51) the same auto rate gives dark slots (step 18: 5 to 7 %, at 0.33 and 4.49 ms); with ferros's changeable TE2 put back, the shallow pair at 3.9 and 8.2 ms returned (step 19, matching step 03).
ferros's IDLE_10 script sets TE2 fixed as Google does (`hk3_get_te2_option`: fixed whenever early exit is on and the auto floor is under 30 Hz), but `te2()` in payloads/display/src/main.rs writes changeable (`B9 04` at G#01) after every brightness change and display on, so in practice ferros runs changeable.
Section 2's inference (the band of rows passing thru the sensor's view) does not explain the shallow dips; the phase does.

**Restore.**
A screen off and on (power key) does not restore the latched state: the panel only sleeps (power mode G#08 to G#9D), the shadow registers read back the OTP's defaults (`BD 21 01 83 03 03 03`, `@BD+1E` `… 00 16 00 16 00 16`, `@BD+10` G#24, B9 zeros), but the panel kept the last latched behaviour: one cycle after the HBM block (step 09), two after the normal block (step 13).
Restored instead with ferros's own scripts (op 7 120, op 8 10, the fixed TE, ferros's `te2()` bytes, `53 E0`): step 19 matches step 03.
Then the patch released, white paper and brightness 62, and the sensors capsule stored before the run put back (`store get` compared alike) and the process restarted.
Nothing misbehaved: no flicker or brightness change was reported by the sensor, every packet was acknowledged, no reload and no restart of anything but the sensors process.

**For the owner to decide.**
- One cycle a frame: send `BD 21 00 83 03 03` (or the full HBM-style block) wherever ferros sends the G#BD block (REFRESH_120, the IDLE scripts, the power-on features), in HBM and in normal mode alike; it removes the mid-frame slot at no measured change of light at DBV 3307 and 4095. Not yet measured: flicker at the floor and while the panel idles at 10 Hz, and the floor's own odd shape.
- TE2 fixed in ferros's idle mode (as Google): `te2()` to write G#51 when early exit is on, which makes the light sensor's slot dark and fixed at 0.33 ms (one cycle) instead of smeared; the sensors process's production window (3852 µs) would move with it.
- Neither gives 100 %: the programming slot, about 0.45 ms a frame at the sensor, stays.

### 5. TE2: what Google sends, what ferros sends, a proposal (desk, 2026-12-05)

**Google's bytes** (`hk3_update_te2_internal`, HK3:429-490), one form for every brightness:
U · `B0 00 42 F2` · `F2 0D` · `B0 00 01 B9` · `B9 opt` · then for opt = G#51 (fixed) `B0 00 22 B9` · `B9 0r rr 0f ff 0r rr 0f ff`, for opt = G#04 (changeable) `B0 00 1E B9` · `B9 0r rr 0f ff` · L.
No latch (`F7 0F`) of its own; inside `hk3_set_panel_feat` (an op-mode change) the block's own latch follows.
The edges are the mode's `te2_timing`: rising G#10 and falling G#30 in every HS mode (60 and 120 Hz) and both AOD bins, falling G#25 in NS (60 Hz op mode); nothing changes with the DBV or the brightness band (the oracle's 2, 140, 1000 nits, HBM, 3700 and dimming states all send `B9 00 10 00 30 00 10 00 30`), and `te2_timing` in sysfs is the only other writer.
The option (`hk3_get_te2_option`, HK3:414-427): fixed in AOD, and whenever early exit is on with an auto-rate floor under 30 Hz; changeable otherwise (manual rates, the 30 Hz floor, `force_changeable_te2`).
The oracle agrees: fixed (8 bytes at G#22) in W120_idle, IDLE_MIN10, the brightness and dimming states, AOD and ON; changeable (4 bytes at G#1E) in W60_noidle, F60_noidle, OPHZ120_HS and IDLE_MIN30; OPHZ60_NS sends `B9 00 10 00 25 00 10 00 25`.
Read as lines (2.75 µs at 120 Hz), TE2 rises 16 lines and falls 48 lines into the panel's frame, about 44 and 132 µs.
**The AoC's side** (SENSORS.md, husky_dvt.reg): `te2_alignment=1` (the rising edge), `sync_delay_ns=338136` for HS and `sync_delay_2_ns=828143` for NS: the light sensor's integration starts 338 µs after TE2's rise at 120 Hz.
Measured on 2026-12-05 with TE2 fixed (steps 18 and 21), the programming slot is dark from about 260 to 490 µs after the rise: Google's 338 µs lands in it.
So Google aligns by keeping TE2 fixed (tied to the panel's own 120 Hz cycle, not to the frames DECON sends) and starting the integration a fixed 338 µs after it; the AoC moves that delay by its own rules (its "Sync delay shouldn't be less than 0 after adjustment"), not the panel.
**ferros's `te2()`** (payloads/display/src/main.rs, read, not changed): U · `B0 00 42 F2` · `F2 0D` · `B0 00 01 B9` · `B9 04` · `B0 00 1E B9` · `B9 00 10 00 30` · L, after every brightness change and display on; changeable always, the HS edges always.
Its IDLE scripts set TE2 fixed as Google does, and the next `te2()` undoes it, so ferros runs its 10 Hz floor with early exit and a changeable TE2, a pairing Google never sends; that is why the slots wandered (section 4).

**Proposed `te2()`** (for the display agent; one form, the option and edges by state):
- Early exit on with a floor under 30 Hz (ferros's IDLE_10 and IDLE_1), or AOD: U · `B0 00 42 F2` · `F2 0D` · `B0 00 01 B9` · `B9 51` · `B0 00 22 B9` · `B9 00 10 00 30 00 10 00 30` · L (NS: `00 10 00 25` twice).
- Manual rates and the 30 Hz floor: Google's changeable form, as today.
- Sent where `te2()` is sent now, and never after an IDLE script with the other option.
With it the slot sits at a fixed delay from TE2's rise in every state measured (0.26 to 0.49 ms at DBV 1577, 3307 and 4095, one cycle or two).
**The sensor's sync delay** should then be a fixed value, not 0: 0 lands on TE2's rise, 0.26 ms before the slot.
At 120 Hz: SYNC_DELAY 96 to 124 cycles (260 to 336 µs, Google's 124 at the late end), with the window inside the dark part, ASTEP up to about 70 (0.19 ms); at NS, Google's 828 µs (305 cycles), to be swept before it is used.
tmd3719.rs `START` (1420 cycles, 3852 µs) was fitted to the wandering phase and is wrong once TE2 is fixed; the two move together.

### 6. The floor again, at a lower gain (2026-12-05)

The sweep now measures its gain first (a probe at 2 ms, one code up while the plateau would stay at or under 96).
At DBV 1577 (brightness 200, normal mode, ferros's two cycles) it chose code 9: plateau 72 to 73, flat across the frame.
The dimmer mid-frame stretch of steps 00 and 08 is gone: it was code 10 near the window's analog limit (127 of 148), not the panel.
TE2 changeable (step 20): the same wandering pair as at every brightness, at 4.1 and 8.1 ms, to 56 %.
TE2 fixed (step 21): two slots at 0.26 to 0.62 ms and 4.43 to 4.69 ms, flat bottoms of 29 to 30 counts, 0.52 ms below half depth, fall and rise alike as at HBM.
Black at the same place (step 22) read 27 at code 9 in the probe (58 at code 10 across the frame: the room was lit), so the slot's 29 to 30 is the room plus at most about 3 counts of panel, 4 % of the lit level: the dark slot survives at the floor.
This is not the November duty drop: DBV 1577 is above the knee (1213 in G#66's band table, 1219 to 1246 by photodiode), and ferros never sets the panel below about 1549; the drop itself (below the knee) was not swept.

### 7. The second slice, for the display's init (for the display agent, after its step 6)

- **The command:** G#BD's second byte with bit 0 clear, on the level-2 page (U `F0 5A 5A` before, L `F0 A5 A5` after, a latch `F7 0F` before L).
  Measured alone, `BD 21 00 83 03 03` gives one cycle; the combination measured in normal mode and at HBM (steps 06 and 07) is Google's HBM set, which is the one to ship:
  `BD 21 00 83 03 01` (early exit on) or `BD 21 80 83 03 01` (off) · `@BD+10: BD 22` (or `00`) · `@BD+82: BD 22 22 22 22` (or `00 ×4`) · `@BD+1E: BD 00 00 00 01 00 03 00 0B 00 17 00 77` (HS; NS `@BD+4E: BD 00 00 00 02 00 04 00 0A 00 16 00 76`), and in the auto-rate scripts the HBM targets and steps (HK3:739-829: 10 Hz target `@BD+12: BD 00 00 0B`, step `@BD+9E: BD 00 01 00 03 00 0B`, and the rest by HK3's HBM branches).
  The tables come with the bit because the auto rate counts emission cycles: with one cycle a frame the normal tables would double every hold (a 10 Hz floor would come out at 5 Hz).
- **Where:** in every script that writes `BD 21 X 83 03 Y`: POWER_ON_FEATURES, REFRESH_120 and REFRESH_60, IDLE_30, IDLE_10, IDLE_1 and IDLE_EXIT (crates/dsi/src/hk3.rs), so no latch ever carries the two-cycle value back.
- **After a modeset:** with the feature block (DISPLAY-MODESET.md step 7, the panel's `hk3_set_panel_feat` enforce) and before the first frame; the resolution change itself (`C3`, `F2`) does not touch it.
- **A screen off and on:** the panel only sleeps; the latched behaviour survives it (step 09: one cycle kept after a power-key off and on), while the readable registers return to the OTP's defaults (X = 01, `@BD+10` G#24, a different `@BD+1E`).
  So after a screen on, any latch (`F7 0F`, in any script) is a risk: it may commit the OTP defaults with it (inferred, not measured).
  Send the whole one-cycle block before the first latch after a display on, and after a reset (the power-on path's POWER_ON_FEATURES) always.
- **Not measured yet:** flicker by eye at the floor and while the panel holds at 10 or 1 Hz in one-cycle mode; NS (60 Hz op mode).
- **Built (2026-12-05, the display):** every G#BD block in crates/dsi hk3.rs is Google's HBM form (X bit 0 clear, Y 01, the `@BD+1E` table, the auto rate's targets and steps in 120 Hz ticks), so every latch carries one cycle, the power-on's features and a screen on's IDLE_10 among them; `te2()` chose fixed (G#51, both edge pairs) when the floor was 10 or 1 Hz and changeable otherwise (since the same evening fixed in every state, section 8's measurement: a deliberate departure from Google's rule, whose sensor window never used the slot) (`PANEL_FLOOR`, set by the rate and idle scripts; op 7 and op 8 send it after their scripts). Read back on the Pro after the store: `BD` from G#00 `A3 00 83 03` (X G#00), `B9` `51 51` (TE and TE2 fixed). The blank sweep with it is the sensors side's to run.

### 8. The slot against TE2 at each rate (2026-12-05, after the display's one-cycle and TE2-by-state build)

The question (coordinator): the sensors process's dark window (149 µs from 366 µs after TE2's rise) still caught lit integrations now and then under a full white panel; every earlier sweep ran on a static patch with the panel idling, so does the slot sit elsewhere at an active rate, and which TE2 setting holds it still?
Run on the Pro as before: reads first, the display's own ops (op 8 10, op 7 60, op 7 120) and TE2 written by op 9 in its two forms (fixed: `B0 00 01 B9` `B9 51` `B0 00 22 B9` `B9 00 10 00 30 00 10 00 30`; changeable: `B9 04` at G#01 and `B9 00 10 00 30` at G#1E, each with `B0 00 42 F2` `F2 0D` and the keys), white absolute at brightness 62 (HBM), the whole-panel white patch.
The sweep (the sensors source as committed, its feature build) widened to 256 steps, 0 to 16578 µs after the rise, so a 60 Hz TE2 period fits; the reference is the sweep's own reading at 2000 µs (the lit window's place), 73 to 76 counts in every state.
Only the first TE2 period is one frame's: past it (beyond 8333 µs when TE2 runs at 120 Hz) the chip's window lands after the next edge, so those rows are not read here.
Start and end below are the delays whose 0.1 ms window reads under 15 % of the 2 ms reading (the window then lies wholly in the dark), and the depth that slot's lowest reading (the room under the glass is about 3).
The files are steps 30 to 35 in /mnt/Harbor/Android/husky/cal-2026-12-05/duty-sweeps/.

| State | TE2 | TE2 edges a second | Dark slot (window starts) | Depth | Other slot in the period |
|---|---|---|---|---|---|
| Idle floor as the deck rests (op 8 10: auto rate, 10 Hz floor, early exit) | fixed | 120 | 260 to 555 µs | 5 % | 4362 to 4722 µs, 7 % |
| the same | changeable | about 85, wandering (from the read rate) | none: 3776 to 4396 µs at 42 to 46 %, 8007 to 8433 µs at 25 % | 25 % at best | |
| Manual 60 Hz (op 7 60) | changeable | 60 | 7942 to 8238 µs | 7 % | 16211 to 16506 µs, 6 % |
| the same | fixed | 120 | 260 to 555 µs | 5 % | none |
| Manual 120 Hz (op 7 120) | changeable | 120 | 260 to 555 µs | 7 % | none |
| the same | fixed | 120 | 260 to 555 µs | 5 % | none |

**TE2 fixed holds the slot at one place in every state: 260 to 555 µs after the rise, dark to 5 %.**
The sensors' dark window (366 to 515 µs) sits inside it at all three rates; the lit window at 2000 µs is clear of every slot.
TE2 changeable does not: at manual 120 Hz it agrees with fixed (the frames are regular), at manual 60 Hz TE2 runs at 60 Hz and the slot moves to 7.9 to 8.2 ms after its rise (the window at 366 µs then reads the panel lit), and at the idle floor the edges follow the panel's own frame starts and the slot smears to a quarter to a half of the plateau.
So the lit integrations in the dark window are the changeable states: the display's `te2()` writes changeable whenever the floor is not 10 or 1 Hz (Google's rule), which includes the active 60 Hz rate and the moments the idle floor is left.
**Proposal (for the display agent):** TE2 fixed in every state ferros uses (60 Hz, 120 Hz, the idle floors), departing from Google's rule here on the measurement; then the sensors process keeps one delay for every rate and nothing needs to publish the rate.
Google's changeable states served its own AoC's delays per mode; ferros's sensor wants the slot still.
If changeable is kept anywhere, the slot's place by rate is: 120 Hz 260 to 555 µs; 60 Hz 7942 to 8238 µs after a 60 Hz TE2 rise; the idle floor none usable.

**Two more things the run showed.**
- The idle floor runs two emission cycles a frame even with the display's one-cycle block latched (`BD` reads `A3 00 83 03 01`): the second slot at 4362 to 4722 µs is there in auto-rate mode, while manual 60 and 120 Hz show one.
  So X bit 0 clear gives one cycle in manual mode only; the auto rate keeps its 240 Hz cycle (section 4's bisection was all at manual 120 Hz).
  For the sensor this is harmless (one integration per edge, at 366 µs); for the owner's "consistently lit" it means the resting deck still has two slots a frame.
- Manual 60 Hz (REFRESH_60, HS) scans at 120 Hz: one slot every 8333 µs, as at 120 Hz.

Restored after: op 7 120 and op 8 10 (the display's own TE2, read back `B9 51 51`, `BD A3 00 83`), the patch released, white paper at 62, the sensors capsule that was stored before the run put back (compared alike) and the process restarted.
Nothing misbehaved; no display code was changed or stored.

## The ODT: VSF RGB → the panel (2026-10-24)

Until today the present stage had no gamut matrix: VSF RGB went straight to the panel's primaries, with only per-channel gains putting the white at E. Greys were right (the gains are the white), colour was close but off on the red-green axis (greens leaned yellow, reds orange); blue was already right.

**The matrix** (`tools/panel-white`, the DBV 3307 spectra integrated against VSF RGB's own colour-matching functions — Stockman & Sharpe 10° through vsf's LMS2VSF_RGB, no other space in between): rows panel R, G, B; columns VSF R, G, B; absolute (E in is E on the glass), so its row sums are E's gains.

```
+1.3596  −0.3725  +0.0129   sum 1.0000
−0.0984  +0.8640  −0.0261   sum 0.7394
+0.0018  −0.0011  +0.8165   sum 0.8172
```

Over the gains it is identity on blue and a 2×2 on red-green (panel red takes −37 % of VSF green, panel green −13 % of VSF red): that block is the whole colour correction. Every sRGB colour lands inside the panel (smallest channel 0.007, none over 1), so only colour beyond sRGB is ever out of gamut. Model tier, from one unit.

**Decided (owner, 2026-10-24):**
- Out of gamut: each channel on its own, bottoms to 0, tops to the panel's peak. No line to E (the earlier rule), no division.
- One path for every pixel, branchless: no grey test, no scalar fallback. The matrix is written as gains + K, `p = g∘l + K_R·(l_R − l_G) + K_B·(l_B − l_G)` with K = ODT − diag(g) (rows sum to zero), so a grey's differences are exactly 0 and greys come out as g∘l with no special case.
- f16 for the per-pixel maths (8 lanes), the panel's 1/2.19 from the f16's own bits: the exponent picks the code at its octave's foot, the top six mantissa bits a nudge across the octave (interpolated on the low four). The clamp is the tables: a negative light's sign bit indexes past the 32-entry exponent table, which TBL answers with 0; exponents past the peak saturate the dither.

**The pipe** (payloads/display/src/neon.rs `Odt`), per 16 pixels:
1. light: the 8-bit canvas as u = c²/65536 (an exact u8 multiply and one fixed-point convert) into a degree-4 polynomial fitted to tanh²(k·v) at each brightness; an app's 16-bit working values (to 16× white) as tanh(k·v) in f32 by Lambert's continued fraction to 7th order, squared, narrowed to f16;
2. the ODT as gains + K (f16, 11 instructions per 8 pixels);
3. the output code from the f16's bits (TBL, one widening multiply, a rounding narrow);
4. the dither (saturating add, saturating narrowing shift) and the pack: the 10-10-10-2 word's four bytes as four planes, one `st4`.

Checked against f64 on the phone: canvas greys within 6 Q4 (a tenth of an 8-bit step), canvas colour within 21 Q4 (only channels the matrix cancels to near zero, a negligible amount of light next to the pixel's others); the app path within 1 8-bit code (truncation).

**Measured on husky with the PMU** (kernel/src/pmu.rs, opened to EL0 the same day): canvas 86 cycles and 199 instructions per 16 pixels on the X3 (1.9 ns a pixel at 2.85 GHz), 126 cycles on an A715 (7.4 ns at its 1.07 GHz); the app path 157 cycles on the X3. A full-frame publish, split in bands weighted by those rates (X3 57 %, each A715 14 %): 5.2 ms (the grey-table path alone was 9 ms for a mostly black map, which it skipped). Along the way: the built-in target's strict-align had LLVM turn every NEON load and store into scalar pieces through the stack; processes now build with `cargo el0` (.cargo/config.toml), without it.

Timed and set aside: the scalar f32 ODT (9 ns a pixel on the X3), the scalar integer one (Q30 light, Q28 matrix, `clz` output; 9–10 ns, and within 1 Q4 of f32 only with Q28 — Q16 lost up to 5 codes where channels cancel), plain f16 (fast but up to 18 codes off before gains + K).
