---
name: owner-decisions-2026-12-27-esim-relay-carrier-fetch
description: 2026-12-27: the SGP.22 client in two halves (device speaks to the chip, a relay speaks TLS and JSON); carriers named in text, their logos never shipped or served by us, fetched from the carrier's own site by a `fetch` process that owns TLS on the device
metadata:
  type: project
---

Three decisions of the owner's on 2026-12-27, all recorded in docs (WATEO.md "Step 2's shape", RADIO-CONTROLS.md "Naming the carrier").

**The eSIM client is in two halves.** The device holds the chip conversation only, typed values, no TLS, JSON or base64. A relay holds the profile server's side. The first relay is the dev box over the cable (tools/esim-relay); later the pool's server, which exists anyway ("it costs what we are already paying"). Of where it runs: "Either one is fine by me. if we need to TLS or json some shit because that's what they want, so be it."

**Carriers are named honestly, and their logos are never ours to serve.** His worry, in his words: "how to be honest to users about what service they were using without 'copying' trademarks". Settled: the carrier's name as text, from the network and the SIM, ships first. A logo is never shipped in ferros and never served by Wateo, fgtw or any machine of his ("I don't want to serve their logo"; "Last thing I want is a legal thing about me hosing a logo"): the device fetches the carrier's own icon from the carrier's own site at a fixed address (no HTML), and keeps it. ferros ships only a table of network code to name and address. My advice, not his decision: his lawyer looks at it once before it ships (implied sponsorship, and copyright in the more elaborate logos).

**TLS and HTTPS come to ferros in one process.** "Yeah, I say we do the fetch process and ilkely we'll need to build in TLS and HTTPS into ferros at some point anyway". A std process, `fetch`: an address in, bytes out, rustls, the public web roots compiled in, the GSMA root kept apart for profile servers, no HTML, refusing until the device is confident of the time. Order agreed ("Deal."): the eSIM download first, then `fetch`, the carrier icon its first user.

**How to apply:** never put a carrier's logo in the repo, an image, a release or a server of his. Never add TLS to another process: it asks `fetch`. Untried as of that day: whether rustls's crypto backend builds for ferros's std target.

Related: [[cellular_start_authorized]], [[feedback_no_web_encodings]], [[owner_decision_2026_12_15_wateo_route]].
