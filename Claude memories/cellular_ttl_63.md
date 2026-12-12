---
name: cellular-ttl-63
description: "ENDED 2026-12-12: ferros sends TTL/hop limit 64 on the cellular call (WAN) and 65 on WiFi (LAN); Android is stock 64; the 63 everywhere of October is over"
metadata:
  type: project
---

**Owner, 2026-12-12:** "since that experiment is now officially fucked. Android needs to go back to 64, ferros goes to 64 for WAN traffic and 65TTL for LAN traffic."

- ferros: `HOP_WAN` = 64 for what leaves on the cellular call, `HOP_LAN` = 65 for what leaves on WiFi, both families (payloads/ip/src/main.rs; the modem's own echo is 64). My reading of WAN and LAN is by the link the packet leaves on, not by destination; told to the owner, not yet confirmed by him.
- Protocol-fixed values stay: neighbour discovery 255, IGMP and MLD reports 1.
- Android: stock 64. The gate packs Google's stock kernel for the Android base (`target/hv/Image`, cp1a.260505.005 = 6.1.145).
- History: 63 on everything from 2026-10-19 / 2026-10-31, also compiled into a patched Android kernel. It ended because the session that reinstalled the factory image on 2026-12-10 packed Google's stock kernel without checking, so Android ran at 64 for two days and the test was spoiled ("That's bad... Why would you do that?").

**The kernel tree** (/mnt/Harbor/husky-kernel/aosp) is at tag android14-6.1-2025-09_r22 (the cp1a base) with only the handoff patches (ferros_handoff.c, ufshcd), TTL patches off; the earlier state is saved in /mnt/Harbor/husky-kernel/ferros-patches-2026-12-12/. A handoff build for register captures (tools/husky-hotload.sh) is kept as keys/husky/images/linux-Image-6.1.145-ttl64-handoff-2026-12-12, never booted.

**How to apply:** before replacing any image a gate packs, check what the one being replaced carried (patches, constants) and say so first. New sending paths use `hop(cell)`, never a literal.
