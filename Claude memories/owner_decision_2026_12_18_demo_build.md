---
name: owner-decision-2026-12-18-demo-build
description: alumina is a third build of the real kernel (production, development, demo) over the thinnest shim; nothing of the OS is written again; isolation is not a concern in demo
metadata:
  type: project
---

Owner, 2026-12-18, after finding that /alumina/ was a restated page (tools/web-deck) and that the page kernel (tools/web-kernel/src/lib.rs) was a second kernel: "The point is to run ferros in the browser but not let someone mint or use identities", "I don't remember saying anything about writing the OS code twice", "Nor writing the OS code three times. that also was NEVER requested", "Production, development and demo. Looks like we need to add a demo feature for building the OS and do it right so we have the thinnest fucking shim possible leading to the REAL GODDAMMNNNN OS", and of the demo having no wall between programs and its keys in page memory: "safety is not a concern of mine as we will disable the pandok and only ship warranted items".

**Why:** two restatements were built that he never asked for, and one was published beside the page he was testing ([[feedback-no-new-address-unasked]], [[feedback-no-split-code-path]]).

**How to apply:** demo = kernel/src itself built for wasm32 under a `ferros_demo` condition, with one `machine` seam (clock, cores, memory mapping, entering a program, storage, devices, GPU, the device root key) whose device body is today's code moved, not rewritten, and proved unchanged by the device kernel's .text or a run on the Pro. Identity policy: ahau takes the handle as typed and unlocks the local vault; minting and the network are off. In demo the pandok is disabled and only warranted items ship, so program isolation is not to be built. Not his word yet (asked 2026-12-18, unanswered): which key signs the demo's capsules (warrants are the ferros key's, which needs his word in the session: [[feedback-ferros-key-needs-owner-word]]), and whether the restated page stays up at /alumina/ meanwhile. Delete tools/web-deck and web-kernel's call handling once demo does what they do. The design as given to him is in this session's reply of 2026-12-18; the order: 0 kernel compiles for wasm32 with an empty machine, 1 clock and core sites behind names, 2 the frame path and page scheduler, 3 memory, 4 storage/vault/capsules/init, 5 ahau, wallgen, pucks, kists.
