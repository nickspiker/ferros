---
name: feedback-pin-the-device-serial
description: every adb and fastboot call names its device; an unpinned call hit the Pixel 3a XL on 2026-12-11
metadata:
  type: feedback
---

Every adb or fastboot call I type by hand names the device it is for: `source tools/lib/devices.sh; device_pin husky` (it pins ANDROID_SERIAL and wraps fastboot), or `-s` with the serial read live. Never a bare `adb reboot bootloader` or `fastboot flash`.

**Why:** on 2026-12-11 the Pro was in Android but absent from `adb devices` (a stale adb server; `adb kill-server` brought it back), and my bare `adb reboot bootloader`, `fastboot flash boot_a` and `fastboot reboot` went to the Pixel 3a XL (bonito) attached to the same host. It was rebooted twice; its locked bootloader refused the flash, so nothing was written. An unlocked second device would have been flashed with husky's gate.

**How to apply:** prefer the scripts (tools/husky-cold.sh pins itself); when a device is missing from adb, restart the adb server before anything else; see [[bench-is-the-pro-only]].
