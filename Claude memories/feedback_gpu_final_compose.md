---
name: feedback-gpu-final-compose
description: Owner, 2026-12-05 - ALL of the final compose on the GPU; the CPU may produce layers the GPU composes, never sit in the final compose or present path
metadata:
  type: feedback
---

Owner, 2026-12-05, after the present reorder's NEON cost showed a Settings scroll at 9 to 17 frames a second: "not sure why we keep doing shit with the CPU on the hot side. I said to do ALL of it on GPU and if we want to CPU layers that the GPU sees, sure fine but don't put the CPU in the final compose path."
**Why:** the NEON present was 18 ms a full publish before the reorder and 26 after; the GPU present is 3.3 ms for the whole screen. Any CPU stage in the per-frame path caps the frame rate far under 120 Hz, whatever is optimised.
**How to apply:** every frame (the map's, the deck's, pucks, kists, the console, dash) is composed and presented by the GPU (step 6 of present_stage_on_gpu); a CPU-rendered layer is handed to the GPU as a layer, never presented by NEON; the NEON present survives only for a boot with no GPU. Do not spend effort optimising the CPU present path. See [[present-stage-on-gpu]], [[display-frame-costs]].
