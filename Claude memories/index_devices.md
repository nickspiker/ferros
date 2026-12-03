---
name: index-devices
description: Sub-index: devices and hardware (Pixel 8 Pro husky + 8a akita boot/flash/UFS, Linux handoff oracle, pKVM, rescue party, partition backups, bridge, dev box network, gs-google tree, FP5)
metadata:
  type: reference
---

- [Pixel is the wife's device](pixel8_dedicated_dev_device.md) - free to flash and wipe; HER device: no identity unasked
- [Pixel 8a (akita)](akita_pixel8a.md) - second dev device, "could be anyone's"; always flash with an AVB footer; BOARDS.md
- [husky cold boot](husky_cold_slot_b.md) - ABL to ferros: husky-cold.sh, link base G#8008_0000; never set-active b from fastboot
- [Pixel 8 boot findings](pixel8_boot_findings.md) - ABL quirks, eUSB2 PHY, PT framing, payload RUN tooling
- [UFS husky wall: solved](ufs_husky_wall.md) - ABL cut the flash VCC (gpp0-1); lesson: check what the previous stage does on exit
- [Linux handoff = register oracle](husky_linux_handoff_oracle.md) - husky-hotload.sh for captures only; SYSMMU, nexus, EL3 poison
- [Pro flash paths](husky_flash_paths.md) - 64 MiB fastboot fails were the cable; prefix flash or Android dd as fallbacks
- [pKVM resets on wipe](pkvm_resets_on_wipe.md) - `fastboot -w` re-enables pKVM; disable + check status after every wipe
- [Android boot experiments trip rescue](android_boot_experiments_rescue_party.md) - one slot at a time; never factory reset
- [husky factory partitions backup](husky_factory_partitions_backup.md) - re-dumped 2026-11-18 via `bridge part dump` into keys/<device>/partitions-2026-11-18/
- [Bridge: debug build for two devices](bridge_debug_for_two_devices.md) - target/debug bridge for FERROS_BUS; check `diag log`
- [Dev box network for device tests](devbox_network_for_phone_tests.md) - WiFi .156 not the DMX NIC; receiver sends first
- [gs-google reference tree](gs_google_reference_tree.md) - Pixel kernel source at /mnt/Harbor/ferros-ref; grep it
- [FP5 sovereignty test](fp5_sovereignty_test.md) - FP5 bricked on purpose; owner-level recoverability is a core value
