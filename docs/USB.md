# USB out of the kernel

The USB device controller (DWC3 on HSI0) and Photon Transport, the bridge's link, move from the kernel into a process (owner, 2026-10-31). Two reasons:
- **The kernel goal:** the kernel keeps only what a kernel must, plus the killswitch.
- **Throughput:** the data path is being rewritten anyway, from one 512-byte buffer re-armed per packet to a ring of large buffers woken by the controller's interrupt.

## Development flow

- **Boot:** dev builds go to ferros by themselves 1 s after the Ready? gate, so the gate never needs the host.
- **Android:** `diag android` (set the flag, reboot), over the process's link.
- **Later:** handing straight to Android without a reboot is a separate piece of work (booting Linux from ferros).
- **Recovery:** while the driver settles, recovery does not depend on it. The killswitch, fastboot and reflashing slot b all work without ferros's USB.

## Steps

1. **[done, 7d1fb9e] DMA memory supplied by the owner.** `ferros_hal::usb` takes its DMA memory as one `UsbMem` block its owner hands over (`set_usb_mem`), instead of fixed statics.
   - It does no cache maintenance: the block is non-cacheable, and the instructions trap at EL0.
   - `ep_cmd` issues a store barrier before every endpoint command, and `poll_event` a load barrier after the event count. Without them, bulk IN wedged after 442 transfers.
