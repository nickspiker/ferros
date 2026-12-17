---
name: feedback-no-split-code-path
description: 2026-12-16, the browser deck (alumina): the owner does not want a second implementation of the OS's behaviour; a port runs the device's own code or it is brought to him as a design first
metadata:
  type: feedback
---

Owner, 2026-12-16, on the browser deck at ferros.org/alumina: "are you sure you're passing the touches thru and not reinventing the wheel? I really do not want a whole split code path".

What happened: tools/web-deck/src/deck.rs was my own restatement of the deck (about 830 lines) sharing only camera.rs, gesture.rs and jam.rs with payloads/map, whose main.rs (about 10 500 lines) is the device's deck. It behaved differently and he felt it at once.

**Why:** two implementations drift, and a restated one is never the OS; he judges the demo by whether it behaves as the device does.

**How to apply:** (my reading) when something is to behave "as the OS", run the OS's own code (compile the payload itself, feed it the same events) and say plainly, before building, which parts are shared and which would be restated. Including a helper file by `#[path]` is not "the same code path" when the logic that calls it is rewritten. See [[owner-decision-2026-12-16-alumina-hidden]], [[feedback-build-what-was-asked]].
