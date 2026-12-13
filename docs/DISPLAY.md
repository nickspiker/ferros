# Pixel 8 Display — bring-up notes — Zil (0)

## Goal

Boot-time breadcrumbs on the physical screen — so a hang during a risky MMIO experiment (e.g. the UFS vendor region, [UFS.md]) leaves visible evidence instead of a silent freeze. Longer term: a real console/compositor for the phone OS.

## The panel

- husky (Pixel 8 Pro): **Samsung S6E3HC3** (DT `zuma-shusky-display.dtsi`: `samsung,s6e3hc3` / `-c10` by revision), **1344x2992**, **command mode**, **DSC** (Display Stream Compression). (The google-shoreline 1080x2400 noted here first is the Pixel 8 / shiba panel, from the original purchase note.) Command mode = the panel has its own GRAM and self-refreshes; DECON only pushes a frame when triggered. This is NOT a video-mode linear framebuffer that scans out continuously.
- Zuma DPU driver = **cal_9865** in the google display module (cloned to `/mnt/Harbor/ferros-ref/display-gs`, branch android-gs-shusky-5.15-android15-qpr1). Register maps: `samsung/cal_9865/regs-decon.h`, `regs-dpp.h`; sequences: `decon_reg.c`, `dpp_reg.c`, `dsim_reg.c`.

## Block addresses (zuma-drm-dpu.dtsi)

```
DECON0 MAIN    G#1947_0000 (0x6000)
DPP0 DMA (L0)  G#1990_0000 — RDMA_BASEADDR_P0 @ +G#40 = the FB pointer
DPP L7..       G#19D0_0000
DSIM0          G#1944_0000 (DSI) + G#1946_0000 (DPHY)
Display SYSMMU G#1984_0000 — write-protected by S2MPU (locks CPU on WRITE; reads TBD)
```

## What ABL leaves (measured 2026-08-16, `payloads/dispprobe`, READ ONLY)

```
DECON_VERSION      = 07060000   DECON v7.6, accessible
GLOBAL_CON         = 00000133   DECON_EN=1 RUN=1 IDLE=1 CMD_MODE=1
FRAME_COUNT        = 3 (static) sent the splash (3 frames), now idle/holding
DPP0_RDMA_BASE_P0  = FAC00000   framebuffer base DECON DMAs from
```

**This is the good news:** ABL leaves DECON *fully configured* — enabled, command mode, holding the splash, DMA pointed at a real surface. We do NOT need to bring up DECON/DSIM/DSC/panel from scratch. Breadcrumbs reduce to: **write new pixels into the FB, then re-trigger one DECON frame** (a small `decon_reg_start` / shadow-update + trigger sequence from `cal_9865/decon_reg.c`).

## `G#FAC0_0000` is an IOVA behind the DPU SYSMMU (confirmed via DT)

DECON0 in the DT has `iommus = <&sysmmu_dpuf0>, <&sysmmu_dpuf1>`, and there is NO reserved-memory carveout at `G#FAC0_0000` (the only 0xF-range rmem is `G#FD80_0000`). So `G#FAC0_0000` is a **DPU-SYSMMU IOVA**, not a CPU-physical address. DPU SYSMMU bases (zuma-sysmmu.dtsi):

```
sysmmu_dpuf0  G#1984_0000   (the "write locks the CPU" one from the boot notes)
sysmmu_dpuf1  G#19C4_0000
```

## The plan — same pattern as the USB SYSMMU bypass we already ship

We don't fight the IOVA translation; we replace the surface. Exactly what `kernel_main` already does for DWC3 (disable S2MPU → disable SYSMMU → DMA physical addresses):

