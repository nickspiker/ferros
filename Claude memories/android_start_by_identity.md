---
name: android-start-by-identity
description: "Android keeps its own Google identity; Android starts only when the attested identity chose it, one time, by a ferros-controlled reboot; the standing \"start into\" setting was removed 2026-12-12"
metadata:
  node_type: memory
  type: project
  originSessionId: 434f1d40-b023-4c88-80b3-11913c5cd18f
  modified: 2026-11-21T20:56:14.425Z
---

Owner, 2026-11-21, asked whether the hv should hold the ira and wairua under Android so both OSes share one machine identity: "Since the long term goal is to not Android, maybe we keep the plate and papers since it would match if ferros was not installed. Not opposed to triggering a reboot to enter Android as long as ferros controls it, i.e. Android cannot be started unless the attested identity chose to start it."

**Decided:**
- Android keeps Google's own device identity and attestation (the "plate and papers"), exactly as it would look without ferros installed. No ira or wairua under Android; the hv holds no keys for it.
- Android starts only by ferros's hand: a reboot into Android that ferros triggers (ANDROID_ONCE), and only when the attested identity chose it. No gate key, bootloader path or Android reboot may start Android on its own.
- A default-boot setting ("start into ferros / Android") counts as the identity's standing choice: ferros boots, attests, then reboots into Android. Asked by the owner the same day: "a setting in the ferros settings page to set the default boot path, would be nice if you wanted to stay on Android for a while".

**Still binding from 2026-11-01** ([[android_behind_attestation]]): turning on the Android-only-by-identity mode for a person needs the disclaimer and typed confirmation first (it costs emergency calling without the handle).

**How to apply:** remove every production path that starts Android without the attested identity (the gate itself is development-only, below; `diag android` without a present identity, the 8a's separate slot a, which reboots into itself). The hv must hide the ANDROID_ONCE flag from Linux so Android cannot set its own next boot.

Related: [[ferros_attest_os_level]], [[hv_chords_decided]], [[ufs_firewall_decided]].

**The dev gate (owner, same day):** "the 1s boot select override only exists on dev builds, which should stay if possible, but then of course be set to Android, if the user chose, or ferros. When we do a production build, that screen will go away completely and be flagged out."
- Development builds keep the gate's 1 s boot select and its override (volume down Android, volume up hold); its auto-press default follows the person's "Start into" setting.
- Production builds have no gate screen at all (compiled out): straight to ferros, attest, then Android only by the identity's choice.

**Superseded in part, 2026-12-12 (owner):** "since it's a dev build, I'd just remove the boot into android by default entirely so when you want to it's a one time gig. ferros should always be default. production builds don't even ship with it and we really only use it for bringup captures and a few random apps that I need, mostly Chrome."
- The "Start into" setting, its guard (guard 1; guards 0 and 2 keep their numbers) and its launch at the first attest are removed (forge 6481feda). Every boot ends in ferros; Android is a one-time act ("start Android now", `diag android`), still only for an attested person.
- The gate's 1 s boot select has been gone from ordinary development builds since hv 8a18f9a5 (2026-12-03); only FERROS_GATE_CHOOSER=1 builds show it. The way back from Android without ADB is the hv chord (power + volume up), which needs a gate built with FERROS_HV_CORE=1; the Pro's slots carry one since 2026-12-12.
- How to apply: never propose a standing boot-into-Android choice again; do not answer gate questions from this note's older paragraphs.

**Correction, owner 2026-12-12:** "If you type your handle and press attest I NEVER FUCKING SAID THEN LAUNCH ANDROID!!!" The line above that a default-boot setting means "ferros boots, attests, then reboots into Android" was a session's own reading of his words, not his decision, and it stranded him in Android for two days (no chooser, no ADB, the hv chord hung).
- An attest is an attest. Typing the handle and pressing attest never launches Android, never restarts the device, never does anything but attest. Android starts only from an explicit act made after it ("start Android now").
- Never build a consequence onto attest that the owner did not state in those words; bring it to him first.
- Any path that leaves ferros must have a proven way back that needs no cable, tried on the device, before it ships.

**THE RULE, owner 2026-12-12 (replaces everything above about how Android starts):** "I asked and it was a terrible idea and got debotcherized. ONE way to launch android, you MUST be on a dev build AND must ALREADY be attested!!! From the ferros settings ONLY! Which then rebots with a ONE TIME BOOT TO ANDROID FLAG WITH ZERO SECOND ATTESTATION EVER!!!"
- One way in: "start Android now" in the ferros settings, on a development build, by a person already attested.
- It sets the one-time flag (ANDROID_ONCE) and restarts; the gate goes straight to Android, once. No attest screen on the way, ever.
- No other way: no standing setting, no diag verb, no power switch, no chooser key, nothing over the cable. A production build has none at all.
- The next boot after Android is ferros.
- Amended the same hour (owner: "With the cable is fine too, you need a way to get into Android if needed."): `diag android` over the cable stays as a second way, under the same rule (development build, already attested, one-time flag, no attest on the way).
