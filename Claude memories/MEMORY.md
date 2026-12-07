the memory for the ferros project is in the ferros project folder. ferros/CLAUDE MEMORY.md

## Rules and feedback
- [Public except keys and handles](public_except_keys_and_handles.md) - keys + handles never in any repo (memory IS the repo)
- [Secrets: canonical keys dir](secrets_canonical_keys_dir.md) - every secret in /mnt/Harbor/Code/keys only; never GitHub
- [Feedback: AVB key freedom](feedback_avb_key_freedom.md) - use keys/avb.vsf freely while it stays VSF in Code/keys
- [Feedback: no attribution](feedback_no_attribution.md) - "Built with Claude <version>" (e.g. Opus 5.5); never Co-Authored-By or authorship claims
- [Feedback: commit every good point](feedback_commit_every_good_point.md) - commit + push each verified step; own hunks only
- [Feedback: reload the Pro freely](feedback_pro_reload_freely.md) - reloads/restarts/stores need no ask; unplugged = hands off
- [Feedback: no driver restart under a holder](feedback_no_driver_restart_under_a_holder.md) - a restart kills the holder's stream (Lumis died, 2026-12-04); check the log's camera on/off + arcs first; a store alone is safe
- [Pro and 8a unlock at boot](pro_unlocks_at_boot.md) - since 2026-11-17 no handle after reloads/flashes on either; Pro overnight flashes OK
- [The Pro is production since 2026-12-05](pro_is_production_2026_12_06.md) - locked signed release Zil on USB 5-4; no dev diag/stow; `ferros send` + the owner's tap; one USB user; ask the ferros release session first
- [Feedback: Harbor tmp is scratch](feedback_harbor_tmp_is_scratch.md) - owner clears it at will; agents build in scratchpads; device data in keys/<device>/
- [Feedback: deploy sites freely](feedback_deploy_sites_ok.md) - fgtw.org, passless.org, ferros.org deploys need no go; keys/handles rules hold
- [Feedback: don't SSH](feedback_no_ssh.md) + [no Google connectors](feedback_no_google_connectors.md) - never SSH into another machine unless told; ignore Google auth notices
- [Feedback: lock prep, never the lock](feedback_lock_prep_not_lock.md) - never run `fastboot flashing lock`; no risk unattended
- [Cellular bring-up authorized](cellular_start_authorized.md) - bring up any radio stack; never place a call/SMS/911 myself
- [Feedback: an identity belongs to a person](feedback_identity_belongs_to_a_person.md) - ask whose device + identity first
- [Feedback: a handle is not a password](feedback_handle_not_password.md) - never mask a handle; minting asks twice, visibly
- [Threat model: harm, not observation](threat_model_harm_not_observation.md) - design against harm and swaps, not watchers
- [Feedback: a fixed size needs a proof](feedback_fixed_size_needs_proof.md) - no-ceilings = no fixed size without a proof it never binds (u16 hit ids, u16 TCP handle)
- [Feedback: console single reader](feedback_console_single_reader.md) - the diag console drains; one reader at a time; a stow relaunches a kist behind the deck
- [Feedback: measure before fixing](feedback_measure_before_fixing.md) - surface diagnostics first; never fix from a theory
- [Feedback: single egg rule](feedback_single_egg_rule.md) - critical inputs (entropy) from several independent sources
- [Feedback: NO TIMERS](feedback_no_animations.md) - no waits/delays (dev Ready? 1 s only); post-lift motion = shown-frame physics
- [Feedback: no polling](feedback_no_polling.md) - push or doorbell; a timer only for a proven real deadline
- [Feedback: stage agents, keep the bench used](feedback_keep_devices_busy.md) - one staged job per device, few agents, no overlapping edits, no helpers; but never idle a set-up device for hours
- [Feedback: one straight line](feedback_one_line.md) - every repo: one branch, one line, one checkout (/mnt/Harbor/Code/ferros on forge, kept current); no worktrees; git lock
- [Feedback: Python, run not commit](feedback_python_run_not_commit.md) - run Python locally as a tool freely; never commit it (python-guard)
- [Feedback: no needless writes](feedback_no_needless_writes.md) - destroy = destroy keys (renew device secret), never delete/overwrite sealed data; "sand on a beach"
- [Feedback: stop is immediate](feedback_stop_is_immediate.md) - stopping an app or puck is OP_STOP at once; no close message, no grace, no shutdown
- [Feedback: hot paths branchless, bit tricks](feedback_hot_paths_branchless_bits.md) - one branchless path; owner picks
- [Feedback: cache the page buffer](feedback_cache_page_buffer.md) - 2026-12-05: a page drawn once, moved by the GPU; live parts in their own layers
- [Feedback: GPU final compose](feedback_gpu_final_compose.md) - 2026-12-05: ALL of the final compose on the GPU; CPU layers fine, CPU never in the final path
- [Feedback: darkness space](feedback_darkness_space.md) - alpha + premultiplied darkness, front to back `under` only
- [Feedback: painter's needs a proof](feedback_painters_needs_proof.md) - any last-writer-wins write (pixels or hits) needs WHY/PROOF, else front to back
- [Feedback: VSF RGB only](feedback_vsf_rgb_only.md) - no sRGB/OKLab/709; photopic match via VSF's LMS function
- [Feedback: English internal labels](feedback_english_internal_labels.md) - every schema name, kind description and hashed phrasing in English; VSF's spec is yet to say so
- [Feedback: no web encodings](feedback_no_web_encodings.md) - no base64/JSON ferros-side; sole exception the eSIM SGP.22 client
- [Feedback: VSF not for framing](feedback_vsf_not_for_framing.md) - encrypted transport frames lean; VSF for control + the assembled payload
- [Feedback: no em dashes](feedback_no_em_dashes.md) + [short spellings](feedback_short_spellings.md) - never em dashes in wire text or VSF `a`; thru, altho, thruout
- [Feedback: no manual line wraps](feedback_no_line_wraps.md) + [count from zero](feedback_count_from_zero.md) - one sentence per line in comments (gate enforces); every numbered thing starts at 0
- [Feedback: number format](feedback_number_format.md) + [dozenal versioning](feedback_versioning.md) - G# hex, A# decimal, never 0x; versions Zil(0) Zila(1) Zilor(2) Ter(3)
- [Feedback: device, not phone](feedback_device_not_phone.md) - say "device"; ferros places no calls
- [Feedback: Photon is the full app](feedback_photon_is_the_full_app.md) - one Photon everywhere (std/photon); no stripped copy
- [Feedback: Photon cfg keeps Android](feedback_photon_cfg_keep_android.md) - twin cfgs go ABOVE the original's attributes
- [Feedback: vsf concurrent edits](feedback_vsf_concurrent_edits.md) - a vsf build break = wait or message; never touch, never pin
- [Feedback: check published before a bump](feedback_check_published_before_bump.md) - unpublished versions absorb changes
- [Feedback: never edit a running script](feedback_never_edit_running_script.md) - bash reads incrementally; fix a copy or stop it first
- [Feedback: perl pipe delimiter](feedback_perl_pipe_delimiter.md) - never perl s|..| on text with pipes; Edit tool or s{..}{..}
- [Feedback: GPU mark not bit-exact](feedback_gpu_mark_not_bit_exact.md) - "looks the same" is the bar; don't invent invariants
- [Feedback: the jump is a killswitch](feedback_jump_is_killswitch.md) - never adopt what Android started; crowbar it
- [Feedback: killswitch needs IRQs unmasked](feedback_killswitch_irq_mask.md) - every return into the kernel unmasks; DAIF G#340
- [Feedback: FGTW is devices first](feedback_fgtw_devices_first.md) - device to device first; fgtw.org is bootstrap only
- [Feedback: reservation proof is memblock](feedback_reservation_proof_is_memblock.md) - a DT reserved node proves nothing
- [Feedback: oracle capture integrity](feedback_oracle_capture_integrity.md) - pstore captures lose bytes; check before replaying
- [Feedback: USB port wedge](feedback_usb_port_wedge.md) - -71 storm = host port gave up (usb-kick.sh); silent = TCPC switch G#93
- [Feedback: boot read path](feedback_boot_read_path.md) - happy-path boot is UFS reads only; the SD mirror only on hash failure
- [Feedback: nested cargo alias](feedback_nested_cargo_alias.md) - a farm under the ferros tree joins both configs' `el0` aliases; spell the build out, inject by `input --save` + spawn

## Vocabulary
- [ferros vocabulary](ferros_vocabulary.md) - photon, beam, kist, stow, puck, the deck (Deck/Back), the hold, pandok, GPS
- [Owner decision: TMD3719 direct](owner_decision_tmd3719_direct.md) - 2026-12-05: not Google's AoC driver (IR kept for proximity, wideband clipped, gain hunting); ferros drives the chip over its bus
- [Front sensor state 2026-12-05](front_sensor_state_2026_12_05.md) - ferros drives the TMD3719, two windows a frame, the two-piece estimate live within 0.004 of the meter, Cal keeps captures in the vault; open items listed
- [Front sensor calibration plan](front_sensor_calibration_plan.md) - 2026-12-03: Sekonic truth, tungsten for IR, RGB panels for the matrix, Cal kist captures, later the per-pixel panel leak map
- [Display frame costs](display_frame_costs.md) - 2026-12-03: full scene ~40 ms, a puck box 2 to 5 ms, a region call 11 to 28 ms, a pan a shift; the deck idles at 9 to 10 fps with pucks
- [Pucks draw squares](pucks_draw_squares.md) - on the 8a; deck = settings, kists, pucks only (display widgets deleted); basecalc dial
- [Deck loading pie](deck_loading_pie.md) - loading kists/pucks: blue download, green verify, red final, pie sweeps multiplied by the icon
- [Deck: Back is undo](deck_back_is_undo.md) - 2026-12-04: Back reverses the last gesture (move, turn, zoom, pack), Again redoes; one step
- [Deck packs into the screen](deck_pack_into_screen.md) - jammed pack touching all sides by compression + pressure; halve the distance each frame; after the GPU queue fix

## Owner decisions and design
- [Owner decisions 2026-11-19](owner_decisions_2026_11_19.md) - approved: RAW video first, heat any method, GPU fence + host Mesa; NOT approved: gnss/fgtw fetch, camera cap, A510s, gain floor, motion right
- [Owner decisions 2026-11-21 night](owner_decisions_2026_11_21_night.md) - GPU + hardware after a jump; build GPU compose now; promo Photon (Opsin in) + Lumis (RAW, 4 cams)
- [Owner decisions 2026-11-22](owner_decisions_2026_11_22.md) - flush per commit; 3a key adopted; cam power stays in kernel; slide 1/24; full-range focus; Mahere GUI free rein
- [Brand thesis](brand_thesis.md) - money = "control people"; we advertise to ourselves, nobody buys the data, nobody to call but you; your utility, your OS
- [Owner decisions 2026-12-04, installer](owner_decisions_2026_12_04_installer.md) - Google factory image as the base, ferros key + boot, carve, ship locked; Allow unlocking behind attest; an unlock = a new device
- [Owner decisions 2026-11-23](owner_decisions_2026_11_23.md) - founding rules; storage to his specs; NO-CEILINGS all yes; the Pro's data disposable
- [Owner directions 2026-10-27](owner_directions_2026_10_27.md) - windows, arcs, drivers out, attest at boot, HashMap rule
- [No baked apps](no_baked_apps.md) - one built-in circle (settings); no identity = no way past attest
- [ferros attest is OS-level](ferros_attest_os_level.md) - payloads/ahau at boot; ira unlocks drivers, identity the rest
- [Attest to approve settings](attest_to_approve_settings.md) - protective settings lock + approve on ahau itself; debatable ones get a "require attest" guard
- [Identity not on disk by default](identity_not_on_disk_default.md) - handle typed each boot, roots in RAM; opt-in unlock at boot
- [Identity roots survive a crash](identity_roots_survive_crash.md) - a restarted fgtw gets the roots back from the kernel; only a reboot loses them (not built yet)
- [Person keys at attest](person_keys_at_attest.md) - random key from the space, opened from the local copy at the bind; kernel-only
- [Auth flow decisions](auth_flow_decisions.md) - device vs identity vault classes; pairings follow the identity
- [Identity restores the device](identity_restores_the_device.md) - attest syncs roster, answers, layout; capsules refetched
- [Settings flow identity to device only](settings_identity_to_device_only.md) - never device to identity; settings are spec VSF
- [Permissions asked once, ever](permissions_asked_once.md) - per person, per kist, per permission; travels to all devices
- [People vs devices split](people_not_devices_split.md) - a contact is a person with a fleet of device keys
- [Device add rules](fleet_add_needs_open.md) - Fleet page passive until "bind new device" + an approve on attest; then NFC, else BLE Add; words only behind "not in range"
- [Storage: seed runs, all else in the vault](storage_seed_only_fixed.md) - the seed is the only fixed thing and must run; everything in the vault (rotates, levels); RAW video one-copy unverified write only
- [Vault: flush per commit](vault_flush_per_commit.md) - every commit flushes the UFS cache before Ok; Ok carries copies (2, or 1 degraded)

- [Present stage on the GPU](present_stage_on_gpu.md) - 2026-12-04: apps render G2t16 only; the GPU present does adaptation, ODT, power law, dither per frame; the app-side bake goes
- [Ambient display modes](ambient_display_modes.md) - 2026-12-04: absolute, ambient white point, white point + brightness (paper); newest sample per frame; C1 taper to E in the dark and under high IR
- [Attest screen drawer is a preference](attest_screen_drawer_preference.md) - 2026-12-04: Helm section, switch per item before attest; brightness + torch on, radios off; guarded, travels with the identity
- [Privacy indicators decided](privacy_indicators_decided.md) - beads round the camera, permissions circle replaces full screen in the quick row, tap opens the page; mic gets its own right
- [SELF and the rotation](self_fact_identity_profile.md) - name/avatar in the identity space (SELF), kists publish under their alias; readers built, speakers wait for the owner

## Identity and keys
- [identity_seed is handle-derived](identity_seed_is_handle_derived.md) - fast BLAKE3 of the handle: identity keys forgeable by handle-knowers; profile chain op blocked on a real root
- [ira is a brand not a credential](ira_is_brand_not_credential.md) - theft handled by fleet-key wraps + lock/shrink
- [ira entropy = unforgeability](ira_entropy_is_unforgeability.md) - forgery resistance, not secrecy; Google-visible OK
- [ira: network owns assignment](ira_network_owns_assignment.md) - two secret classes (ira / wairua); fleet holds ira to handle
- [ira entropy sources (husky)](ira_entropy_sources_husky.md) - per-die sources + addresses; docs/IRA-ENTROPY-SOURCES.md
- [Keys in registers](keys_in_registers.md) - ira + wairua only in CPU registers; those registers are taken; lift rules
- [AVB signed, unlocked](avb_signed_unlocked.md) - owner-key signed gate, avb_ret=OK both slots; A/B fallback proven
- [ANDROID_ID userkey seed](android_id_userkey_seed.md) - SSAID userkey seeds ANDROID_ID; backup in keys/, restore steps

- [IP portfolio](ip_portfolio.md) - the patents (numbers, dates, 2027 deadlines, record locations) and the three-entity sketch for Jon

## Sub-indexes (read the one for the area you work in)
- [ferros subsystem designs](index_design.md) - sensors, kists, display, input, radios, cellular, GPU, Android/hv, storage internals, FGTW org, tools
- [Project state and traps](index_traps.md) - process model, SMP, power, std, capsules, GPU, hv jump, modem, GPS, camera, touch, DPU
- [Devices and hardware](index_devices.md) - husky + akita boot/flash/UFS, handoff oracle, pKVM, backups, bridge, dev box network, FP5
- [PIPE, the owner's FPGA TRNG](index_pipe.md) - comms, line code, handshake, PT stack, states, ring health
- [Pending Pro work 2026-11-29](pending_pro_work_2026_11_29.md) - stows (pad, Toddler draw, pie timer, Photon v160), the launch flight tap, the kiststart kit; delete once done