1. **Disable the DPU S2MPU.** The DPU SYSMMU at `G#1984_0000` currently "locks the CPU on write" because a DPU-block S2MPU protects it. Find that S2MPU (an `s2mpu_*dpu*` in zuma-sysmmu/s2mpu DTS) and disable it (write 0 to CTRL0 — the proven sequence). Then the SYSMMU CTRL becomes writable.
2. **Disable/bypass the DPU SYSMMU** (`G#1984_0000` + `G#19C4_0000`): Samsung SysMMU v9 `MMU_CTRL` (offset 0) bit0=0 → translation off (same as the USB SysMMU bypass at `G#1104_0000`).
3. **Point DECON at our own buffer.** Allocate a physical pixel buffer in kernel DRAM (known physical address), write `DPP0 RDMA_BASEADDR_P0` (`G#1990_0040`) to it. With the SYSMMU bypassed, DECON DMAs that physical address directly.
4. **Write pixels** (reuse `ferros_hal::console` 8x16 font for text), then **re-trigger one DECON frame** (`decon_reg.c` shadow-update + `GLOBAL_CON` trigger) → DSC-compressed frame → panel GRAM → latched. One trigger per screen change (command mode).

## The catch: chicken-and-egg + freeze risk — safety net now DONE

Every step above is a NEW MMIO write on this device, and there's no screen yet to show a breadcrumb if one hangs. **The recoverable cluster watchdog (b602854) is now live and proven**: a hang auto-resets in ~87s and the phone re-enumerates on its own (verified with `payloads/hangtest`). So the display bring-up is no longer freeze-on-mistake — a bad DPU S2MPU / SYSMMU / DECON write that hangs recovers automatically. That was the one blocking piece of safety infrastructure; the SYSMMU-bypass steps above can now be attempted one at a time.

## Effort estimate

Feasible and the path is known, but it's a **multi-step bring-up** (~a few focused hardware sessions), not a one-shot: DPU S2MPU discovery + disable, SYSMMU bypass, DECON RDMA re-point, pixel write, frame re-trigger — each an iteration. ABL having left DECON configured (command mode, holding a frame) removes the hardest part (no DSIM/DSC/panel bring-up from scratch).

## Adopted after a live handoff (2026-10-13) — ferros draws on the panel

The cold-boot plan above is superseded on husky by adoption: hand off from a *running* Android (`tools/husky-hotload.sh --live`: screen on, DECON hibernation off via `/sys/devices/platform/19470000.drmdecon/hibernation`), so DECON0, DSIM, DSC and the panel are all still configured, then `ferros-bridge display "text"` (`kernel/src/shim_display.rs`). After a normal `adb reboot ferros` the DPU is powered down and every DECON register reads 0. Without `hibernation=0` the same is true even with the screen on: in command mode the driver powers the DPU off a few idle frames after each update.