2. **[done] The grants:**
   - `usb-regs`: the controller's registers mapped for EL0, its 2 MiB block in a new level-2 table for the first GiB (`cachemap.rs` `USB_REGS`, `L2_LO`).
   - `usb-dma`: non-cacheable EL0 memory (`USB_DMA`): 2 MiB at G#8B20_0000 at first, 8 MiB at G#8B80_0000 since step 4.
   - `usb-dwc3`: the controller's interrupt, INTID 434.
   - Verified with `payloads/usb p`: GSNPSID read at EL0 (G#33313130, "3110"), a DMA word written and read back.
3. **[done] The kernel's PT commands behind an endpoint** (`ptlink.rs`, `SYS_PT` 25, the `--pt` grant). The process hands each assembled command to the kernel and gets the raw reply; the kernel runs the same dispatch its own USB feeds (`service.rs` `run`, now at the end of each pass).
   - Op 0 hands a command over (up to 1 MiB on the heap; up to 6 MiB in the PT receive region, only while the process owns the controller). Op 1 takes the reply from an offset: its full length, bit 32 set when the command waits to act, bit 33 when it gave no reply at all (as the kernel's own USB gives none after a reload or reboot), NOTHING while it runs.
   - Reload, reboot and `diag android` are "reply, then act": they answer first, and act when the process hands the same command over again with op 3, after its reply has gone out.
   - The `usb` power switch hands the controller over. On: the kernel stops touching DWC3, closes the Type-C USB switch, brings the eUSB2 PHY up again (the host sees the kernel's device leave) and opens the DMA path. Off: the kernel re-initialises its own USB on the next pass. A process named `usb` gone while it holds the controller is noticed within 4 s, and the kernel takes it back the same way.
   - DIAG: `KERNEL_USB` (1 the kernel drives the controller, 0 the process), `PT_PROC_CMDS`.
   - Verified on a hot-reloaded kernel (`payloads/usb` inputs `d`, `h`, `k`): a `diag` through the endpoint, 3,671 bytes back in 2.1 ms; the controller taken for 2 s and given back, the device back on the bus about 2 s later; taken by a process that then exited, reclaimed in the same pass; the kernel's own PT unchanged (2 MiB vault round trip byte-exact, 0.7 s each way; reload to the next generation).
4. **`payloads/usb`** (input `s`). First cut done: the process takes the controller (`power usb on`), resets and runs it with `ferros_hal::usb` unchanged (no allocator; the module no longer needs one), and serves PT. Each command is assembled in its DMA area and handed to the kernel by address (`SYS_PT` takes `DMA_ADDR | address` inside a DMA region the caller holds; an arc offset cannot name memory outside the arc). Reload and reboot act after the COMPLETE is out. While it settles, the process gives the controller back when the host never configures it (four tries), when the kernel refuses a command, or when a reply takes over 16 s. Verified: DIAG through it (`KERNEL_USB=0`); a 2 MiB vault round trip byte-exact, put 1.5 s and get 4.4 s (one 512-byte packet a pass, a sleep while the endpoint is busy); a kernel reload through it, back to kernel USB at the next generation.
   - **[done] Runs.** After a SPEC is acknowledged, the OUT endpoint is armed for up to 1024 packets at once, straight into one of two 512 KiB run buffers (the next run fills while the last is decoded) (`ferros_hal::usb` `bulk_out_arm_at`). Replies go out the same way (`bulk_in_send_at`). The bridge writes and reads 1 MiB per bulk transfer (`RUN_BYTES`); the kernel's own USB takes the same transfers a packet at a time.
   - **[done] Cached command area.** Measured per phase (the driver writes a console line per large command): decoding straight out of non-cacheable memory cost 2.2 s of CPU per 2 MiB. Now only the controller's block and the run buffer stay non-cacheable (`USB_DMA_NC`, 2 MiB), the command area is cached, and each packet moves between the run buffer and the stack 16 bytes a load.
   - **Then** (before the host fixes below): a 2 MiB vault round trip, byte-exact.

     | | Process USB | Kernel USB |
     |---|---|---|
     | put | 0.64 s (wire 238 ms; the kernel's seal and write 266 ms) | 0.56 s |
     | get | 0.43 s (reply out 239 ms) | 0.78 s |

     About 8.8 MB/s each way on the wire; the CPU's share is 30-45 ms.
   - **[done] The 8.8 MB/s ceiling was the host.** Ruled out first:
     - the CPU;
     - the FIFOs: GTXFIFOSIZ1 G#253 and GRXFIFOSIZ0 G#209 words, about 9 packets each;
     - the bus bursts: GSBUSCFG0 G#2222_0001, undefined-length INCR.

     What it was, measured one change at a time on 2 MiB each way:

     | Change | In | Out |
     |---|---|---|
     | Before | 271 ms | 239 ms |
     | The bridge keeps four 128 KiB transfers in flight (usb.rs `send_queued`, `recv_queued`) | 271 ms | 107 ms |
     | The driver arms the next 512 KiB run in a second buffer before decoding the last | 240 ms | 107 ms |
     | BLAKE3 and `ferros_cable` built for speed in the bridge's dev builds (Cargo.toml) | 100 ms | 108 ms |

     About 20 MB/s each way. A 2 MiB vault round trip was then put 0.38 s (the kernel's seal and write 265 ms of it) and get 0.19 s; the kernel's own USB took 0.56 s and 0.78 s.
   - **[done] The clocks.**
     - The driver's 78 ms of CPU per 2 MiB received was the rest clock: the kernel's clock policy counted only its own PT transfers as activity, so the workers sat at 402 MHz (and stop when the screen is dark).
     - The driver now says a transfer is moving (`SYS_PT` op 2, `ptlink::MOVING_AT`) at each SPEC and each run, and the policy counts it.
     - Before that, 64-byte vector loads for the non-cacheable copies took the CPU only from 78 to 72 ms. The USB DMA is not cache-coherent here (no `dma-coherent` in zuma's device tree), so the run buffers stay non-cacheable.

     | Measured on 2 MiB | Before | After |
     |---|---|---|
     | In | 99 ms (CPU 72 ms) | 73 ms (CPU 28 ms) |
     | Out | 108 ms | 72 ms |
     | The kernel's vault write | 265-544 ms | 154 ms |

     About 29 MB/s each way. A vault round trip is now put 0.25 s and get 0.13 s.
   - **[done] init starts it.** It runs from the vault capsule `usb`, with init's slots 86-90 (registers, DMA, interrupt, PT commands, power), and `diag "restart usb"` starts it again. Slot b carries this kernel since 2026-10-31. A cold boot comes up with the process serving USB (`KERNEL_USB=0`), the kernel's own USB only until init starts it. The dev switch is the vault itself: with no `usb` capsule, the kernel keeps USB; a driver that fails gives the controller back.
   - **[done] Interrupt wake-ups.** With no event in a pass and no reply awaited, the driver acks the controller's line and waits on it (`irq_wait`, a quarter-second deadline for its own checks) instead of sleeping 122 µs at a time. Measured: 56-65 wake-ups by the interrupt over a 2 MiB round trip, a `diag` round trip 31 ms, the wire unchanged.
   - **The PHY stays behind the kernel's `usb` switch** (my call, 2026-10-31, for the owner to overrule). "The controller from cold" would mean the process bringing up the eUSB2 PHY itself. The PHY sits in the USBCON block (G#1110_0000), whose 2 MiB block also holds the USB SYSMMU (G#1104_0000) and the HSI0 S2MPU (G#1107_0000), the fences on what the controller may reach by DMA. Mapping it for the process would hand a driver its own fence. The Type-C switch and the repeater are on hsi2c_11 with the battery gauge (KERNEL-OUT.md decision 5). So the switch keeps the PHY, the switch and the DMA path, and the process does everything from the controller's registers up.
   - Hazard: a hot reload issued 8 s into a fresh boot left the new kernel hung with the kernel lock held by a worker core (PREV_NOTE_0 = 8). The same reload a minute later was fine. Not yet explained; probably the AoC/Trusty start still running.
5. **[done, 2026-11-01, with the owner present] Switch over.**
   - The kernel's USB is gone: its controller and its use of it in the service loop, the PT receive, the enumeration, stall and idle watchdogs, the gate's host answer (`bridge gate`), and the USB fields of the exit report and DIAG. The kernel keeps the `usb` switch (PHY, Type-C switch, DMA path, and dropping a command a dead driver left half-done) and the command endpoint.
   - **init's keepers** start the driver again: a thread per kept driver, started once init has started them all. Every 4 s, once the wait since the driver's last start has passed, `spawn_unique` starts it only if no process by that name is alive (`SYS_SPAWN` x2 bit 0, NOTHING when running). usb waits 4 s, doubling to 64; pcie1 waits 64 s, doubling to 1024. The WiFi keeper moved here from the kernel.
   - Three things found on the way:
     - **A reload never started init.** Home used to start when the host configured the kernel's USB; a reload has no button press. Home now starts a second after the press, or after the service starts.
     - **A keeper that asks the driver** would start a second WiFi driver beside one still waiting for its credential (alive, not serving yet). Hence `spawn_unique`.
     - **`CALL_LIVE` counted any holder of the receive right as a server.** init stays alive now and holds them all, so a live call to a dead driver waited forever (`ip` on `wlan` too). An endpoint now counts as served by the process that last received on it, while that process lives.
   - Verified:
     - a reload and a slot b cold boot with no kernel USB: init starts usb, touch and sensors as processes;
     - `diag "kill usb"`: the bridge is back within seconds;
     - 80 s with `pcie1` waiting for its credential: no second one started;
     - `diag "kill pcie1"`: back within 4 s.
   - Recovery without the bridge: the killswitch boots slot b again. (Volume down at the gate gave Android once until 2026-12-12; Android now starts only from the settings' Android page or by `diag android`, BOOT.md "The two ways into Android".)
   - Then the commands move out one at a time, the store first since it is already a clean bytes-to-bytes function.

## Offering a kist (2026-11-11)

The owner, 2026-11-11: "how do we install kists over USB? Can we make a standard method so the end user doesn't have to get them from the [catalog]", then "Just seems to me that we should just make a proper checked path and start using it", and "the proper term for installing a kist is stow".
The one PT capability that is no development door: `ferros.kist.offer` (ferros_cable `caps::OFFER`; its hash is blake3 of the name, as every capability's).
A production build answers it beside a reboot, a plain DIAG and the install door (FLASHER.md: its state, the update and the person's device log always, the rest while the device is not installed), because nothing it carries goes anywhere the person does not say Stow to on the glass (KISTS.md "Stowing").
Its states and reasons are ferros_kist `offer`, shared by the kernel, the stower, the map and the host tool.

| Op | Params | Answer |
|---|---|---|
| Write | [capsule's blake3 32][offset u64 LE][more u8][bytes] | [0] kept; or [status][words] |
| Exec | [capsule 32][length u64 LE], then nothing, or a `host_offer` document ("A computer the person admitted" below) | [0] offered; or [status][words] |
| Read | [capsule 32][the state last seen u8] | [state][why][flags], held |

- **Write** carries a part (at most `offer::PART`, 4 MiB, under the kernel's 6 MiB receive region) into the device's `capsules.` under the capsule's address, the bridge's part form of `store` underneath (a `VaultJob` put, now built into production too). Parts come in order from offset 0; a part at 0 starts the capsule afresh. A part that comes while a kist job holds the kernel's channel to the vault waits for it, its answer with it.
- **Exec** offers the capsule once its last part (more 0) ended at that length: the kernel keeps it (process.rs `OFFER`, one at a time) and rings the stower's offers' bell.
- **Read** answers at once when the state is not the one last seen, else holds the answer until the stower tells another state or `offer::HOLD_SECONDS` (8 s) pass, then answers it as it stands. WHY the lease: this USB driver gives up on a kernel reply after 16 s (payloads/usb `give_up`), and while it waits it asks the kernel for the reply on its own short sleep, as it does for every reply (the store's long puts too). The host asks again at once; it never waits on a timer of its own.
- **Statuses** (Write, Exec): 1 nobody present (the identity half of the vault is closed: attest first), 2 another offer is waiting on the person, 3 not as the protocol says (a part out of order, an offer not carried in whole), 4 no stower running (or the vault process not serving), anything else the vault's own (a store reply's status).
- **States** (Read): 0 offered, 1 checking, 2 asking (on the glass), 3 stowed, 4 refused (`why`, `offer::words`), 5 cancelled, 6 gone (another replaced it, the device restarted, or the person left: an offer not answered never outlives the person present). Flags bit 0: native code, unchecked (development builds only). Flags bit 1 (`offer::AUTO`, 2026-11-17), beside stowed: the device was in developer mode and stowed it without the person's tap once every check passed (KISTS.md "Stowing", auto-stow); such an offer never reaches asking.
- **The stower's side** is `SYS_OFFER` (41), for the holder of the Stow right alone: op 0 the offers' doorbell, op 1 take the offer not yet ended (a restarted stower takes it again), op 2 tell its state, op 3 the offer's signer (since 2026-12-09, "A computer the person admitted" below).
- **The host's side** is tools/ferros-send (`ferros send <capsule>`), on tools/ferros-link, the link the bridge uses too. It says each part as the device keeps it, then "offered", then each state, and at ASKING "waiting for the person to say Stow or Cancel on the device"; each line flushed as it is said. Since 2026-11-12 it ends there (exit 3) and lets the interface go, so the bridge and every other host tool reach the device while the person decides; `ferros sent <capsule>` is one Read with no state seen (`u8::MAX`), answered at once (KISTS.md "Stowing", step 6).
- **A killed send** (2026-11-12): the next host session starts with the session request (BRIDGE.md "Transport contract"), and the USB driver drops what the killed one left. A USB driver that ended with a command still with the kernel (its 16 s give-up) leaves the kernel's reply dropped too (ptlink.rs `epoch`), and the next process's command waits in the inbox until the last one's vault work is done, never meeting it on the kernel's one channel to the vault.
- **Where an offer stopped:** each stage is one line. The kernel's go to the flash log (`diag log`, kept across console reads): the first part come, carried in whole (with the last part's time), offered, the stower took it, each state the stower says, gone when the person left, each refusal with its words. Each part's time is on the console (a part waits for the vault, and the USB driver gives up on a reply at 16 s). The stower's on the console: read back and hashed, every egg checked, the kernel's check, waiting on the person, refused and why, a state the kernel no longer had. The map's: the offer reached the page (or did not read), the Kists page opened on it, or it waits for the app in front to go behind.
- **Measured on the Pro (2026-11-12):** Mahere's 51 MiB capsule went in as 13 parts in under 66 s (the dev `kist stow` of the same capsule took about a minute), the stower's check (read back, every egg, the kernel's native check) was done 1.5 s after the offer, and the host then read the state every 8 s for 15 minutes (the lease) without it changing: the offer waited on the person, whose screen never showed it (KISTS.md "Stowing", the first run).

## A computer the person admitted (built 2026-12-09; host tested; not run on a device)

The owner, 2026-12-09: "get that tap to stow thing gone so you can do it without me. Ideally proper thru photon transport".
A second PT capability that is no development door: `ferros.host` (ferros_cable `caps::HOST`). A production build answers it too, because nothing it carries does anything the person has not approved on the attest screen (KISTS.md "A signed offer").
Every byte of its parameters is the cable's: the kernel reads the admit only thru vsf's verified reader (ferros_kist::host `admit_check`) and takes a read's key only at exactly 32 bytes.

| Op | Params | Answer |
|---|---|---|
| Exec | [a `host_admit` document] | [0][0][words] the person is asked; [0][1][words] that key is admitted already; or [status][words] |
| Read | [the computer's Ed25519 key 32] | [0][challenge 32]; or [status][words] |

- **Exec** carries a complete VSF file: one section `host_admit` with the computer's name (ASCII, 1 to 64 printing characters), signed by the Ed25519 key its header names, at most 1024 bytes. The kernel verifies the signature, holds the key and name in RAM as the one admit pending, and asks the person (`HOST_ADMIT`, the key's first seven bytes its number). Nothing is admitted before the approve.
- **Read** gives the challenge for a signed offer, only to a key in the list: 32 bytes of the kernel's own randomness, the ONE challenge held in RAM until a signed offer takes it, another read replaces it, or the device restarts.
- **Statuses:** 1 nobody present (attest on the device first), 2 refused (words: not admitted, a signature that does not verify, a name not as above, another approve waiting), 3 not an op or a form of this capability.
- **The signed offer** itself rides `ferros.kist.offer`'s Exec: [capsule 32][length u64 LE][a `host_offer` document]. Status 5 is the document refused (words), and then nothing is offered, signed or not. With nothing after the length the offer is unsigned and goes as before.
- **The stower's side** is `SYS_OFFER` op 3, for the holder of the Stow right: one buffer of A#97 bytes (x2, its length x3), in the offer's capsule in its first 32, out the record. It answers 0 and writes [key 32][name length u8][name] when the offer was signed by a computer still in the list, 1 when its signer has been forgotten since, and NOTHING for an offer with no signature. A kernel from before this answers NOTHING too.
- **Flags bit 2** (`offer::HOST`) beside stowed or refused in the offer's state: the offer was signed by an admitted computer.
- **The host's side** is `ferros admit <name>` and `ferros send [--unsigned] <capsule>` (tools/ferros-send).
- **Each refusal is one line** on the flash log, beginning "admitted computers:" or "kist offer:".

## Long commands (2026-11-13)

Restowing Photon's 92 MB capsule on the 8a failed twice: its last part, whose put commits the whole value (and drops the value the same address held before), ran past this USB driver's 16 s while the vault was busy, and the driver gave the command up.
The 16 s is the driver's watchdog for a kernel that never answers, and no answer may depend on it: work that can outlive one window is answered while it goes on.

- **The lease:** a command whose vault job is still at work `held::LEASE_SECONDS` (8 s) after it came (a `store` command, an offered part, a part waiting for a kist job's channel) is answered `[held::STILL 6][words]`, and its job carries on in the kernel (service.rs `job_detached`; flash log "long command: still at work at its lease's end").
- **Its end:** the host then sends `ferros.pt.held` (ferros_cable `caps::HELD`), Read, no parameters. The kernel answers with the command's own answer once its job ends (kept for it when the job ends first), or holds the read until the job ends or another lease passes (`STILL` again, and the host asks again). With no command held it answers `[held::NOTHING 7]`. The flash log says when the work ended ("long command: its work ended A#n ms after it came").
- **No timer on the host and no polling:** each wait is a read the device holds and answers at the change; the lease is only the driver's own deadline. tools/ferros-link `pt::call_held` does it, for the bridge's `store` commands (`store put`, `kist stow`) and `ferros send`'s parts.
- **Meanwhile:** the kernel's one channel to the vault is the job's, so a `store` command or an offer's Write or Exec that comes before the host read its end is refused (status 3), and so is any large command while the job's put still reads its value from the kernel's 6 MiB command region (ptlink `hold_big`, `Payload::Refused`: never copied over it). Every other command is answered as ever. A command other than the held read lets a kept end go: the host moved on.
- **Production:** `ferros.pt.held` is open in a production build, beside a reboot, a plain DIAG and the offer: it tells only the end of the host's own last command, which an offer's part needs.
- **An older host** reads `STILL` as a failed command (status 6 and its words), as it read the driver's give-up before; a host from this commit on waits it out.
- **Measured on the 8a (2026-11-13, Photon's 91,739,949-byte capsule, the same address the vault already held, so the last part's put also drops the old value):** before, `ferros-bridge kist stow` sent 21 parts in about 0.6 s of kernel time each (one stalled 14.4 s), and the last part ran on for 46.5 s in the vault (the console's "vault: wrote" 46.5 s after it came); the USB driver gave it up at 16 s and the stow failed, the list never written. With this kernel (RAM-reloaded) the same stow ended in 71 s, exit 0: two commands answered STILL at 8 s (a part whose work took 16.1 s, the last part 39.6 s), each end read held, and Photon's entry written back with every answer (be you and people granted). `ferros send` of the same capsule: its last part 20.8 s, answered STILL at 8 s and its end read held, then offered, checked and asking the person in 38 s from the start (the offer then cancelled on the Deck).
- **Not a timer:** the lease is bookkeeping checked on the service loop's passes that run anyway (the event stream wakes it every 2.7 ms); nothing is armed for it. The kernel answers STILL again only when a held read's own lease ends with the work still going, the same check.

## Port classes and the full-speed fallback (2026-12-06)

The owner: "This must work: a first-time user's laptop has only ordinary USB 3 ports."
Until this day ferros's USB had only ever enumerated thru a hub (the PCIe card's ASM1074, port 1-2.2 on the dev box) or, in October and early November, a motherboard port with a USB 2 cable.
On the dev box's own USB-C root port (AMD Matisse xHCI, bus 5/6 port 4) with a C-to-C cable it never did, while fastboot and Android enumerate there at SuperSpeed.

**What the host saw.** A storm of "usb5-port4: Cannot enable. Maybe the USB cable is bad?", from the usb process's start, one round per 4 s re-init, until the process gave up.
With the host's dynamic debug on (hub.c, xhci-hub.c): every reset ended with PORTSC G#200E03 (connected, enabled, high speed, U0), and 12 ms later the port read G#2206E1 (connected, not enabled, full speed, connect change); Linux retried the reset five times and gave the port up.

**What the device saw** (a trace build: the DWC3's device events with DSTS, link state change events on):
- every host reset ended in a ConnectDone at high speed (the chirp handshake completes both ways);
- the frame number synced to the host's about 0.2 ms after the reset's end, then advanced only by the controller's own interpolation (one step each 157 us, a 125 us microframe on the reference clock's default period): one SOF reached the device, no more;
- 3 ms later early suspend, 3 ms after that suspend, and so the full-speed pull-up again, which is the host's connect change.

So the host drops the port at its first SOF: its high-speed disconnect detector trips at that SOF's end.

**Ruled out, one at a time on the device, each with what Google's drivers or ABL write** (none changed the result):
- the eUSB2 repeater's tune: Google's table, ABL's values, and the squelch and RX registers stepped thru their range;
- the repeater taken thru Android's idle (REG_DISABLE_P1 set and cleared) and its 3.3 V rail (LDO19M) off and on;
- the repeater's pin gpp21-3 (already Android's input, no pull);
- BC1.2: the port is a plain SDP; detection switched off before the data switch closes, as Android does;
- the plug's orientation told to the TCPC (ROLE_CONTROL, TCPC_CONTROL) as Android does, and the plug turned over by the owner (CC2, then CC1): the same in both;
- forced full speed enumerated at once, every time.

A sweep of repeater TX values outside Google's and ABL's, and once a diagnostic read of DWC3 and eUSB PHY registers Google's drivers never read, left ferros running with no USB and no way back by itself (the development rescue never fired); the killswitch (both volume keys) still answered each time, with a faint flicker as it killed, then Power and Volume Down into fastboot (the owner, 2026-12-06).
Neither is in the tree, and test builds write only what Google's drivers or ABL write.

Every device-side setting on the USB 2 path now matches Google's, and Android and the bootloader run SuperSpeed on this port.
Once, after a `reboot fastboot`, the bootloader came up at high speed instead, and the host dropped it the same way ("Cannot enable", then the port given up, fastboot invisible until a replug, which brought it back at SuperSpeed): Google's own USB 2 path fails on this port at high speed too, so the drop is the Pro's USB 2 path against this host port, not a setting of ferros's.

**The fix (the owner's decision A).** The usb process (payloads/usb) tries high speed first.
A high-speed connect that the host ends with another reset before any setup packet is a drop: an enumerating host sends a setup packet within its reset recovery.
At the second drop in a row the process says "usb: high speed dropped twice by the host; full speed", brings the controller up again at full speed (ferros_hal::usb `set_full_speed`, DCFG speed 1) at once, and keeps it so for its life; the drops are the host's own resets, no wait of ours.
At full speed the bulk endpoints take 64-byte packets (DEPCFG and a full-speed configuration descriptor, `CONFIG_DESC_FS`); bMaxPacketSize0 stays 64, the BOS (msos) is answered as before, and PT's 512-byte packets go as eight full-speed packets each, so nothing else changes.
A hub's port, where high speed works, never drops the device and stays at high speed.
Measured on the motherboard port (dev gate image, `fastboot boot`): full speed 0.37 s after the process started, 1209:4665 at 12 Mbit/s, `diag` in 39 ms, a 512 KiB read in 0.59 s, a 4 MiB `store put` on the wire in 4.8 s (about 0.9 MB/s each way, against about 29 MB/s at high speed).
The production image built from 10ecf136 (/mnt/Harbor/Android/husky/images/production-10ecf136/boot.img, blake3 1fdab853...), `fastboot boot` on the same port: 1209:4665 at 12 Mbit/s with no "Cannot enable" at all, `diag` answering, `door state` "open (open: no ferros partition)", a 4 MiB put on the wire in 4.9 s.

**(B), the follow-up project: SuperSpeed**, as Android and the bootloader use on these ports: the USB3/DP combo PHY brought up (it stays down under ferros), the DWC3 at SuperSpeed, and SuperSpeed descriptors.

**Testing without hands.** FERROS_USB_RESCUE=1 builds a development kernel that resets itself into the bootloader when no command has come over USB 2^5 s after the link was first readied (service.rs `usb_rescue_to_fastboot`; never in production), so each `fastboot boot` of a test image returns the device to fastboot by itself.

## Facts

| What | Value |
|---|---|
| Controller | DWC_usb31 at G#1121_0000, 64 KiB |
| USBCON | G#1110_0000 |
| eUSB2 PHY | G#1111_0000 |
| USB SYSMMU | G#1104_0000 |
| HSI0 S2MPU | G#1107_0000 |
| Repeater | hsi2c_11 (G#10CB_0000), target G#3E; the TCPC is G#25 on the same bus |
| Link | High Speed (480 Mbit/s); about 35-40 MB/s of bulk in practice. PT moved 215 KB/s until 2026-10-31 (the bridge's 1 ms pacing) and 3.4 MB/s since. |
| Kernel PT dispatch | One inline chain in `service.rs` `run()`. Only `store_command` is a clean bytes-to-bytes function; reload, reboot and `diag android` drive the controller directly. |
