---
name: owner-decisions-2026-12-04-installer
description: Owner decisions 2026-12-04 on the installer: fetch Google's factory image for the board from Google (never hosted by us), flash the known base, then the ferros key and boot image, carve thru the install door, ship fully locked (the lock request after a typed yes, confirmed on the phone); "Allow unlocking" in Security behind attest; an unlock makes a new device (the device secret dies with userdata); no DJI line, words simple
metadata:
  type: project
---

Owner, 2026-12-04, on the installer (docs/FLASHER.md, tools/flash, tools/flash-gui):
- **The base comes from Google.** The installer pulls the factory image for the detected board and the validated build from Google's own download, never hosted by us, flashes its bootloader, radio and vendor partitions so every installed device is the same whatever Android it came from, then the ferros AVB key into the custom key slot and the signed ferros boot image on both slots, then the carve thru the install door. "Modify" is re-signing the verified-boot metadata to the ferros key and dropping what ferros never boots. ("Yes, that was my intent.")
- **Ships fully locked.** The lock is a fastboot command from the computer, sent after a typed yes and confirmed by the person on the phone's screen; the bootloader menu has no lock entry of its own. (The bench rule stands for agents: never run `fastboot flashing lock` on the owner's devices.)
- **"Allow unlocking" in Security**, behind an approve on the attest screen: the OEM-unlocking flag the bootloader reads is the OS's to write, so a locked ferros device needs the switch or it can never be unlocked again.
- **After an unlock**: userdata's wipe takes the device-only secret, so the vault's sealed data is sand by design; ferros boots as a new device, fresh vault, attest, the identity restores the rest; the installer meets it as "already running ferros, unlocked" and offers the reinstall or the signed-only update instead of stopping.
- **Words**: simple; the DJI goggles line is gone ("most of them are techey enough, they just want the clean flashey tool"; "they can google it or ask you").
- **In Android first**: USB debugging and OEM unlocking on (Developer options), then adb reads the version, build, board, lock and OEM-unlock state and reboots to the bootloader; the Settings path is the same on Android 14 to 16 for Pixels; carrier lock and "no internet since setup" grey the switch and are said.

**Why:** a deterministic base is what lets one validated ferros build serve every device; locked is the product; the unlock path exists so the device stays the person's.
**How to apply:** build order: the install door (kernel), then the installer's door client (backup, carve, store, checks), then the factory image fetch and base flash, then the lock request, then "Allow unlocking". See [[front-sensor-calibration-plan]] for the bench's other thread that day.

**The first real run is Jeff's (owner, 2026-12-04):** Jeff volunteered his time and has a Pixel 8a, a dedicated device for the project with nothing on it to lose (so it can take the locked tests too, the flag-cleared lock after Rescue Mode is proven on it); he will be the only person going to ferros.org and running the installer at first, and he can talk to the owner. So akita is the first target end to end, every step proven on the owner's 8a the day before, the words short, the run on a call, the report's name quoted back. His identity, attest and pairing are his own on his device. To find out: his computer's OS (Windows has the driver step) and whether his 8a is carrier-locked (greys OEM unlocking). The pairing-words repeat he saw is still open.