What it does, all from measured state:
- **Picks a layer:** the first enabled window that covers the whole screen with an unscaled DPP layer (image size == window size). The window stack depends on the screen. One case seen: 7 windows, with win0 being a 209x466 layer scaled up by the DPP.
- **Finds its DPP:** WIN_CHMAP is `(DPUF << 3) | index`, giving DPUF0 L0..L6 at `G#1990_0000 + i*G#1000` and DPUF1 L7.. at `G#19D0_0000 + i*G#1000`. The SYSMMUs are dpuf0 `G#1984_0000` and dpuf1 `G#19C4_0000` (samsung v9, VM0, FLPT PPN at `+G#8404`).
- **Translates and draws:** it walks the layer's IOVA through that SYSMMU's tables (1 MiB sections, level-2 tables for 4/64 KiB pages; entries hold the address shifted right by 4). It draws through the HAL console over the physically contiguous prefix (8 MiB) and fills the rest page by page. Android's surfaces were seen above 4 GiB (`G#8_D100_0000`), which is fine with the MMU off.
- **Switches the layer to linear:** RDMA_IN_CTRL_0 goes from `G#FF400108` (RGBA8888 + AFBC) to `G#FF400700` (linear XRGB8888, matching the console's `0x00RRGGBB`). Every other window is turned off.
- **Pushes one frame:** SHD_REG_UP_REQ (window bits + GLOBAL + CMP), unmask TRIG_CON HW_TRIG_EN, wait for FRAME_COUNT to move, then mask the trigger again.

First run: FRAME_COUNT `G#4C -> G#4D`, shadow request consumed, INT_PEND = FRAME_START|FRAME_DONE, INT_PEND_EXTRA = 0 (no timeout or resource conflict). Every register says the frame reached the panel, and on 2026-10-14 the owner confirmed by eye: the amber console text is on the screen.

## Cold boot (slot b, no Linux) — ferros draws on ABL's splash surface (2026-10-14)

On a cold boot ABL leaves:
- the DPU power domains on (EL3 reads of pd-dpub/dpuf0/dpuf1 = 1);
- DECON v7.6 running its splash on window 5 / DPP0, at the panel's native 1344x2992;
- the layer already linear XRGB8888 (IN_CTRL_0 G#FF400700);
- both DPU SYSMMUs with translation off (VM0 ctrl G#24, no page table), so the layer's DMA address G#FAC0_0000 is physical (15.3 MB contiguous).

`display::show` treats "translation off" as an identity mapping and otherwise runs exactly as after a handoff. FRAME_COUNT 4 -> 5, and the owner saw the text. Each cold boot also paints its status screen automatically. Text is smaller than after a handoff because nothing scales it: the console draws 8x16 glyphs at 2x straight onto the native grid.

## DSI command path (2026-10-16) — ferros speaks to the panel

The panel is google-hk3 on DSIM0 (DISPLAY-HK3.md; the oracle of every transition is `data/oracle/display/husky-hk3/`). `dsim.rs` sends DCS packets through DSIM0's SFR packet FIFOs between presents (the link is idle while the painter masks the TE trigger). First run on a cold boot: brightness `51 00 C4` / `51 0C EB` / `51 05 49`, dimming `53 28` / `53 20`, display off `28` and on `29` — every packet accepted and drained by the FIFO. ABL leaves the DSIM link configured as Android runs it (lanes, format, PLL identical; only interrupt masks and the command-mode TE timers differ). `bridge display dcs '<hex> / <hex> wNN / ...'` plays any oracle line; `bridge display dsim` dumps the link registers. Reads work too (`bridge display read <reg> [len]`): the panel reports power mode G#9F, its extinfo, and a brightness readback equal to the DBV written. `bridge display terate` counts TE pulses on gpp0-3 for half a second: ABL leaves the panel at 60 Hz, and replaying the oracle's W120 / W60 transitions switches it to 120 and back, measured.

## The first frame from ferros (2026-12-06)

The owner, the Pro on the production release (10ecf136), a cold boot thru the locked bootloader: after ABL's own screens, "about a 1/10th of a sec with a stupid ass google logo and a blinding screen". Both were ours, read from the code (no capture shows ABL's TRIG_CON; nothing in the DECON or DSIM sequences blanks the HK3 to white: with the link stopped it keeps its own frame memory):
- **The logo:** a production hv sets the gate mark without adopting or clearing the panel (hv gate.rs `ask` returns before its `adopt`), and the kernel took the mark as "the hv cleared it" (`KEEP_PIXELS`), so `adopt` skipped its clear and ABL's Google logo stayed on the surface under the boot ring, its bytes read as BGRX8888 instead of ABL's XRGB8888. `KEEP_PIXELS` is gone: the surface is always cleared.
- **The blinding:** the display server sent the present stage's panel setting (panel.rs `brightness`: high brightness mode at the top, white a sixteenth to a half of the peak in the pixels) at its start, while the layer still showed the kernel's boot surface, raw 8-bit codes meant for the brightness ABL left, until the attest screen's first frame. The setting is now owed (`PANEL_BRIGHT`), and the panel thread sends it only once the first frame of the present stage's has started (`LAYER_OURS_AT`, recorded at the first shadow update after `program_layer`): new pixels first, then the light; at worst one refresh of the new frame at ABL's setting.
- **The order onto ferros's framebuffer** (both boards, since 29cdfa02): kernel fbswitch.rs writes display-fb whole, black, then a barrier, then the layer's address, stride and offset, so no frame can read a word nobody wrote even if a shadow update were pending (host test: `rustc --edition 2024 --test kernel/src/fbswitch.rs`, both rasters). The DMA's address is shadowed (DMA_SHD_OFFSET G#400) and reaches the copy it fetches with only at DECON's shadow update, at a frame's start, which `present_nowait` requests after the ring is drawn: the switch from ABL's buffer is at the DPU's own update point, never mid-frame.

What the owner should see: ABL's screens, then black with the boot ring (no logo), then the attest screen at its own brightness, with no bright flash between. Not yet seen on the glass.

**The ring until the first whole frame (2026-12-10, host only).** The owner: "Thinking of keeping the boot animation on CPU, then once GPU comes up, then we GUI so there's no CPU path at all", and for a GPU that never comes up, "sticks on boot circle". The display's layer stays on the kernel's boot surface until a phase that holds a whole frame becomes the current one (main.rs `PHASE_HOLDS`, checked in `program_layer`): the bars' first publish no longer points the layer at a phase of black words, and a deck frame the GPU has not taken writes nothing (GPU-COMPOSE.md 6.16). The ring is the kernel's finished drawing (its wedges are the boot's steps, all done before init starts), kept in the boot surface the layer reads (the display writes nothing there while the phases are on) and on husky in the panel's own memory, so it neither animates nor needs anything running to stay. The first frame is still the attest screen's, which NEON composes (its window is format 0, which the GPU's kernel does not take): the hold on the GPU being ready covers the deck, not yet the attest screen (GPU-COMPOSE.md 6.16, "For the owner").

## The deck's circles: not loaded, loading, ready (op 87; owner, 2026-12-12)

The owner: "a 50% blend on 25% grey (two stops under white) and a completely desaturated appearance until they load ... Same with the pie load as the deck comes up. It looks nice in kuaha when it does the blue/green/red pie fill, would be nice to see that on the deck as shit comes in." Of the ideas offered he chose "1, 2, 4, 6 and 7 and I'd match that in kuaha": the pie is what restores the colour, the colour assembles channel by channel, waiting is not loading, icons come ahead of capsules (KISTS.md "Icons ahead of capsules"), and the grey is made by VSF's own luminance function.

**A circle's four states**, and what the display is sent for each (the bytes of op 87 are as they were since 2026-11-24):

| state | what the circle shows | op 87's shares |
|---|---|---|
| no icon known (the display holds no art for it) | slate grey, G#708090 (owner, 2026-12-11) | whole (none sent) |
| known, its capsule not on this device, nothing arriving | the not-loaded look, no pie | 0, 0, 0 |
| arriving, or being read and checked | the three sweeps over the not-loaded look | each stage's share |
| ready | the icon in full colour | whole |

- **The not-loaded look** (ferros_glow look.rs). At a pixel whose icon has the linear VSF RGB light L: its luminance Y by VSF's own photopic function (vsf colour::convert `vsf_rgb_to_photopic_f32`: VSF RGB to the Stockman and Sharpe 10° cones, then CIE 170-2's V*₁₀ weights, white 1; the weights come out R 0.2584, G 0.6346, B 0.1070), so the grey is as bright to the eye as the colour was; then the look's light N = Y + 1/2 · (1/4 − Y), half that grey and half a grey of light 1/4, two stops under white. No sRGB, 709 or OKLab formula is in it. White's look is 5/8 of white, black's 1/8. The mix is of light; the icon's g2t codes are taken to light (atanh²) and the look's light back to its code (tanh of the root), highlights above white kept.
- **The sweeps over it** (ferros_glow pie.rs `sweep`, look.rs `assemble`). Three sweeps from the circle's own top, clockwise, one a channel: blue the download, green the checks, red the final steps. With the icon's layer (α, D_c) and the look's (α, D^N) in darkness space, a channel whose sweep covers s_c of the pixel is D'_c = D^N + s_c · (D_c − D^N), α unchanged. That is the icon cut by its channel's sweep in front and the look `under` it, channel by channel: the swept icon fills s_c of the pixel and the look takes the room it leaves; one layer comes out, which goes `under` what is in front of the circle as any layer does. On the canvas (premultiplied light, α − D) the same reads G + s_c · (I_c − G).
  - Fully swept (all three shares whole) every pixel is the icon's to the bit; unswept (all 0) the look's to the bit; between, a channel moves from the look's value to the icon's one way only.
  - The sweep's edge is C∞ in the share with no kink at 0 or whole, so the pixel is too; nothing is clamped.
  - So the pie restores the colour and there is no fade when it closes: the last sweep's end is the plain icon.
  - Until 2026-12-12 an unswept channel was black (the sweep multiplied the icon from darkness), and a circle with no icon swept a neutral grey G#808080 (`PIE_GREY`, gone).
- **A circle with no art** that is arriving sweeps the slate itself over the slate's look. Slate's luminance is 0.244 and its look 0.247, so that pie is a faint tint (the blue channel's light rises about three tenths, the red's falls about a fifth), not a bright wedge. With icons ahead of capsules and a puck's own icon this is the rare case. For the owner: whether an iconless circle should show more.
- **Waiting is not loading.** Shares 0, 0, 0 draw the look with no pie; a pie shows only while a share moves.
- **A failed check** (proposed, not the owner's word yet): the sweeps run back to 0 and the circle returns to the not-loaded look, its glow the stopped line as today. The display needs nothing for it: the map eases the shares it sends. Until that is decided a failed restore keeps its pie where it stood (owner, 2026-12-06), now over the look in place of black.
- **Where it is drawn**: payloads/display draw.rs `pie` and `layer`, on the CPU into the circle's sprite or straight onto the canvas, as before; the look's two curves are sampled once at the display's start (`look_init`, 32 KiB on its heap) so a pixel costs four table reads and a root, and a pixel all three sweeps have passed costs nothing more than the icon's. The Deck page's cards (op 77's longer form) draw thru the same function, so a card's picture shows the same looks. The GPU's deck kernel, its layout and the arrow table are not touched.
- **What must be stored on a device together**: nothing more than the display already needs. Op 87's bytes are unchanged, so this display works with any map since 2026-11-24 (a map from before 2026-12-12 sends no 0, 0, 0 for a waiting kist and shows its icon, or the slate, as before; the map's side is KISTS.md "The loading pie and the not-loaded look"), and a map that does send them works with an older display (which shows black where the look would be). The constraint from before stands: a display built at or past 22da57bf needs payloads/pucks, payloads/clock, std/basecalc and the map's puck-icon side stored with it.
- **Tested on the host** (crates/glow, `cargo test`): swept equals the icon and unswept equals the look, to the bit, at every pixel of a circle; monotone in the share; C¹ in the share; the look grey, never past α, and its luminance half the icon's and half the grey's; the sampled curves within a code and a half of 2^16 of the whole working up to an icon's top code; light and darkness forms equal. Not run on a device.

