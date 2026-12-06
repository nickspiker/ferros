---
name: feedback-console-single-reader
description: The Pro's diag console ring is drained by whoever reads it; two readers (an agent and me) lose each other's lines. One reader at a time, and never conclude "no output" while another session has the bridge
metadata:
  type: feedback
---

Learned 2026-12-05 evening: `ferros-bridge diag console` drains the ring. While the display agent was reading it, my reads after Cal's taps showed nothing, and I concluded Cal's touch was broken, withdrew a working build and lost the daylight capture window; the agent's log had my "cal: hold white" lines all along.
**Why:** the ring has one consumer; a line read by one session is gone for the others.
**How to apply:** before judging a device by its console, make sure no agent is on the bridge (`pgrep -x ferros-bridge`, and know which agents are active); when an agent works the device, let it read and report; for a long recording, use `console kept` where it exists or one recorder only. A stowed kist is relaunched by init behind the deck: launch it from its circle before tapping its buttons. See [[feedback-measure-before-fixing]].

**Measured 2026-12-05 evening:** the kept ring (256 KiB) held about six minutes of lines under that night's traffic (the sensors' pair line every 5 s, the display's chatter); eight of the owner's calibration captures were lost while my recorder was dead for a store. A recorder on `diag "console kept"` must run, as the only bridge user, for the whole of any session the owner runs on the device, started before the first tap and checked to be alive after every bridge use of mine; `pkill -f`/`pgrep -f` on my own command text kills my shell (exit 144): kill by pid list, match the bridge by `pgrep -x ferros-bridge`.

**Also learned 2026-12-05 night:** a display restart (a `display` store) takes every kist's window; a kist that does not make a new one becomes a zombie, alive with no window: the map's launch says "running, brought to the front", the display answers "no window yet", the glass shows nothing, and the stop chord finds no app in front. End it with `ferros-bridge diag "kill <name>"`, then launch from the circle. A stow of a new version does not replace a running kist either. Design item for the kists process: a kist whose window the display lost should be told, so it draws again or ends.
`ferros-bridge input tap` itself calls `diag console` and drains the ring: after a tap, read with `diag "console kept"`, never `diag console`.
