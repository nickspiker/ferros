---
name: feedback-no-driver-restart-under-a-holder
description: "Never store-and-restart a driver (camera, display, …) while a process holds it; a restart kills the holder's stream and the owner sees \"It crashed\" (2026-12-04, Lumis under a camera driver restart)"
metadata:
  node_type: memory
  type: feedback
  originSessionId: 9b7808fa-7c37-45db-8b4f-58800b770cfe
  modified: 2026-12-05T02:11:24.960Z
---

On 2026-12-04 at 18:09 I stored a new camera driver and ran `diag "restart camera"` on the Pro while the owner was in Lumis on the ultrawide. The restart ended the driver under Lumis's stream, Lumis died with "camera ultrawide: no frame (the driver refused or ended)", and the owner reported "It crashed". Another session had said the owner had released the Pro an hour before; that release did not hold.

**Why:** a driver restart is a kill; every process holding that driver loses its stream at once and ends as a crash on the glass. "The Pro is yours" is a moment, not a lease: the owner picks it up without saying.

**How to apply:** before any `store put <driver>` + `restart <driver>`, read the state right then: the flash log's latest "camera: on" / "camera: off" lines (an open module means a holder), `diag arcs` for a kist's surfaces (Lumis holds four and a 512 MiB gpu block while up), and the display's open window. If anything holds the driver, wait, or ask the kist's session to relaunch after. A store alone is safe (the running driver keeps going; the new one starts at the next on-demand start). Same for the display and any driver with a holder. See [[feedback-pro-reload-freely]] (reloads need no ask) and [[feedback-keep-devices-busy]]: free to act, but never under a holder.