## Status

The present stage as built — content, compositing, the ODT, the dither, frames and timing — is DISPLAY-DESIGN.md §6a (2026-10-24); the panel's measurements and the ODT's derivation are DISPLAY-CALIB.md. What follows is the bring-up log.

The log names the kernel's display tools as they were used; the DSI ones left the kernel 2026-11-01 and the painter's (`display tune`, `fill`, `patch`, `patch10`, `patchraw`, `bg`, `dither`, `fb`, `terate`) 2026-11-22 (KERNEL-OUT.md move 6). Their work is the display server's now: op 52 mode 8 for patches, its modeset for DECON's state and the dither, `tecount` for the TE pin.


Driver-wise (2026-10-15): ferros pushes frames on ABL's pipeline (adopt DECON, write ABL's surface, shadow update + trigger); it owns no power-up from off, no DSI command path (brightness G#51, display off/on G#28/G#29, sleep in/out G#10/G#11), no framebuffer of its own, no tear-effect sync, and it lives in the kernel rather than as a process. On cold boot the SYSMMU/S2MPU items below are moot (ABL leaves translation off). **Before the display driver work starts: a knobs inventory (everything DECON/DPP/DSIM/DSC/panel lets us set) and the ideal design, for the owner to review — no code first.**

- [x] Identify panel/DPU (command mode + DSC, cal_9865)
- [x] Clone the display driver (Harbor `display-gs`)
- [x] Confirm ABL leaves DECON enabled + holding a frame; find FB base `G#FAC0_0000`
- [x] Determine physical-vs-IOVA: it's a DPU-SYSMMU IOVA (DT `iommus`, no rmem carveout)
- [x] Recoverable cluster watchdog first (safety net for all further pokes)
- [ ] Find + disable the DPU S2MPU (unlocks SYSMMU CTRL writes)
- [ ] Bypass DPU SYSMMU (`G#1984_0000`/`G#19C4_0000`, MMU_CTRL bit0=0)
- [x] Re-point a DPP layer at linear pixels (adoption: keep its IOVA + mapping, switch AFBC off)
- [x] Write pixels + trigger one frame (registers confirm, visually confirmed 2026-10-14)
- [x] Minimal text glyph writer (`ferros_hal::console`, `bridge display "text"`)
- [x] DSI command path: DCS writes to the panel from ferros (2026-10-16; brightness, dimming, off/on)
- [x] DCS reads (2026-10-16): power mode G#9F, extinfo 0a 80 20 (= Android's), pixel format, TE on, and brightness readback G#52 returning exactly the DBV written — the writes are proven by the panel itself
- [x] Refresh-rate switches W120 ⇄ W60 from the oracle's packets, measured on the TE pin (gpp0-3): ABL leaves the panel at 60 Hz; the W120 transition gives 120 Hz, W60 gives 60 (`bridge display terate`)
- [x] The panel's auto-rate idle floors (`bridge display idle 30|10|1`, the oracle's auto-mode sets): measured on the TE pin with changeable TE at 30 Hz, 10 Hz and ~1 Hz after 1.5 s of stillness; `display idle 0` returns to manual 120. Android's fixed-TE setting keeps the pin at the op rate while the panel idles underneath, which is why the measurement switches TE mode and restores it
- [x] AOD (LP) in and out from ferros, the oracle's AOD_enter / AOD_exit sets: in LP the TE pin shows 30 Hz with a 687 µs pulse (constant 693), the display stays on and the brightness readback is 853, the AOD DBV; exit gives 120 Hz / 273 µs and frames flow
- [x] NS 60 Hz op mode in and out (the oracle's OPHZ60_NS / OPHZ120_HS sets): TE pulse 1201 µs (constant 1223; HS 60 is 8.5 ms); HBM on/off sets replayed with the panel healthy (its `53` register does not read back)
- [x] **The panel at 120 Hz from the display's start (2026-12-03):** every cold boot had kept ABL's 60 and every jumped session Android's 120, nobody calling op 7, so the map's frame-counted flings came out a quarter as long after a jump (the owner: "scroll appears to be roughly half of proper upon release"). The display now sends the HK3's 120 Hz script and DSIM's command-TE timers right after the modeset (husky only), keeps the rate (`PANEL_HZ`) and answers it to op 7 sent alone; the map scales every motion rate by the tuned frame, 60 / rate (payloads/map `FRAME`, `frame`): the springs run at ln 2 times it a panel frame, the fling friction at its square, the quick row halves by 2^(-frame), and the drag speeds are per panel frame, so every motion follows the curve tuned at 60 sampled at the panel rate (an earlier form stepped the tuned physics every second frame and drew every frame twice: "I go to settings and I get 60", 2026-12-03). The deck's packing travel and the attest screen's words fling ride the same springs.
- [x] `bridge display mode 60|120`: the hk3 command set for the rate (hk3.rs, from the oracle), then DSIM's command-TE timers for it, then the TE pin measured
- [x] DECON brought to Android's 120 Hz state where it is safe to (`bridge display tune`: SRAM allocation, out-FIFO QoS, interrupt enables), verified by a live register diff against the oracle
- [x] 10 bpc compose (2026-10-16): `bridge display modeset fhd|wqhd 10` — `GLOBAL_CON.TEN_BPC_MODE`, enhance path = DQE + dither, the DQE top block sized for the raster (IMG_SIZE, FRM_SIZE, FRM_PXL_NUM), its display dither on, CGC and ATC off, the layer's DPP and HDR-common `BPC_MODE` bits, the DQE shadow request at start. Frames push (FRAME_COUNT 1→5 over four shows), no frame timeout, shadow request clears; DECON, DPP0 and HDRCOMM0 match Android's F120/W120 dumps except status words, the DPP IRQ enable and Android's AFBC bit in SRAMC0. The earlier wedge was `TEN_BPC` + dither **without the DQE in the path and sized** — DECON0's dither bit means "the DQE output is dithered", so it stalls on an unsized DQE. `… 8` returns to ABL's path. What 10 bpc buys on an 8 bpc DSC link is blend precision + dither (DISPLAY-DESIGN.md §6); a 10 bpc *link* (10 bpc PPS to the panel) is still the step-5 experiment.
- [x] The DSC PPS packed by ferros (`ferros_dsc`), word for word what Android's DECON holds for both rasters
- [x] **Solved, 2026-10-16 night — the "silent deaths" were PT-stall exits, and the stall was a kernel bug.** The new stall record named it: the last parsed command was `diag` Read (cap G#2DA7FC86 = BLAKE3("ferros.dev.diag")), the open transfer a 40-byte single chunk, fully received. The DIAG handlers leave their arm with `continue`, which skipped the close (`pt_inbound = None`) at the arm's tail; a following command's SPEC replaced the stale transfer, but a 16 s pause after a `diag` tripped the stall exit — every stall exit of the day, and BEAM.md's "unexplained" one, followed a `diag` with a pause. The exit's fastboot enumeration came 40 s after the disconnect, which is why some looked silent. Fix: the finished transfer is closed at the top of the next loop pass (a flag), where no `continue` can skip it. Verified: `diag console`, 25 s pause, kernel alive.
- [x] **Panel control from the server** (2026-10-16 night): `ferros_dsi` — the DSIM command path over a `Link` trait, shared by the kernel's bench and the server (its `dsim0` grant) — and the endpoint's ops 6–10 (brightness, refresh, idle floor, raw DCS, read). `shelltest` set DBV 1353 through the server and the panel read it back.
- [x] **The `display` endpoint** (2026-10-16 night): `begin` / `text [x][y][px][colour][align][utf-8]` / `rect` / `present` / `info`, one status byte back; a client owns the surface from its first `begin` (the server paints its own first-boot screen until then). The server serves it with a polling `recv` and sleeps a sixteenth of a second between polls (the `sleep` syscall), so a client waits ≤ 62 ms and the kernel's service loop keeps the CPU. `payloads/shelltest --use display` draws SHELL.md's deck through it (status line, four people with unread marks, the foot) and presents — on the panel as of tonight. Lesson of the day for anyone painting with fluor on a raw buffer: it composites front to back and leaves opaque pixels alone — clear to transparent, text first, background last.
- [x] **The display server, first cut** (2026-10-16): `payloads/display` — an EL0 process holding the `display-fb` and `display-heap` regions and grants for DECON0 (main/win/wincon), layer 0's DMA/DPP and the TE GPIO bank; it re-points the layer at its framebuffer, paints the shell's first-boot screen (SHELL.md 3) with fluor's no_std canvas and Open Sans through fontdue, and presents through DECON's TE trigger once a second with the uptime in the status line. Measured: typeface parse 18–28 ms, 14.6 MiB of heap for it (hence the 16 MiB cacheable `display-heap` region — a parse over the non-cacheable framebuffer region ran for minutes), FRAME_COUNT advancing, RDMA_IRQ FRAME_DONE only. The payload is linked `-pie` and relocates itself at entry (`ferros_sys::relocate`): fontdue's `dyn OutlineBuilder` vtable was an absolute address that faulted unrelocated — the first payload past that gap. Spawn line in the payload's header. Not yet: a `display` endpoint for clients, the shell's other screens, TE-paced presents, mode/brightness/idle control moving in from the kernel's bench ops, the real clock.
- [x] **Our own framebuffer** (2026-10-16): `cachemap::DISPLAY_FB` = 32 MiB of Normal non-cacheable, EL0 read/write DRAM at G#8400_0000 (free on a cold boot; the first Linux carveout is at G#9000_0000), granted as the DMA region `display-fb`. `bridge display fb own` re-points the base layer's DMA at it (translation is off, so the DMA address is physical), stride = width, offset 0; the painter draws there. Proof: RDMA_IRQ reads FRAME_DONE only (no READ_SLAVE_ERR / AXI_ADDR_ERR — nothing fences the DPU out of that DRAM), FRAME_COUNT advances, and a blue fill in it costs the panel 0.4 W over black. `display fb abl` puts ABL's base/stride/offset back.
- [x] **10 bits, measured with the i1 Pro (2026-10-22).** The panel keeps 8 bits: on a 10 bpc DSC stream (`modeset wqhd link10`, every F2 value tried: 00 01 02 03 10 11) the picture is right but 10-bit codes 512–515 read the same light. What delivers 10 bits is the **10 bpc blend + DQE dither on the 8 bpc link** (`modeset wqhd 10`, the default): a grey ramp steps an even 0.4 % per 10-bit code. Two things had hidden that until now:
  - **A 10-bit layer needs three blocks set, not one:** the DMA's format (19), and the image format of both the DPP (DPP_COM_IO_CON) and HDR-common (LSI_COMM_IO_CON), bits [2:0] = 1 (ARGB8101010), as the stock driver's `dma_dpp_reg_set_format` does. With only the DMA switched, the DPP keeps 8 bits and the two low bits never reach the blender.
  - **The word is B[31:22] G[21:12] R[11:2] A[1:0]** (BGRA1010102 in the header's names) once all three agree. Packed as ARGB, the alpha bits land on blue: a black surround lights the whole panel blue.

  `Panel::set_10bit` sets all three and `display patch10` packs this way. The 10-bit tone curve is in DISPLAY-CALIB.md.
- [x] Power profile (2026-10-16): DISPLAY-POWER.md — every mode, scene and brightness measured from the battery with the charger's buck off (`bridge display power … battery`, `display fill`, `tools/display-power-sweep.sh`). Still to measure there: the SoC floor with the core asleep, the Android baseline.
- [x] Link rate: `bridge display modeset fhd|wqhd 1346|1368` moves the DPHY between ABL's 1368 Mbps and Android's 1346 (PLL PMSK + lock count, lane timing row, the panel's FFC table off → new table → on, the TE timers from the rate), both ways, both rasters, verified: PLL words and CMD_TE_CTRL1 read back as Android's at 1346, panel C3 and TE unchanged. DISPLAY-HK3.md §7.
- [x] FHD modes, by the full modeset (`dpu.rs`, DISPLAY-MODESET.md; `bridge display modeset fhd|wqhd`): DECON stopped and soft-reset, DSIM stopped with its PLL and lanes, both re-initialised with the raster's geometry and started, the panel's PPS and raster select just after a TE. Verified both ways: the panel reports `C3` = 0D at FHD and 0C at WQHD, DECON's frame count restarts and keeps advancing, TE 120 Hz / 272 µs, display on. (A one-frame live rewrite of the same registers wedged the hardware; that is why the modeset exists.)
