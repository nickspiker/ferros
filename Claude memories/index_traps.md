---
name: index-traps
description: Sub-index: ferros project state and traps (process model, X3/SMP, sched, power, std target, capsules, fluor, GPU, hv jump, modem, GPS, NFC/BT, AoC, camera, touch, DPU, Opsin)
metadata:
  type: reference
---

- [ferros process model on husky](ferros_process_model_husky.md) - VHE, EL0 arcs, capability IPC, capsules; x27/x28 reserved
- [Sandbox state 2026-11-03](sandbox_state_2026_11_03.md) - fixed/ring/exact + BTI built; check capsule sections, many are native
- [Vault absent after reboot = scope skew](vault_absent_after_reboot_scope_skew.md) - RAM kernel's scope moved it; flashed kernel can't see it
- [Payload stack on .bss (fixed)](payload_stack_on_bss.md) - payloads need ferros_sys::entry! header; re-store capsules first
- [Kernel out: moves](kernel_out_moves.md) - USB, touch, sensors, amp as processes; pattern, traps, owner decisions pending
- [Kernel on the X3](kernel_on_x3.md) - kernel hops to the Cortex-X3; copy every per-core EL2 register; FERROS_X3=0
- [SMP first cut](smp_first_cut.md) - X3 kernel + render, A715 workers; tlbi-is; per-core state by Aff1
- [eret race: IRQs masked around eret](eret_race_irqs_masked.md) - every eret sequence with IRQs masked; `diag core <k>`
- [sched trace + past-deadline spin](sched_trace_and_past_deadline_spin.md) - diag sched; stack overflow checks (canary)
- [PMU timing: pin to the X3](pmu_timing_pin_x3.md) - pin, sleep 1 ms, report cycles/us and the clock
- [Power profile traps](power_profile_traps.md) - `diag power start`; DVFS inside zuma-cpu.dtsi floors; ODPM quirks; the X3's sev storm (doze), the busy lift
- [std target](std_target_status.md) - Rust std on ferros: target JSON + ferros_rt + forked std; Photon runs
- [std apps miss ferros_rt changes](std_rebuild_ferros_rt.md) - delete the app's ferros-rt fingerprints before rebuilding
- [Masked capsule needs a seal](masked_capsule_needs_seal.md) - after store put of a masked payload run `bridge seal` per device
- [capsule arg order](capsule_arg_order.md) - `bridge capsule <in> <out>` first, flags after, or the old capsule ships
- [fluor pixel depth](fluor_pixel_depth.md) - fluor generic over Argb8/G2t16; display takes G2t16 natively
- [Baked present](baked_present.md) - colours baked into panel codes; the present is dither + pack, 1.17 cycles a pixel
- [GPU online](gpu_online.md) - Mali-G715 CSF (payloads/gpu), Valhall compute, coherency; traps
- [hv jump to ferros](hv_jump_to_ferros.md) - freeze Android, fresh ferros on the hv core; high bank taken after a jump (tripwire clean); ETE reads stall
- [Stored capsules need the flashed kernel](stored_capsules_need_flashed_kernel.md) - capsules stored under a RAM kernel break cold boots + jumps until that kernel is flashed
- [f2fs roll-forward after a jump](f2fs_rollforward_after_jump.md) - Android data newer only in the node chain; `diag part f2fs`
- [Modem: registration, IP, driver](modem_uecap_registration.md) - Verizon LTE/NR + IP under ferros; uecap file service blocker
- [GPS fix via on-chip engine](gps_onchip_fix.md) - BCM4776's own engine via a replayed gpsd session; indoor fix 2026-11-19; the 82 81 windows are LNAV ephemerides
- [akita KEPLER GNSS](akita_kepler_gnss.md) - CHPP over spi_21 in PIO, BETP in handle G#10; firmware load needs a cold power-on capture
- [NFC + BT drivers](husky_radios_nfc_bt.md) - nfc/bt processes; WiFi turns BT off before cycling WL_REG_ON; BT off must drive its pins (a reload wedged WiFi)
- [AoC + USF under ferros](aoc_start_needs_trusty.md) - sensors via Trusty-started AoC, rails, registry scripts with board CDT
- [husky camera bring-up](husky_camera_bringup.md) - main streams in the driver; ultrawide built in (untested); front/tele: LV buck guess; traps
- [Kernel lock and device threads](kernel_lock_device_threads.md) - diag lock/dev; dev first/follow/core; what kills 96 fps streams; lock fixes
- [husky touch bring-up](husky_touch_bringup.md) - FTM5 cold: scan-mode two writes, event nibble, burst drain
- [HK3 emission duty is the panel's](hk3_emission_duty_is_panel.md) - full duty down to DBV ~1246; ferros dims in pixels
- [DPU power + secure registers](dpu_power_secure_registers.md) - `diag dpu`; never touch secure zero words (EL3 poison)
- [Opsin recordings on Harbor](opsin_recordings_on_harbor.md) - /mnt/Harbor/Videos/opsin; Code/transcribe + MOV audio recovery tools
