---
name: owner-decision-2026-12-26-radio-on-komodo
description: "2026-12-26: radio bring-up starts on komodo; first priority the Hologram eSIM and carrier choice (Verizon, AT&T, T-Mobile and so on), then GPS with network-assisted almanac and ionospheric delay; the satellite puck is low priority and gets no hacks"
metadata:
  type: project
---

The owner, 2026-12-26, asked how far GPS on komodo was and told it waits on komodo's modem: "Satellite puck is meh, no hacks. We do need to start on radio bringup so let's get that going on Komodo. GPS plus assisted network almanac and ionospheric delay would be nice, first priority is the hologram eSIM and carrier choice, VZW, ATT, TMO, etc."

- Radio bring-up starts now, on komodo (its modem is an S5400 with an S5910 beside it; nothing of it ran under ferros when he said this).
- First priority: the Hologram eSIM and the choice of carrier (Verizon, AT&T, T-Mobile and others).
- After it, "would be nice": GPS, with the almanac and the ionospheric delay taken from the network as aiding.
- The satellite puck gets no workaround for a device with no GPS (no kept or hand-given place): "no hacks".

My readings, not his words: "carrier choice" means the person picks which network the Hologram profile roams on; whether that is a setting on the device or Hologram's side is not settled. The same day he put the hand-off (Kūaha's open, Opsin as a kist) and a per-value storage breakdown in motion; he has not said how those rank against the radio work, so ask before dropping either.

**How to apply:** the modem on komodo comes before GPS there. Never place a call, an SMS or an emergency call myself ([[cellular_start_authorized]]). See [[roadmap_2026_12_09]], [[owner_decision_2026_12_15_wateo_route]] and [[komodo_test_device]].

Later the same day, his words:
- Of Hologram and the carrier choice: "Yeah, we'll have to screw around. might have to have hologram do something custom. Letting the user choose their carrier on the fly is basically a requirement." So carrier choice at the person's will, on the device, is a requirement of the eSIM work, not a nice to have; if Hologram's stock profiles cannot do it, ask Hologram for something custom rather than drop it.
- Of komodo: "it appears that the charging isn't switched on in ferros either. Wireless charging negotiation, rates and all that need added at some point too." then "at least not on the komodo". A to-do, no priority given: wired charging on komodo first (its charger's words are still as the bootloader left them), wireless charging (negotiation, rates) after.

State at the end of 2026-12-26 (fe750c6c, docs/oracle/MODEM-BOOT-RECON.md "komodo: the S5400"): on komodo the CP's ROM, its bootloader and the image's sections load under ferros; RF_CFG, the NV, START, the handshake, the interrupt lines and the eSIM client are next. Linux's S5400 driver source is at /mnt/Harbor/ferros-ref/radio-s5400, zumapro's pin tables at /mnt/Harbor/ferros-ref/soc-gs-caimito-pinctrl.

## RF configuration: no JSON on the device (owner, 2026-12-26)

He asked whether the radio image's `hardware_config.json` is converted once or fed to the hardware. The design I proposed and he approved ("I like. Proceed!"): the host reads the JSON once per radio image (tools/modem-rfcfg) and the device keeps a small VSF (`modem.rfcfg`: the RF_CFG file's name, rfid, hwinfo, the JSON's BLAKE3); the modem driver hashes the JSON on the partition, never parses it, and refuses with the reason when the hash differs.

**How to apply:** after a radio image update on komodo, run tools/modem-rfcfg on the new image's table and `store put modem.rfcfg`. Built and run on komodo that day (docs/oracle/MODEM-BOOT-RECON.md, the komodo section). My addition, for him to know: the radio image ships the RF_CFG files gzipped, so the driver opens deflate with miniz_oxide (a decoder only).

## State at the end of 2026-12-26 (mine, not his words)

komodo's S5400 boots under ferros to a running firmware and an answering SIT service, by a hand spawn (`--store modem`; no modem capsule under init there yet). Two open things stop a lasting service, both written with their measurements in docs/oracle/MODEM-BOOT-RECON.md (the komodo section): the CP goes down 64 to 85 s after the radio is on, about when it finds a network and wants UE capability files over Pigweed RPC on channel 132; and after that the ROM stage fails until the device restarts. A capture of channel 132 under Android on komodo would settle the file service's packet form; starting Android there is his to say. The staged run with the radio off (stage b) keeps the CP up, which is enough to try reaching the eUICC.
