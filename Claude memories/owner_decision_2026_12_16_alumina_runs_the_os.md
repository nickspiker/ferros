---
name: owner-decision-2026-12-16-alumina-runs-the-os
description: 2026-12-16: the browser deck is to run the device's own map and display server (and pucks) as WebAssembly over a page kernel, not a restated deck; state of that port and how to build and try it
metadata:
  type: project
---

Owner, 2026-12-16, after the restated browser deck did not behave as the OS: "I really do not want a whole split code path"; to running the map itself: "Yup. 1 would fix a lot."; to porting the display server too (hardware edge only replaced) over the page answering display ops itself: "1".

**Why:** see [[feedback-no-split-code-path]]. The deck's behaviour is half in payloads/map and half in payloads/display (hit map, flights, fades, puck layers, chrome).

Owner, same day, to a page of the real map over a display the page answers meanwhile: "no interim". The live page keeps the restated deck until the port shows the deck; then tools/web-deck's deck.rs is deleted.

**How to apply:** the route is docs/TOKA.md's: ferros_sys's wasm32 side imports seven functions from "ferros"; tools/web-kernel (nightly, shared memory, atomics) exports them and is instantiated in every worker. ONE shared memory for everything, as a device has one RAM (not one a process: regions must lie at one address for all holders): the kernel and each payload linked at its own base (tools/web-os.sh writes the map as plan.js), a thread a worker (host/kernel.js, host/proc.js). The page plays the hardware (registers, interrupt lines, facts; host/test.html) and serves the GPU endpoint over WebGPU (host/gpu.js); the display's kernels reach it as WGSL from the recorder's second back end (crates/valhall ssa/wgsl.rs, shaders written by the display's build under their keys). Every device-code change is a `cfg(target_arch = "wasm32")` twin beside the native line, and the native payload's .text is compared byte for byte before a commit (llvm-objcopy -j .text, with and without the patch; a cargo feature a build script asks for moves the native code, gate by target instead).

**State, 2026-12-16 night (forge 77a4f705):** the display server and the map run in workers; the display's deck kernel composes the glass on WebGPU and the canvas shows its bars, Back and Deck and a loading pie. Not yet: touch, the store, kists and pucks as processes, init, the bells, most minor calls (each said once on the console). Try it: `bash tools/web-os.sh` (about 2.5 min), serve target/web/os with COOP/COEP headers, open test.html (`#trace` for calls). A place per process is a partition of wasm32's 4 GiB (a ceiling the device does not have; told to the owner). A 3.25 GiB shared memory is untried on a mobile browser.
