---
name: feedback-personal-settings-are-identity
description: 2026-12-11, a person's choice is the identity's by default and follows them to every device; never file it as "the owner's call"
metadata:
  type: feedback
---

A setting that is a person's choice (keyboard layout, appearance, sound rules, guards, helm, saved WiFi networks) belongs to the identity and reaches every device of theirs at attest. Device-only is the exception and needs a reason that is about that one device's hardware or risk (unlock at boot, allow unlocking, compass calibration, the made wallpaper).

**Why:** the owner, 2026-12-11, on learning these sat in the device's settings document: "holy miss. how did that shipwreck happen? We going to put a password and hide it from the user on the attest screen next?" and of the keyboard layout: "I dvorak ... That shit shows up on my new device? you think I'ma be thrilled?". docs/RESTORE-AUDIT.md had listed them on 2026-12-07 as "the owner's call" and nothing was built. (My reading: he sees a per-device personal setting as the same class of inherited mistake as a password.)

**How to apply:** a new setting starts as an identity fact kind with the device following it, the pattern of number base, language, time zone and do not disturb; do not ask him whether a personal preference should travel, ask only when it is truly about one device. See [[settings-identity-to-device-only]], [[identity-restores-the-device]].
