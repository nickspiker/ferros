# GPU on husky

**Mali-G715 r1p2, 7 cores** (arch 11.8.10), at G#1F00_0000; IRQs SPI 346/347/348 (GPU/JOB/MMU). Kbase r52p0 drives it under Linux (google-modules/gpu/mali_kbase); Google's platform code in mali_pixel.

## Measured under ferros (2026-10-24 night), read only

ABL leaves both power domains on: pd-g3d status G#1546_1A84 = 1, pd-embedded_g3d G#1546_1C84 = 1 (plain reads; EL3's privileged read answers −22 for them). Then the GPU's own registers read safely:

| Register | Value |
|---|---|
| GPU_ID (+0) | G#B8A2_1020 (Mali-G715, r1p2) |
| L2_FEATURES (+4) | G#0814_0306 (as Linux logs) |
| AS_PRESENT (+G#18) | G#FF (8 address spaces) |
| SHADER_PRESENT (+G#100) | G#0111_0055 (7 cores) |
| L2_PRESENT (+G#120) | 1 |
| L2_CONFIG (+G#48) | G#0014_0000 |
| MCU_STATUS (+G#704) | 0 (the CSF microcontroller not started) |

## The path to one job (no TEE, no GSA, no signature)

The CSF firmware is `/vendor/firmware/mali_csffw-r52p0.bin` (294912 bytes, Arm's binary: Harbor and the vault, never the repo): magic G#C3F1_3A6E, interface entries {flags, VA start/end, data start/end}; a Cortex-M MCU (initial SP G#0203_3000, reset G#0080_1FB1), its shared interface page at GPU VA G#0400_0000 (global input G#0400_2000, output G#0400_6000). No signature or hash: only the magic and header version are checked; the protected section is skipped without a protected allocator. The only secure call in the drivers is SMC_PROTECTION_SET for secure rendering.

1. Power and clocks only if a cold path finds them off: `g3d_on`, `embedded_g3d_on` (flexpmu_cal_local_zuma.h), `pd_prepare(G#1EE1_0204)` once a boot; DVFS domains 7 (shaders) and 8 (L2, never below the shaders).
2. Soft reset (GPU_COMMAND 1, RAWSTAT bit 8), ASN_HASH and L2_CONFIG's slice hash, the workaround registers G#F00–F0C (values from a Linux capture), L2_PWRON.
3. The GPU MMU: AArch64 4K tables, address space 0 for the MCU, ≥1 for the job's group; non-coherent, so all GPU memory Normal non-cacheable (a dedicated ~4 MiB region).
4. Load the firmware's sections, MCU_CONTROL = 2 (auto), JOB_IRQ bit 31, GLB_VERSION ≠ 0, a PING (GLB_REQ bit 8 toggled against GLB_ACK, doorbell 0 at G#1F08_0000).
5. Global init, one command-stream group and queue, then a buffer fill made of command-stream instructions alone (MOV48, MOV32, STORE_MULTIPLE, SYNC) — no shader.

About 1.2–1.5k lines; a real compute dispatch ~2k. The project's order puts the GPU after toka (KERNEL.md, DISPLAY-DESIGN.md); this is the plan for when it comes.

## The kernel's side (2026-11-04)

The GPU driver is a process (`payloads/gpu`). The kernel holds only what a process must not:
- **The fence.** G3D's S2MPU (G#1EE7_0000, in pd_g3d) is fenced on a cold boot to `gpu-mem` and nothing else (`s2mpu::fence_gpu`; every VID for now, since only the GPU sits behind it). The GPU is the one bus master a process programs directly (its page tables are the driver's), so the fence is what keeps a GPU job inside the memory ferros gave it. No process may write any S2MPU (`s2mpu::is_fence`).
- **Power.** `pd::gate_at_boot` no longer gates the GPU: ferros had an off sequence but no on (the PLLs come back through ACPM's DVFS), so the GPU stays as ABL leaves it, powered and clocked (about 50 mW, the rail measured 66 against 15 mW gated). A `gpu` power switch with both directions is the next step, so the driver can gate it when idle.

The grants:

| Slot | Grant | What |
|---|---|---|
| 1 | `gpu-regs` (DMA) | the 16 MiB register space at G#1F00_0000, doorbells inside, EL0 Device (cachemap `GPU_REGS`, mapped as the USB controller's block is) |
| 2 | `gpu-mem` (DMA) | 32 MiB at G#B400_0000, Normal non-cacheable, EL0 (cachemap `GPU_MEM`): the top of what was the big arc pool, just below the secure DRAM carveout at G#B600_0000. The first try at G#B800_0000 sat inside that carveout, which no reserved-memory node shows: writes vanished and reads aborted. |
| 3 | the vault scope `gpu.` | `gpu.fw`: `mali_csffw-r52p0.bin`, taken from the device's own vendor image (`/vendor/firmware`, 294912 bytes, sha-256 12ca2252…3ef0; Harbor `/mnt/Harbor/tmp/husky-gpu/`). The vendor image also carries r53p0, r54p0, r54p1 and r54p2. |

First run from EL0 (2026-11-04): GPU_ID G#B8A2_1020, L2_FEATURES G#0814_0306, SHADER_PRESENT G#0111_0055, AS_PRESENT G#FF, MCU_STATUS 0, the firmware's magic G#C3F1_3A6E read from the vault.

## Online (2026-11-04)

`payloads/gpu` boots the CSF microcontroller and runs a command-stream job, from a cold boot and again on top of a running MCU. The sequence is kbase r52p0's (Google's tree), as an agent condensed it from the source with file and line for every value. Measured on the device:

| Step | Result |
|---|---|
| Soft reset (GPU_COMMAND G#101, RESET_COMPLETED polled) | 10 us |
| Quirk registers read back, L2_MMU_CONFIG limits cleared, COHERENCY_ENABLE 31, Google's slice hash (ASN_HASH G#0036_DB6D, G#005B_6DB6, 0; L2_CONFIG bit 24), L2_PWRON | L2 ready, L2_CONFIG G#0114_0000 |
| The firmware's 7 non-protected sections into AS0 | 1.5 MiB of gpu-mem in all; the protected section skipped as kbase skips it |
| MCU_CONTROL 2 (AUTO), JOB_IRQ bit 31 polled | booted in 115 us; GLB_VERSION G#0208_0000, 8 groups of 8 streams |
| Global init (cores G#0111_0055, power-off 800 us, progress and eviction timers, ack mask G#4C81_0F1E) | acknowledged |
| Ping (GLB_REQ bit 8, doorbell 0) | 15 us |
| Group 0, stream 0, address space 1, user doorbell 1 | started; suspend buffer 26368 bytes |
| The job: `MOVE r0:r1 = dst`, `MOVE32 r2 = G#CAFE_F00D`, `SYNC_SET32 [r0:r1] = r2` | the word reads G#CAFE_F00D 139-143 us after the doorbell |

The fence (G3D's S2MPU) saw no access outside `gpu-mem`.

**Memory map.**
- AS0 (the MCU): the firmware's sections at their declared VAs, a group's suspend buffer at G#0410_0000 (64 pages), one queue's user-IO pages at G#0420_0000. Everything is mapped before the MCU starts, so no live update is needed.
- AS1 (the group): the ring at G#1000_0000, the target at G#2000_0000, both non-cacheable (MEMATTR index 5), so the CPU and the GPU agree with no cache maintenance.

**What's certain about instructions.** kbase holds no command-stream assembler. Its sync decoder confirms MOVE (G#01), MOVE32 (G#02), CALL (G#20), SYNC_ADD/SET/WAIT32 (G#25-G#27) and their 64-bit forms (G#33-G#35): the opcode is in bits 63:56, the address register pair in 47:40, the data register in 39:32. Everything else (STORE_MULTIPLE, WAIT, RUN_COMPUTE, FLUSH_CACHE2, the scoreboard entries) comes from Mesa's panfrost `genxml`, which is not on this machine, and needs checking against it before use.

**Gaps:**
- the firmware's trace buffers and its page-fault counter pointer are left at zero (kbase fills them);
- CS_EXTRACT reads 0 after the job even though the word landed (the firmware updates it lazily, or only at idle: not looked at yet);
- the driver polls instead of waiting on its interrupt lines (registered: `gpu-gpu`, `gpu-job`, `gpu-mmu`);
- no idle power gating (the switch would be pd_embedded_g3d alone, whose on/off is short, flexpmu_cal_local_zuma.h `embedded_g3d_on`/`_off`; pd_g3d's own on needs its whole clock controller restored).

**Next:**
1. The driver as a resident service: a `gpu` endpoint taking command streams from processes, each process in its own address space and group, waiting on `gpu-job`.
2. Compute: a shader (Valhall ISA) and RUN_COMPUTE, which needs Mesa's encodings or a capture of a real job. The attest mark (tapuwae) is the first customer: a pixel's 4 × 4 grid is one 16-lane warp.

## Compute (2026-11-04, the same night)

The shader cores run a hand-encoded Valhall compute shader. Sixteen invocations in one workgroup each store G#C0FF_EE00 + their global id to `out[id]`. The output reads G#C0FFEE00 to G#C0FFEE0F, and the done flag is set, 633 us after the doorbell (the MCU powering the cores included). It worked first try, with no fault, and the fence saw nothing outside `gpu-mem`.

| Piece | Words |
|---|---|
| The shader (128-byte aligned, padded with zeros) | `IADD_IMM.i32 r0, r60, #G#C0FFEE00` = G#0110_C0C0_FFEE_003C; `SHADDX.u64 [r2:r3], u0, [r60:r61].w0, shift:2` = G#01A3_C200_2027_3C80; `STORE.i32.slot0.end @r0, [r2:r3]` = G#7861_4002_1800_0002 |
| Shader program descriptor (32 bytes) | G#8000_0018 (type 8 shader, stage 1 compute, 32 registers a thread), G#0000_1000 (preload r60, the global id X), the binary's address, 0 × 4 |
| Local storage (64 bytes) | 0, G#1F (no workgroup memory: G#8000_0000 packed as log2), 0 × 6 |
| Uniforms | one 64-bit entry: the output's address; the FAU register = address \| count << 56 |
| Command stream | REQ_RESOURCE compute; scoreboard entries set (endpoint 3); SRT 0, FAU, SPD, TSD, workgroup 16x1x1 with merging (r33 G#8000_000F), job offsets 0, sizes 1; RUN_COMPUTE (G#0400_0000_0000_8001); WAIT entry 3; FLUSH_CACHE2 (clean L2 and LSC, invalidate others, flush id register 0) and its WAIT; SYNC_SET32 the done flag |

**Sources.** All the words come from Mesa main's v11 genxml, the Valhall `ISA.xml` and its packer, cross-checked against Mesa's assembler test vectors, with file and line for each. They are written up on Harbor: `/mnt/Harbor/tmp/mesa-panfrost/ferros-compute-spec.md`, beside the CSF spec (`ferros-csf-spec.md`) and the Mesa files themselves.

**What this opens.** tapuwae on the GPU (the owner's 2026-10-29 note: "convert to GPU when we get that shit hot"): a pixel's 4 × 4 grid is one 16-lane warp. It needs:
- a compiler from tapuwae's shading (or a small kernel language) to Valhall, or Mesa's compiler run on the host to produce binaries checked in as data;
- resource tables for buffers;
- the driver as a resident service (a `gpu` endpoint, each client its own address space and group).

## A real kernel: the Mandelbrot set (2026-11-04, the same night)

A hand-encoded 26-instruction Valhall kernel computes the Mandelbrot set's escape count over a 64 × 64 image, one invocation per pixel. It runs integer shifts, int-to-float conversion, FMA, float and integer compares, and a divergent loop closed by `BRANCHZ.reconverge`. On the device: 708 us for 4096 pixels at up to 64 iterations; sum 83000 and 1038 pixels at 64, both as predicted. It is **bit-exact against the same arithmetic on the CPU in single precision: 0 of 4096 pixels differ.**

- Uniforms: u0 the output; u1 (log2 width, max_iter); u2 (x0, y0); u3 (step, 0).
- An ALU instruction reads at most one 64-bit uniform slot, so step goes into a register first.
- The words, decoded field by field with their sources and expected pixel values, are in `/mnt/Harbor/tmp/mesa-panfrost/ferros-mandel-spec.md`. It also holds a branch-free fallback (8 unrolled iterations), unused.

This is the shape of tapuwae's work (an orbit per sample, divergent escape), so the attest mark on the GPU is now a compiler question, not a hardware one.

**On the glass.** `tools/husky-gpu.sh show` renders the Mandelbrot set at 1024 × 2048, up to 256 iterations, in 8.7 ms on the GPU. The CPU turns the counts into grey on a surface (black in the set, gamma 2), and the display shows it for 60 s, at the app level since 2026-11-12 (the system level became the system's alone, WINDOWS.md "Whose level"; at the system level until then). Seen by the owner on 2026-11-05: "Looks great".

**Leaving.** The driver ends with a soft reset, which leaves MCU_STATUS 0, L2_READY 0 and SHADER_READY 0, so nothing keeps running or drawing power after it until it becomes a resident service.

## The present stage on the GPU? Measured first (2026-11-05)

The question: should fluor's present stage (the display server's per-pixel ODT, dither and 10-bit pack into the four temporal phases) move to the GPU? The owner's answer on exactness: "bit identical-ish is totally fine".

**The CPU today:**
- A full-screen show (op 22) takes 36 ms wall.
- Its present stage is 19 ms of NEON plus 4 ms of copying, in CPU time over 15.7 Mpx (four phases of 4 Mpx), shared by four threads.
- That is about 1.2 ns of CPU per pixel, roughly 6 ms of CPU and 1.5 ms of wall per phase.

**The GPU** (`gpu.bin` input bit 1, bit 2 for GPU-cached buffers, bit 7 for coherent ones since 2026-12-03). The proxy has the present stage's shape: a 64-bit pixel in, a 32-bit word out, with 0, 24 or 48 FMAs between, over 1M pixels (a quarter phase).

| Mapping (GPU side) | 1M pixels | A whole phase (4 Mpx, scaled) |
|---|---|---|
| input and output non-cacheable | 1.06 ms | about 4.3 ms |
| input cached, output non-cacheable | 0.69 ms | about 2.8 ms |
| both cached (with the L2 clean at the end) | 0.80 ms | about 3.2 ms |

- The fixed cost of a dispatch is 130-145 us warm (about 600 us cold, the MCU powering the cores).
- 48 FMAs cost nothing measurable: the pass is bound by memory (about 17 GB/s), not arithmetic.
- The GPU runs at whatever clock ABL left, unmeasured; DVFS through ACPM could move these numbers.

**What it says:**
- Per phase the GPU takes about the wall time the CPU does, or somewhat longer.
- What it buys is the CPU: the 6 ms of CPU per phase (23 ms per full repaint) leaves the X3 and the workers.
- It costs:
  - the canvas cleaned from the CPU's caches before the GPU reads it (not yet measured);
  - the GPU's fence widened to the display's phases (or a copy);
  - the GPU kept resident instead of booted per job.

**The Valhall wait field, learnt here.** The flow field (bits 62:59) acts after its instruction, before the next one. A `.wait0` on the consumer of a load comes one instruction too late (it read the register's old value). It belongs on the load itself (as Mesa's test vector has it) or on the instruction just before the consumer.

**The GPU's clock.** ABL leaves the GPU at its table's floor: G3D 150 MHz, G3DL2 160 MHz (zuma-gpu.dtsi `gpu_dvfs_table_v1` runs 150 to 890 MHz). Set by `diag dvfs set 8 900000` and then `set 7 890000` (the L2 first, never below the shaders), the bench on GPU-cached input:

| GPU | MIF (memory) | 1M pixels | A phase (scaled) | Warm dispatch |
|---|---|---|---|---|
| 150 MHz | 2028 MHz | 0.69 ms | 2.8 ms | 140 us |
| 890 MHz | 2028 MHz | 0.55 ms | 2.2 ms | 50-65 us |
| 890 MHz | 3172 MHz (the top row's MIF floor) | 0.38-0.44 ms | about 1.6 ms | 48 us |

- Memory, not the GPU's clock, sets the pace.
- The Mandelbrot kernel (compute-bound) went 630 to 470-500 us at 890 MHz.
- The clocks were put back to the floor afterwards; the kernel's clock policy does not touch the GPU domains, and holds MIF at 1014 MHz at rest and 2028 MHz active.

**Cleaning the canvas.** `diag cvac canvas` (development builds) times the kernel's `dc cvac` over the display's whole 32 MiB canvas. EL0 cannot clean caches (SCTLR_EL2.UCI clear), so handing the canvas to the GPU needs the kernel.
- 0.66 ms settled.
- 2.4 ms right after a full redraw, the same with or without dirty lines, so that is contention with the display's own work, not write-back.
- Only the dirty rectangle needs it.

**So, per phase frame:**
- **GPU:** about 1.6-2.8 ms of wall time and about none of the CPU, plus the clean of what changed and one doorbell.
- **CPU today:** about 1.5 ms of wall time and about 6 ms of CPU across four cores.

## Coherency: the GPU snoops the CPU's caches (2026-11-05)

COHERENCY_FEATURES reads G#1 (ACE-Lite supported), and Google's device tree enables none. The test (`gpu.bin` input bit 3; bit 4 sets COHERENCY_ENABLE to ACE-Lite) runs over a page of `gpu-mem`'s last 2 MiB, which the kernel maps write-back on the CPU's side (cachemap `GPU_SNOOP`). The GPU sees that page twice: non-cacheable (MEMATTR index 5), and coherent (index 6, the shared memory type, shareable both ways: kbase's mapping for coherent memory). The CPU writes and reads through its caches; EL0 cannot clean them.

| COHERENCY_ENABLE | GPU's view | CPU wrote, GPU read | GPU wrote, CPU read from its cache |
|---|---|---|---|
| 31 (none, as Linux) | non-cacheable | 0 of 16 new (stale DRAM) | 0 of 16 (stale cache) |
| 31 (none) | coherent | **16 of 16** | **16 of 16** |
| 0 (ACE-Lite) | either | 0 of 16 | 0 of 16 (the jobs misbehave) |

Repeated three times, the same every time.

**What it means.** The GPU can read what the CPU just drew, and write what the CPU then reads, with no cache maintenance and no copy, as long as the pages are mapped coherent in the GPU's tables. COHERENCY_ENABLE stays at none: setting ACE-Lite broke every access. For the present stage, the canvas needs neither the 0.7-2.4 ms clean nor a copy; what it needs is the GPU's fence widened to the canvas (and to the phases, for its output).

**The GPU's own L2 is not kept coherent** (2026-11-21, GPU-KISTS.md section 3, "The queue's uniforms read stale"): the GPU snoops the CPU's caches on a miss, but nothing drops a line the GPU's L2 already holds when the CPU writes that memory, so a job read what an earlier job had left there (a queue record's uniforms, a pane the CPU rewrote: up to 683 of 2^10 jobs wrong). Every job now ends with the L2 and load-store caches cleaned and invalidated (`ferros_gpuq::END_FLUSH`), not only cleaned: about 50 µs more for an empty job alone, 8 µs a job pipelined, nothing seen on a 6 ms job.

**Not measured yet:** what snooping costs in bandwidth against non-cacheable access (the bench's input bit 7 since 2026-12-03, "GPU-cached buffers" below).

## The present stage on the GPU: bit-exact (2026-11-05)

The 92-instruction kernel (hand-encoded from the display's `neon.rs`; the words and their sources are in `ferros-present-spec.md` on Harbor) produces the display's present stage on the GPU. The input is 64 full panel rows (86,016 pixels) of black, white, greys and random channels up to 4× white. The tables are built from the display's real `Odt` (`odt.rs`, shared with the display). In all four temporal phases, **every word is identical to `neon::sixteen_canvas`'s on the device: largest channel difference 0.** Six of its instructions had no Mesa test vector; all were right.

At the GPU's floor clock (150 MHz) a 64-row phase took 845-885 us, about 8 ns a pixel. That's too slow for 2992 rows, and to be measured again at the GPU's own speed and over more rows before the display uses it.

**Speed, over 512 rows** (688,128 pixels; every word still exact in all four phases):

| GPU clock | 512 rows | per pixel | a full phase (2992 rows, scaled) |
|---|---|---|---|
| 150 MHz (ABL's floor) | 2.9 ms | 4.2 ns | about 17 ms |
| 890 MHz | 0.93 ms | 1.35 ns | about 5.4 ms |

The CPU does a full phase in about 1.5 ms of wall time (about 6 ms of CPU across four cores).

So at its top clock the GPU is about 3.5 times slower in wall time; what it buys is the CPU's 6 ms a phase. This kernel is compute-bound: 92 instructions at about a third of the cores' FMA peak, where the proxy with the same memory traffic ran in 0.55 ms per 1M pixels.

The cheapest speed-up the GPU allows and NEON does not: the light (the tanh rational with its divide, about 40 of the 92 instructions per pixel) is a function of one 16-bit value, so it can be a 64 Ki-entry f16 table read like the code table already is. One cached load per channel instead of the arithmetic.

## Layers: the shared arena (2026-11-05)

The owner's direction: the GPU produces compute-dense layers (the Mandelbrot and tapuwae, glows, edge effects). The CPU composes them front to back with `under` and presents them on NEON. Buffers are shared in RAM, never copied. The present stage stays on the CPU, where it measured faster. Since 2026-11-12 the present is the dither and the pack alone (COMPOSITOR.md "Baked"), a strict subset of the kernel above, kept on NEON; the GPU touching it last is the documented option there.

**The arena** (cachemap `LAYERS`): 64 MiB at G#9C00_0000.
- **On the CPU's side:** Normal write-back, EL0 read/write, never executable.
- **The grant:** `layers` (the GPU driver and the display server; one shared arena for now, with no isolation between its users).
- **In the GPU's fence:** beside `gpu-mem`, both in one GiB.
- **Zeroed before every reset.**
- **Who uses which part** (no isolation yet, GPU-KISTS.md plan step 1): the first 32 MiB wallgen's (the person's wallpaper on the GPU since 2026-11-11: the frame, the refine's list, the kernel's words) and gputest's bench, never at once; from 32 MiB ahau's (the mark's words, outputs, stage and sums).
- **Where:** the device tree reserves nothing in G#9800_0000-G#A000_0000 (USB's 4 MiB end at G#9740_0000). It reads and writes as ordinary non-secure DRAM.

The GPU driver maps it coherent (MEMATTR index 6, shareable both ways) at GPU VA G#8000_0000. With input bit 6 and `--dma layers` as grant slot 5, the test runs both ways:
- The CPU wrote 16 words through its caches 60 MiB in, and the GPU read all 16.
- The GPU rendered the 64 × 64 Mandelbrot at the arena's start while the CPU held those 4096 words stale in its caches. The CPU then read the exact sum, 83000, from its caches.
- No clean, no copy, no fence faults.

**Next:**
- the GPU driver as a resident service, taking jobs that name layers in the arena;
- a typed Valhall instruction builder in Rust, generated from Mesa's `ISA.xml` and checked against tonight's verified words, which leads to kernels as Rust functions compiled on the device;
- the attest screen's fresh mark as the first customer.

## The resident service, and the attest mark's path (2026-11-05)

**The service.**
- `payloads/gpu` is started by the kernel at every boot, before init, once the GPU has come to its reset ("After a jump: the crowbar", below); after a jump too since 2026-11-22.
- It boots the GPU once and serves `gpu`. A run names:
  - code at an offset in the layer arena (copied into the service's 32-page executable region);
  - a grid and a preload word;
  - up to 16 uniforms.
- The reply is the status and the job's µs.
- Grants: slots 104-108, with the layer arena at 68 and `use gpu` at 24. The grants page is full at 108 slots (process.rs PREFS).
- `payloads/gputest` is its first client. It builds the Mandelbrot through the valhall builder, runs it through the service, and checks every pixel against the CPU: 0 of 4096 differ, 1.0 ms at the 150 MHz floor.
- **Whose job failed** (2026-11-11): a run may end with `[n][the client's name][n][the kernel's name]` (ahau "quick" and "fine", wallgen "survey", "first pass", "refine"). A failure says the client, the kernel, its arena offset, its words as the GPU fetched them (first two, last), the grid, CS_FAULT by kbase's name, CS_FAULT_INFO and the stream's command pointer. Code whose first word is zero is refused with status 3 before the queue sees it. A CS fault is acknowledged as kbase does (CS_REQ's FAULT bit to CS_ACK's, the stream's CSG doorbell bit, the group's GLB doorbell bit, doorbell 0), so the job fails at once instead of halting the queue for every later job; whether the stream runs on cleanly after the acknowledgement is still to see on the device.
- **A masked client reaches the arena only through its handle** (2026-11-11, the Pro: CS_FAULT G#C51, INSTR_INVALID_ENC, then every job 1 s with 0 interrupts). The masked ahau wrote its kernel's words, its stage and both outputs by pointer, and the mask put them 96 MiB and more into its own 128 MiB arc (over its own statics; the first ARCS boot's fault at arc offset G#760_0000 was GPU_OUT2 there). The GPU service ran whatever the real arena held at 32 MiB, zeros after a scrubbed reset, and the screen showed ahau's own arc as the GPU's output. ahau now writes and reads the arena through `Handle<12>` (the layer arena's slot); the rebuilt kernels' words are identical under valhall before and after 3e9cb0a8 (all 153 of three handles at r = 96, 362, 448, quick and 16 fine passes).
- **The GPU's clock:** ABL leaves it at its floor. The kernel's service loop raises it (G3D 890 MHz, G3DL2 900 MHz, DVFS domains 7 and 8, the L2 first) while a `gpu` process lives, and drops it back to the floor (150 / 160 MHz) otherwise.

**The attest mark: one source (owner, 2026-11-05, "needs done").** The mark is tapuwae's attested Julia ball:
- up to 1024 iterations a sample with eight running accumulators;
- about 215 lines of shading a sample (ripples, two lamps, styles, engraving, arcs);
- all f32, with tapuwae's own exp2, log2, sin and atan2;
- one sample a pixel, then 16 per pixel in the fine pass (one 16-lane warp a pixel).

A hand-encoded copy is ruled out: it would be a second implementation of tapuwae's shading. The path:
1. **A recording lane type.** tapuwae's `orbit` and `shade` are generic over `Lane` / `Mask` / `Bits` (tapuwae lanes.rs). A GPU lane type records each operation into an SSA graph instead of computing it.
   - Its `any()` answers yes: the blocks it guards are select-guarded inside, so running them always gives the same values.
   - The loop's early exit is the one exception.
2. **tapuwae's loop as a hook:** `for n in 0..MAX_ITER { …; if !running.any() { break } }` becomes a loop the lane type provides. It is a plain loop for F4 on NEON, and one recorded body with a real exit for the GPU (not 1024 unrolled copies). This is the one change in tapuwae.
3. **The SSA layer in valhall:**
   - instruction selection to the builder;
   - register allocation (linear scan, values live across the loop pinned);
   - the flow rules (waits on the instruction before a consumer, one 64-bit uniform slot an instruction).
4. **The builder's missing instructions,** each encoded from Mesa's ISA.xml and checked on the device against the CPU, as the Mandelbrot was:
   - select (MUX), min and max;
   - reciprocal and reciprocal square root;
   - float to int with rounding modes, and floor;
   - the logic ops.
   - `sqrt_rounded` must round correctly (one ulp moves the escape): an approximate reciprocal square root, then Newton steps, then a correction.
5. **The ball as a kernel,** then attest drawing its mark through the service into the arena.

### The mark on the GPU, as built and measured (2026-11-05)

Everything above is built. tapuwae's own `orbit` and `shade` record through valhall's SSA (`tapuwae::gpu`) and run through the service. The owner's rule: the GPU mark has to look the same as the CPU's, not match it bit for bit.

**What the kernels are.**
- **The stage:** the index of every pixel inside the circle (`button_stage`, about 78 % of the square), made once per size. Each pass runs one invocation per staged pixel.
- **The stage is padded to whole workgroups of 16,** using pixel 0, a corner outside the circle that comes out as the word 0. The GPU runs every invocation of the last group, and before the padding those past the list read whatever lay beyond it as a pixel index. After another job had left words there, the r = 448 pass stored outside the arena and never finished: a 1 s service timeout, then a wedged queue until `diag "restart gpu"`.
- **Quick pass:** one sample per pixel. **Fine pass:** 16 distinct passes, one stratified jittered sample each, with per-pixel sums in the arena. Each pass's frame is shown as it lands.
- **ahau's two outputs.** ahau keeps two outputs in its region of the arena (33 and 54 MiB). Each pass writes the one the screen isn't showing, and the screen reads straight from it: no copy, no half-written frame.

**What made it fast** (staged quick pass at r = 448, gputest 08):

| Step | Time |
|---|---|
| Staged, exact | 11.1 ms |
| Negations folded into operand modifiers | 8.5 ms |
| Unrefined FRCP/FRSQ, FMA contraction (`ssa::exact` keeps the refined forms) | 5.6 ms |
| Hardware log2 and exp2 (Mesa's sequences; FREXPE's *log* form, the sqrt form is wrong here) | 4.2 ms |
| A stopped invocation leaves after the loop's head (`LoopBreak`; tapuwae's GPU lane at one lane's meaning) | 3.6 ms |

- The orbit's loop went from 207 to 89 instructions.
- Accuracy against the CPU's pixels at r = 96: 0 further than 64/16384 per channel in the quick pass; 1 in the fine pass (on the set's edge, where one rounding moves the escape).
- gputest 10 and 12 measure the special function unit:
  - FRCP and FRSQ are within 1 ulp, and one correction on the raw FRCP gives the correctly rounded quotient for 2^19 random pairs;
  - log2 and exp2 are within 1 ulp over 2^16 arguments.

**In ahau, this device's mark at 900 px:**

| Part | Before | Now |
|---|---|---|
| GPU job | 21.7 ms | 5.9 ms |
| 16 fine passes | 404 ms | 116 ms |

A keystroke now costs:
- the handle's parameters: 1.55 ms (CPU, f64, on the worker cores; 2.8 ms before J(c)'s address points were split across ahau's three helpers and the mark's thread);
- the compile: 1.2 ms;
- the job: 5.9 ms.

The first draw at a size adds the stage, 4.0 ms. Each part is on ahau's console line.

**Still open, toward one 120 Hz frame:**
- **The parameters.** `j_extent`'s points are now split four ways. What remains is serial: the descent (`classify`) and the sprayed cycles (`cycle_point`, also independent, also splittable). Fewer points or steps would move every mark's framing (the owner's call).
- **The compile.** Handle-dependent constants are folded at record time, so each keystroke compiles again.
- **The shading's sin, cos and atan** are still polynomials. Valhall has FSIN_TABLE, FCOS_TABLE, FSINCOS_OFFSET and FATAN_ASSIST/TABLE.

## Clients kept apart (2026-11-12, GPU-KISTS.md plan step 1)

Built and run on the 8a (GPU-KISTS.md step 1 has the whole of it and the test: every store outside a client's own memory faulted in its own address space, the other client's words untouched).
- **The kernel:** the arena as blocks a client owns (`layers` the largest free, `layers-32` 32 MiB; `arena` the whole, the service's), wiped as given; every call on `gpu` stamped by the kernel with the caller and the GPU memory it holds; a client that ends with a job in flight has its memory held back until the service takes its next request; every kist handed `use gpu`, a block and a second surface after its wants on a development build, empty slots on production. akita's arena is its upper 64 MiB.
- **The service:** a CSF group and an address space a client (groups 0-6, AS1-AS7, doorbells 1-7), each space mapping only the client's block at G#8000_0000, its surfaces from G#C000_0000, and its own ring, descriptors and code read-only and done flag; a client's code read from its own block (the request's offset is into the block). The MMU's line (`gpu-mmu`) is its slot 8, on a thread of its own: a fault lets go of that space and ends that job (status 4, with the address). Only MMU_IRQ's page-fault bits (0-15) are faults on this CSF GPU: bit 17 rose with no fault after a LOCK and FLUSH_PT on akita. Each job ends at its guard, 2^10 ms a system client's and 2^8 ms a kist's, with its group.
- **Grants now:** 1 `gpu-regs`, 2 `gpu-mem`, 3 `gpu.`, 4 `gpu-job`, 5 `arena`, 6 serve `gpu`, 7 `surfaces`, 8 `gpu-mmu`.
- **Clients:** ahau and wallgen each own a 32 MiB block, their offsets into it (ahau's rebased from 32 MiB to 0, so the masked ahau is sealed again on each device); gputest asks `--dma layers-32`; a development spawn of Mahere asks `--dma layers`.

## Kists' frames on the GPU (2026-11-11)

Mahere's map draws on the GPU (GPU-KISTS.md plan step 4, its first cut), and the service, the kernel and the display grew for it:
- **The fence admits the apps' surfaces.** `s2mpu::fence_gpu` fences two GiBs now (`fence_gbs`): gpu-mem and the layer arena as before, and the apps' surfaces (cachemap SURFACES) in the GiB above. The GPU service gets them as its slot 7 and maps all four coherent at GPU VA G#C000_0000, so a client's kernel writes its own surface, the buffer the display composes, with no copy. Every GPU client can write every app's surface, as every one already shares the arena: the isolation is plan step 1's. Since 2026-11-12 a surface is 16 frames of the pool and the fence admits exactly the frames of the surfaces held, each as it is given and given back (WINDOWS.md "Surfaces on demand").
- **The layer arena is 128 MiB**, G#9800_0000-G#A000_0000 (memblock: plain memory; the device tree reserves nothing there): Mahere keeps its cells' planes there, a MiB each. The service maps it by its size, which `SYS_DMA` answers with x1 = 1 (ferros_sys `dma_size`); a kernel from before answers the base, and the service then maps 64 MiB. Not checked on akita's memory map.
- **No fixed arena since 2026-11-13.** A client's GPU memory is a block of frames of the pool, taken as it asks (up to 512 MiB) and admitted to the fence frame by frame, mapped for it alone in 2 MiB level-2 entries from `ARENA_VA`; the old arena is the pool's `POOL_LAYERS` (GPU-KISTS.md plan step 4, seventh pass).
- **64 uniform slots a run** (16 before; `valhall::ssa::uniform_slots`): a kernel recorded with a frame's constants reads them from uniforms with no move before each use.
- **A served job is said only when it fails**: a client drawing every frame made a line a job.
- **The display's app show** (op 22): the publish split across the publish workers, the hit map's rows written only when the windows' layout changed, the next phase published before waiting for the armed frame's start; each ten seconds' line says the shows and their publish and wait.

Measured on the Pro: Mahere's kernel 6.6 to 7.7 ms a whole-screen frame at 890 MHz; the display's show of it about 20 ms; about 49 frames a second on the glass at a town's scale (GPU-KISTS.md step 4 has the parts and what 120 Hz still needs).


## Calls and queues (2026-11-20, GPU-KISTS.md section 3)

Built on branch gpu-kists-lumis, host-tested, not yet run on a device:
- **The service in threads** (payloads/gpu serve.rs): the main thread takes calls; an events thread waits on the job line and lands every slot's jobs in order (each job's stream sets the slot's sequence word last); a thread a slot takes its client's queue's new jobs from a ring in the client's own block, with no call a job; a clock thread turns the `gpu-clock` switch on the kernel's core; a camera thread settles a camera view taken back. Clients' groups run at once.
- **Ops:** 1 run (as before; the reply adds the GPU's own µs), 2 load a kernel for a queue (since 2026-12-09 these two are ops 10 and 9, with the word count whole: "The kernels' room", below), 3 open a queue, 4 close it, 5 look at the caller's memory again (its camera view mapped after an OPEN).
- **Grants now:** 1 `gpu-regs`, 2 `gpu-mem`, 3 `gpu.`, 4 `gpu-job`, 5 `arena`, 6 serve `gpu`, 7 `surfaces`, 8 `gpu-mmu`, 9 the `gpu-clock` switch.
- **Per slot in gpu-mem:** a 4-page stream, a descriptor page (a call's descriptor and uniforms, a shared thread storage descriptor, a loaded kernel's program descriptor 32 bytes each from G#400), a sequence page, 64 code pages (32 a call's, 32 the loaded kernels'), two pools of 160 table pages. Since 2026-12-09 only the stream, the descriptor page and the sequence page: the code, the kernels' descriptors and the tables are pages of frames the kernel gives as they are needed ("The kernels' room", below).
- **Each job's stream:** ferros_gpuq `job_words`, the words of 2026-11-04 plus STORE_STATE timestamps around the run.
- **The kernel:** SYS_WAIT and SYS_WAKE on a GPU block's words between its owner and the service; SYS_DMA x1 = 7, 8, 9 on `arena` (hold an epoch's GPU work with its queue word, whether an epoch lives, the camera view settled); the GPU's S2MPU reads the camera view's frames read-only for its holder (`gpu_admit_ro`).

## The kernels' room (2026-12-09)

The owner, 2026-12-09, on fixed sizes: "proof or a fix". valhall's compiler has had no length of its own since that day (only a branch's reach, 2^26 instructions), so the service's sizes for a kernel bound it. Two things were wrong: the word count on the wire, fixed first, and the room itself, which the owner's choice of way A then made grow.

**Fixed: the word count on the wire.**
- Until now a run and a kernel load carried the code's word count as a u16, and `ferros_sys` (`Queue::kernel`, `kernel_group`) and every hand-written run cut a `usize` to it: a kernel of 65536 words or more was loaded or run short, with no word said.
- The two requests are now ferros_gpuq `request`, which both sides read and write them by: op A#9 a kernel (A#19 bytes, A#30 with a workgroup, no other length), op A#10 a run (A#28 bytes, then the uniforms). The code's place, the word count and the workgroup storage's place are u64.
- Ops 1 and 2 are retired, never read: this service answers them `[1]` and says so on its console, and a service from before knows no op above 8, so a client and a service of different builds fail at the first request either way.
- The service checks the client's fields with no sum that can wrap (`Code::within`, `Group::room_within`: a count of 2^61 words made `at + 8 * words` come back to `at`).
- Every refusal of a kernel or a run is said on the console with its numbers: outside the block, no slot, no room, a zero first word.
- Callers changed: ferros_sys `Queue::kernel` and `kernel_group` (their signatures as before), and the runs written by hand in payloads/ahau, gputest, wallgen, compbench and crates/clip (ferros.rs, which writes the bytes itself as it does its syscalls).
- Host-tested: crates/gpuq tests/request.rs (a count past 16 bits and the widest values whole, every other length and op refused, the old requests among them, the wrapping counts refused).

**Built: way A (the owner, 2026-12-09: "A"). Host-tested and built; not run on a device.**

Until this, a slot's code was 64 pages of gpu-mem taken once (32 a call's, 32 every loaded kernel's together), a slot held 16 kernels (their descriptors in its one descriptor page, the handle a u8), and a client's tables came from two pools of 160 pages; gpu-mem is 32 MiB mapped once, and its allocator only ever takes. All four are gone.

*The kernel: frames for the service's own use (process.rs `gpu_own_take`, `gpu_own_give`).*
- SYS_DMA x1 = A#11 on `arena` answers the physical address of one more frame of the pool (2 MiB); x1 = A#12 with that address gives it back. ferros_sys `gpu_frame_take`, `gpu_frame_give`.
- Who may ask: a holder of the `arena` capability, the check the service's other calls use (x1 = 7 to A#10). A frame is given back only by the process that was given it.
- What the frame is: zeroed, its zeros cleaned out of the CPU's caches, then mapped for EL0 at its own address, non-cacheable, never executable (cachemap `frame_service`), as gpu-mem is; and admitted thru the GPU's fence as a block's frame is (s2mpu `gpu_admit`, `gpu_sync`). The fence already grows frame by frame while the GPU runs, for blocks and surfaces; nothing new was asked of it.
- At its own address, where the proposal said nothing of the CPU's side: the service's GPU tables name bus addresses and the service walks them by reading an entry and going where it points, so a window elsewhere would need the reverse of every entry. The frame's own block in the kernel's map changes from the kernel's alone to the service's, invalid in between with every core's TLB told.
- As many as are asked while the pool has them, one a call. Refused, with the asker's count and the pool's on the console, when the pool would be left fewer than `BLOCK_RESERVE` frames (the reserve a GPU block's growth keeps). No table of a fixed size holds them: a `Vec` of (epoch, frame).
- When the service ends, its frames are not freed at once: the GPU may still be walking tables in them. They stay admitted and out of the pool until the next service takes its first request, which it does only after it has reset the GPU (`gpu_own_ending`, `gpu_drained`): the rule an ended client's blocks already wait by. Then each is shut out of the fence, made the kernel's alone again, and wiped into the pool.
- After a jump or any new fence (`fence_gpu`), `gpu_refence` admits them again, held and waiting alike. `diag arcs` counts them.

*The service: the room (ferros_gpuq `room`, payloads/gpu serve.rs).*
- Everything that grows with a client is a 4 KiB page: a table, a page of code, a page of kernel records. So the allocator hands out single pages and nothing else. Its whole state lies in the frames: a frame's first page is its header (the list of frames with room, the first page never used, the freed pages' list, the count out), a freed page's first word names the next.
- A freed page is the next one out. A frame whose pages are all free goes back to the kernel while another frame still has room; one is kept, so a page taken and freed in turn asks the kernel nothing.
- A client's address space is in two parts. Level 0's entry 0 holds its own memory (its block, its surfaces, the slot's stream and descriptor page): made afresh under a new root whenever its memory changes (`remake`), the old tables freed once the GPU has taken the new. Level 0's entries from 1 up hold the service's own region and are named again by each new root, never rebuilt.
- The service's region, all read-only to the client's jobs: a call's code from G#80_0000_0000 (`CALL_VA`), the kernels' records from G#100_0000_0000 (`KDESC_VA`), the kernels' code from G#180_0000_0000 to G#8000_0000_0000 (`KCODE_VA`, `KCODE_END`).
- The service keeps its own copy of every word a job runs (`put_words`): each word read once from the client's block into pages only the service writes. What a later check of GPU code reads is what runs.
- A kernel's record is A#128 bytes at `KDESC_VA` + A#128 × its handle: its program descriptor, its thread storage descriptor, where its code is, its workgroup. 2^39 bytes of addresses hold 2^32 records, every handle a u32 names; a page of records is taken as its first handle is.
- A client's kernels are as many as it loads. A freed kernel (op A#11) gives its code's pages back to the room; its handle is the next kernel's, and its code's addresses too when that kernel fits them.
- A page leaves a running client's space in three steps under the service's lock: its entry made invalid with its address kept (`retire_pages`), the GPU made to take the space again (`space_install`: its walks and its cached table lines dropped), and only then the page freed (`drop_pages`). So no walk the GPU kept reaches a page that is another client's by then.
- A page added to a running client's region is followed by the same `space_install` (`settle`): the GPU's walker reads tables thru its L2, so an entry written in place is not seen until that cache is flushed.
- A client that ends, or whose slot is taken, gives back its kernels' code and records and its call's code at once (`own_free`), and the tables of its own memory when the slot is next bound.
- Every refusal says its numbers: the kernels the client holds, the frames the service holds and the pages of them in use, the words and pages asked.

*The wire (ferros_gpuq `request`; the same unreleased requests as ops 9 and A#10, changed in place).*
- A kernel's reply is `[0][handle u32][workgroups a core, log 2 u8]`, 6 bytes (`kernel_reply`, `kernel_reply_read`); the old 3-byte reply reads as a refusal.
- Op A#11, `[11][handle u32]`: a loaded kernel let go, `[0]` or `[1]`. Refused while a job of the client's is in flight (it may be fetching that code).
- A job's record carries the handle in bits 0 to 31 (`KERNEL`, `Job::kernel` a u32).
- Callers: ferros_sys `Queue::kernel` and `kernel_group` answer a u32, `Queue::kernel_free` is new; payloads/display, compbench and std/lumis kept handles in a u8 and now keep a u32; gputest and camtest needed no change. ahau, wallgen and crates/clip send runs only, which did not change.

*Tests.* crates/gpuq tests/room.rs (pages zeroed and used again, growth a frame at a time, empty frames given back, a source with none left refused with nothing changed, tables mapped and unmapped and freed whole, code copied, padded, retired, dropped and its room used again, a kernel longer than the source holds refused with no page left out, kernels loaded and freed A#4000 times in the frames the busiest moment needed) and tests/request.rs (a handle past 8 and 16 bits whole, the old reply and every other length refused, a free's request of any other shape refused).

**Still fixed, and why.**
- The addresses for kernels' code in one client's space end at 2^47, and are used again only by a kernel that takes a freed record and fits it. A client that loads and frees kernels of ever larger sizes spends them: 2^47 bytes less G#180_0000_0000, about 126 TiB of code loaded over the life of one slot's binding. Refused then with its numbers; they are whole again when the slot is let go. The bound is the GPU's address width, halved because nothing has measured the GPU's addresses from bit 47 up.
- A handle is a u32: 2^32 - 1 kernels a client (the free list names a handle as itself plus 1).
- gpu-mem, 32 MiB, holds what is made once and never grows: the firmware's sections, the MCU's tables, and each of the seven slots' stream, descriptor page and sequence page. Seven is the hardware's (eight address spaces, one the MCU's).
- A slot's descriptor page holds one call's uniforms, 64, the GPU service's uniform slots.
- An unbound slot keeps the few table pages of its last client's own memory until it is bound again (`camera_watch` remakes them without a camera view).

**Fairness: what bounds a client, for the owner.**
- Before this, a client's cost to the service was fixed (64 code pages, 320 table pages), so no client could take another's room.
- Now: a kernel's words must lie in the client's own block to be loaded, so one load is at most its block (512 MiB, `GPU_BLOCK_MOST`). But nothing bounds how many it loads without freeing: one kist can load kernel after kernel until the pool is down to `BLOCK_RESERVE` (64 MiB), and every other client's next load, or its tables' next remake, is then refused. Its tables alone cannot do this (a 512 MiB block is 256 level-2 entries; its surfaces a few level-3 tables).
- What bounds it today is the device's memory alone. No quota was added: any number would be a guess.
- Proposed, not built: the kernel charges the service's frames to the client they are for. SYS_DMA x1 = A#11 would carry the client's epoch, and the kernel would count those frames with that client's own GPU block against the one ceiling a block already has, so a client's code and its data share what it may hold and a kist that loads without end is refused out of its own share. The frames would also go back when that client ends, whatever the service does. The other way is to take the pages out of the client's own block (the kernel moving frames of it to the service), which needs no new count but makes a block's size change under its holder.

**A device run must check first.**
- A kernel whose code is at GPU address G#80_0000_0000 and above runs. Until now code ran only below 4 GiB; data has been mapped far higher (the surfaces, near G#50_0000_0000, by serve.rs `tables`' reckoning). If the GPU refuses to execute there, every GPU job fails, the display's compose among them: try it with gputest before a display that composes on the GPU is stowed.
- A frame given by SYS_DMA x1 = A#11 reads as zeros thru its non-cacheable mapping, the service's writes there are what the GPU's walker and its fetch see, and the fence admits it (no S2MPU fault on the first table walk).
- A kernel loaded while its client's queue runs is seen by the next job (the `space_install` after the load), and a job in flight thru that install ends whole.
- The service restarted (`diag "restart gpu"`) with kernels loaded: the kernel's console says the frames waited and then went back, and `diag arcs` shows none waiting after the new service's first request.
- The service and every GPU kist go on a device together, as for ops 9 and A#10: a kist built against the older ferros_sys reads the 6-byte reply as a refusal.

## Workgroups (2026-11-21, GPU-KISTS.md section 3 "Workgroups and the parallel noise")

- **A kernel's workgroup:** op 2's 16-byte form (op 9's 30-byte form since 2026-12-09) names the workgroup (2^4 to 2^8 invocations along x) and its workgroup storage (the bytes a workgroup, where it goes in the client's block, the room there); its reply's third byte is the workgroups a core, log 2.
- **Each loaded kernel's thread storage descriptor** at the descriptor page's G#800 + 64 a kernel (in the kernel's own record since 2026-12-09, "The kernels' room"): the workgroup storage's base (the client's own memory, so a reach past it faults in its own space), its size scale (log 2 of the size, at least 128 bytes, plus 1) and its instances a core (log 2), as Mesa's pan_emit_tls; G#1F (none) for a kernel without. The room the service needs: the size × instances × 25 (the last core id of SHADER_PRESENT G#0111_0055, plus 1).
- **The job:** the workgroup register (r33) the kernel's size less one, merging only for a warp with no storage (ferros_gpuq `Dispatch`); a task along x of THREAD_MAX_THREADS over the workgroup's invocations.
- **In the shader:** a workgroup storage address is the WLS pointer (FAU special page 1, index 3) plus an offset, a BARRIER.slot7.wait with the instruction before it waiting on every slot (valhall `barrier`); run on the Pro: a 2^6 to 2^8 workgroup's scan over 672 pixels, every pixel the CPU's.

## After a jump: the crowbar (2026-11-22)

The owner, 2026-11-21: "if we can bring up GPU and all hardware after a jump, that would be excellent". Until then the kernel started no GPU service after a jump (and denied G3D's S2MPU when pd_g3d was on), and a client's plain call on `gpu` waited for good: Lumis 0.2.42 sat at its queue's open until the owner stopped it.

**No service, no wait.** A call on `gpu` with no live process holding its receive right and no restart pending is answered ERR at once, plain or live (process.rs `gpu_absent`); calls queued there get ERR when the service ends and is not started again, and when the service loop's restart of it fails (`gpu_restart_tried`). ferros_sys gpu::queue makes every call after `open` live, and ferros_clip's GPU run is live. Measured on the Pro (b1109): with the service killed, gputest's call came back ERR in 4 us.

**The GPU from its reset at every boot** (pd.rs `gpu_fresh`, run in the service loop's setup before init). After a jump G3D's S2MPU is denied first (`deny_gpu`, at once); then on every boot: the S2MPU denied all, a hard reset (GPU_COMMAND G#201, kbase's GPU_COMMAND_HARD_RESET; RESET_COMPLETED waited for, bounded at 2^16 us), the S2MPU fenced to gpu-mem (`fence_gpu`), and only then the service, which loads the MCU's firmware afresh as on a cold boot (`GPU_FRESH`). Nothing of what ran on the GPU is adopted: Android's after a jump, the last session's after a reload or ferros's own restart. Each step is a flash-log line (`gpu fresh: ...`), with the domains' status and the G3D CMU's PLL words.

What a session leaves, measured on the Pro:
- **b1108, ferros's own restart (answer 7) from a session that ran the service:** g3d and embedded_g3d on, G3D 150 MHz and G3DL2 160 MHz (the floor), MCU_CONTROL 2 (auto) and MCU_STATUS 1 (the last service's firmware still running), AS0 TRANSTAB G#B404_8000 (the last service's table in gpu-mem), AS1-7 unmapped, L2 and tiler ready, shader cores off, GPU_STATUS 0. The hard reset took it to MCU_STATUS 0, AS0 0, L2 not ready; the service then started and gputest matched the CPU on all 4096 pixels (b1109, b1118).
- **b879, a jump from Android:** g3d off (HV.md "The high bank after a jump"). Not measured since: the next real jump.

**A domain found down stays down** (no service, calls ERR) until its power-on is proven. The power-on as built (`g3d_on`, `diag pd on g3d`, `diag pd on g3d-top` for pd_g3d alone, `diag pd fresh gpu` for the whole crowbar by hand) follows Linux's order (pmucal_local.c: CONFIGURATION on and STATUS, the secure restore of need_smc G#1EE1_0204, then `g3d_save`'s words; then `embedded_g3d_on`). Measured by hand on the Pro after `diag pd off g3d`, each try ending in an APC watchdog reset until the trail named its step:
- The G3D CMU reads 0 and answers with an error between pd_g3d's power-on and its secure restore (b1111: the trail's read there poisoned the restore's SMC). It is readable after the restore.
- After the restore both PLLs read their reset values: CON1 2, CON3 (PMS and enable) 0, L2's CON2 G#FF, CON6 G#80_0000, CON7 0; ABL leaves CON1 G#1000_0001, CON2 G#8000_000F, CON6 G#A0C0_0000, CON7 G#F000, CON3 G#807A_0502 (G3D) and G#8082_0502 (L2). Linux's saved words hold only PLL_G3D's CON2, CON4 and CON5.
- b1113: Linux's sequence as written (CON1 G#3800_0003, CON0's mux) with CON3 at 0: the core clock muxes stalled the bus.
- b1115: CON3 written with CON1 still at its reset value: the PLLs never locked (no stall).
- b1116: CON1 G#3800_0003, then CON3: both locked at once; PLL_G3D's mux switched (CON0 G#1_0010, bit 16 set), and the next CMU access (PLL_G3D_L2's mux) stalled the bus.
- Since then each mux's busy bit (16) is waited for, bounded, before the next CMU access: a mux that stays busy ends the power-on there with the GPU left off, instead of the watchdog.
- **Two real jumps from Android (2026-11-22):** b1119 found pd_g3d on (the deny answered 1); b1121 found pd_g3d and embedded_g3d both off (PMU 0, the deny E4), as b879 had. Android powers the GPU down when idle, so most jumps need the power-on. With f7d2a550 reloaded into b1121's session (b1122) the boot left the GPU down and denied with no service, as designed.
- b1122, by hand on that jumped session: ABL's PLL words with ABL's CON1 (G#1000_0001), then CON3: neither PLL locked in 1 ms (no stall).
- b1123, the same session: ABL's words, then Linux's CON1 (G#3800_0003), then CON3: both PLLs locked at once, PLL_G3D's and PLL_G3D_L2's muxes switched and read not busy (CON0 G#10). The first core clock mux (COREGROUP_USER, G#1EE0_0630) then stayed busy (G#1_0010) for 1 ms: stopped there, no stall. Its consumer is the embedded domain, still off. Next to try: EMBEDDED_G3D_OUT and the embedded part's CONFIGURATION first, then the four core clock muxes.

**Proven on the Pro, 2026-12-15: the boot powers the GPU on.** The owner, 2026-12-15: "I'd like to get resets clean".
- b151, `diag pd fresh gpu` on a cold session: every step below ran for the first time (PLLs locked in 39 us, every mux not busy at once, the embedded part on in 43 us), the service started, and the device stopped within a second of the display's first use of it: a watchdog reset.
- The cause, measured: `diag pd words g3d` reads the 85 words of Linux's `g3d_save`; `diag pd cycle gpu` is the crowbar with no service after it. A GPU the bootloader powered against one ferros powered differed in six words that matter: DIV_CLK_G3D_NOCP (G#1808) 2 against 0, the bus clock undivided; MUX_CLK_G3D_TOP (G#1008) 2 against 0; both controller options (G#800, G#804) G#F11F_F03F against G#1F_F03F; G3D_CLKDIVSTEP_CON_LIGHT (G#844) G#FFF0_41C1 against 0; G3D_CLKDIVSTEP (G#830) 1 against 0. The PLLs' CON1 stays Linux's G#3800_0003 (the bootloader's G#1000_0001 never locked, b1122).
- With the six written after the core muxes (the divider and the mux each with its busy bit waited for): b156, `pd fresh gpu`: the service up, the display composing again 13 ms after, gputest 0 of 4096 pixels differing, the device up a minute later. b157, the stuck case itself: the GPU powered down by hand (`diag pd off g3d`), then a reload: the boot found both domains off (the deny answered E4), powered them on, fenced, and the deck composed.
- The boot's `gpu_fresh` passes `Power::On` after a cold start, a reload or ferros's own restart: a domain found down is powered on.
- **Not after the hv's jump from Android** (`platform::from_android`), where a GPU found down is left down as before. b159, 2026-12-15, the owner's power and volume up in Android with that kernel's `Power::On` on every start: the deny answered E4, no line of the power-on's trail was kept after it, the glass stayed black and the watchdog's cold start came 52 s later. Where it stopped is not known; the next measure is `diag pd on g3d` by hand on a jumped session, which needs the chord pressed in Android (an `adb reboot` there is a cold start, b162).

**The jump from Android, measured by hand (b163 and b164, 2026-12-15; still open).** The owner's chord in Android with the kernel that leaves a GPU down after a jump: the notice on the glass, the session alive.
- `diag pd on g3d-top`, then `diag pd on g3d`: the whole power-on ran, as after a reload (status on in 51 and 45 us, the hard reset at once, the fence 1), and `pd words g3d` then read as on a cold start. So the power-on itself is not what stopped b159.
- The GPU service then failed: its firmware loaded, and "the MCU never raised its global interface" with MMU_IRQ_RAWSTAT G#10000, a bus error on address space 0, the GPU's first reads of gpu-mem. `diag "gpu fence"` held no fault: the S2MPU refused nothing. A second start: "soft reset never completed", the MCU still running.
- A reload onto that state (b164): the S2MPU's deny and fence both answered E2, an invalidation that never completes; `diag pd fresh gpu` there: pd_g3d's power-down never reached off in 8 ms (50 us on a cold session), the APM holding it. A bus transaction of the GPU's that never ends would explain all three; where it hangs is not known.
- Ruled out so far: BLK_NOCL1A, where the GPU's four bus links end (`diag pd nocl1a`): on, its controller option G#F11F_F03F and the links' Q-channel words 2 each, the same on the jumped session and on a cold one. Its other words are not compared yet.
- Next: the rest of NOCL1A's saved words, a jumped session against a cold one: `diag pd words nocl1a` reads all 134 of Linux's `nocl1a_save` (built 2026-12-15, not yet run on a device). The GPU has no SSMT and no SysMMU of its own to compare: the device tree gives it only its S2MPU (zuma-gpu.dtsi `s2mpus = <&s2mpu_s0_g3d>`, G#1EE7_0000).

**The steps, as built 2026-11-29.** The owner, 2026-11-29: after a jump "some shit is down ... GPU"; most jumps find the GPU down (b879, b1121), and a RAM reload always does (b1180), so the GPU stays off until a cold boot. The crowbar now goes on from b1123 (pd.rs `g3d_on`, every step a `gpu fresh:` line, each mux's word before and after):
1. As before: pd_g3d's CONFIGURATION on and STATUS, the secure restore (the G3D CMU not read before it, b1111), `G3D_RESTORE`, both PLLs' words as ABL leaves them, Linux's CON1, CON3, the lock (bit 29) waited for, 2^10 us.
2. PLL_G3D's mux, then PLL_G3D_L2's, each with its busy bit (16) waited for, 2^10 us, before any other CMU access (`mux`; b1116's stall).
3. The embedded part, before the core clock muxes: EMBEDDED_G3D_OUT bit 1 thru the PMU's atomic set alias (G#1546_DCA0), Linux's 280 us, the embedded part's CONFIGURATION on thru EL3, its STATUS waited for, 2^13 us. One that never reads on ends it, the core muxes untouched.
4. A line of what the core muxes switch to, read only: DIV_CLK_G3D_ADD_CH_CLK (G#1EE0_1800), DIV_CLK_G3D_L2_GLB (G#1804, behind COREGROUP_USER), DIV_CLK_G3D_STACKS (G#1810, behind STACKS_USER), both PLLs' CON8 (G#120, G#1A0), each core mux's CON1 (its automatic clock gating, bit 28).
5. The four core clock muxes, COREGROUP_USER (G#630), STACKS_USER (G#640), TOP_USER (G#650), TRACE_USER (G#660), each to its PLL side with its busy bit waited for, 2^10 us; one that stays busy ends it there with no further CMU access.
6. Then `gpu_fresh`'s tail: G3D's S2MPU denied all, the hard reset (RESET_COMPLETED, 2^16 us), the fence to gpu-mem, and now the GPU service from its capsule (`restart_once`, `GPU_FRESH` set), as the boot starts it.

The order of 3 before 5 is ferros's, from b1123 alone. Linux's `embedded_g3d_on` writes the four core muxes first, then EMBEDDED_G3D_OUT, 280 us, the CONFIGURATION and STATUS, and never waits on a busy bit: its mux writes land while busy and the domain's power-on completes them. The guards the trail met stay: no CMU read between the power-on and the secure restore (`CMU_OPEN`, b1111), every mux waited for alone (b1116), an SError taken and named before each firmware call.

Found on the way: Linux's `g3d_save` (flexpmu_cal_local_zuma.h) holds both PLLs' CON2 and CON4 to CON8, DIV_CLK_G3D_ADD_CH_CLK, the shortstop and the bus's DRCG and MEMCLK, not only PLL_G3D's CON2, CON4 and CON5 as said above. ferros writes CON6 and CON7 from ABL's values and neither CON8 nor that divider (never read at ABL); step 4's line gives their values after a power-on. And `embedded_g3d_off` now waits for EMBEDDED_G3D_STATUS off as Linux's sequence does (bounded, 2^13 us), where it waited a flat millisecond: one still on is a power-down the APM holds, and pd_g3d is not asked after it.

The verbs (each refused while a GPU service runs; `diag kill gpu` first):
- `diag pd on g3d`: the power-on above when a domain is down (a GPU found on is kept), then 6: reset, fence, service.
- `diag pd fresh gpu`: the crowbar, beginning with its own power-down as the modem's and WiFi's bring-ups do: a GPU with both domains on is denied and hard reset first (its MCU and cores stopped, so the APM powers down an idle block: b894's lesson), then Linux's off (`embedded_g3d_off`, then pd_g3d's), then the power-on above and 6. On a cold or reloaded session with the GPU on, this tries the power-on without a jump.
- `diag pd on g3d-top`: pd_g3d alone, as before.
- `diag pd cycle gpu`: the crowbar with no service after it; `diag pd words g3d`: the words of Linux's `g3d_save` as they read.
The boot powers a GPU found down on (`Power::On`) since 2026-12-15.

### 2026-12-26: Linux's saved words, a jumped session against a cold one

The Pro, b217, a session jumped to from Android at 14:46 (owner: "any guesses why Husky GPU bringup got stuck on the last Android jump"): both GPU domains off, no GPU service, the display's notice on the glass, as the boot leaves it by design.
`diag pd on g3d` by hand there repeated 2026-12-15 exactly: the power-on ran whole, the S2MPU denied and fenced (G#1 both), the service loaded its firmware and "the MCU never raised its global interface" with MMU_IRQ_RAWSTAT G#10000 and nothing latched in the fence.
Then all 119 distinct words of Linux's `g3d_save` (flexpmu_cal_local_zuma.h: PLLs, the user muxes, muxes, dividers, the gates, every Q-channel control and its DBG_NFO state word) were read there, and again on a cold start thru the bootloader with the GPU service running (b220); both lists are kept under /mnt/Harbor/Android/husky/captures-2026-12-26.
Every control word reads the same in both: the muxes, the dividers, the gates and all the QCH_CON words (G#2), so the guess that ferros leaves some saved control word unwritten is wrong.
The PLLs differ only in what their state says (CON1, CON3).
What differs is ten of the Q-channel state words, G#0 on the jumped session where the cold one reads G#4: GPU, LH_ACEL_SI_D3, PPMU_D3, PPCFW_G3D1, SYSMMU_S0, its PMMU3, and all four SSMT_G3D blocks.
So after the power-on in a jumped session the stream mapping tables and the SysMMU in front of the GPU's memory links are not in the state a cold start leaves them in, with their controls identical: what they have lost is their own registers, which pd_g3d's power-down clears and which Android's drivers write again at each power-on, and ferros's power-on does not.
That fits the bus error with nothing latched in the S2MPU, but it is a reading of ten state words whose two values are not decoded; not shown.
A restart thru the hv's kept seed does not clear the broken state (b218: the S2MPU's deny answered G#E2, no GPU service), so a cold reference needs the bootloader.
Next, on a jumped session: read the four SSMTs' and the SysMMU's own registers after the power-on against a cold start's, and write back what differs.

A second jumped session the same day (b222) against a cold start (b223):
- The S2MPU's own words (CTRL0, CFG, the per-VID enables, VERSION, STATUS, NUM_CONTEXT, the valid VIDs, SYNC_COMP, FAULT_STATUS) read the same on both, after the top domain alone, after the whole power-on, and cold. So the S2MPU has not lost what the kernel can read of it, and the reading above of the ten state words stands unproven.
- The ten state words are not steady before the embedded part is on (top domain only: values from 0 to 7), and after the whole power-on they repeat the first session's pattern.
- `diag pd words nocl1a`, run for the first time: of the 134 words of Linux's `nocl1a_save`, two differ after the power-on on the jumped session: BUS_COMPONENT_DRCG_EN (G#2642_0104) G#3F where a cold start has 0, and NOCL1A_HCHGEN_CLKMUX_CMUREF (G#2640_0840) 1 where a cold start has 0.
- So Android leaves the bus block the GPU's four links end in with its components' dynamic clock gating on, where ABL leaves it off, and ferros's power-on writes the GPU's own side of that (G#1EE2_0104, 0) as ABL has it: the two ends of the links disagree. Whether that is the bus error is the next measure, by hand on a jumped session: both words written to their cold values (`ferros-bridge poke`), then `diag pd on g3d`.
A third session the same day, a jump that found the GPU on (b225, the deny answered 1, the service up): the working case after Android.
- There both ends of the links have the gating on: the GPU's own BUS_COMPONENT_DRCG_EN (G#1EE2_0104) reads G#8000_1FFF and the bus block's G#3F. On a cold start both read 0. On the failing sessions ferros's power-on has written the GPU's to 0 (`G3D_RESTORE`, ABL's value) under a bus block still at G#3F: the one mixed case of the three is the one that fails.
- The ten state words read G#4 there as on a cold start (all but SSMT_G3D1), so G#0 in them goes with the failure, not with Android.
- A correction to the first comparison: its list took every saved word at the CMU's base, so the two system words of `g3d_save` (G#1EE2_0104, G#1EE2_0108) were not in it; they are read by hand here.
- The test, on a jump that finds the GPU down: `diag pd on g3d-top`, the GPU's word written to Android's value (`ferros-bridge poke`), then `diag pd on g3d`; if that fails, the other way round, the bus block's two words to their cold values.
The lists are under /mnt/Harbor/Android/husky/captures-2026-12-26.

## GPU-cached buffers (2026-12-03)

The owner, 2026-12-03: "build it: ferros needs it, Lumis needs it, Photon will like it when we get to beaming"; and the shape of it: "a stack that the GPU flattens into phases; the CPU can touch them and swap them out but shouldn't actually be in the hot path".

**Why.** Every GPU kernel on the Pro moves bytes at 14 to 17 GB/s whatever its arithmetic (Lumis's develop, compose and stack kernels; the present-stage proxy above, 17 GB/s), about a third of what the LPDDR5X gives. Every client's memory has been mapped coherent (MEMATTR index 6, the shared type): each miss of the GPU's snoops the CPU's caches and nothing of it is the GPU's L2's to keep. The proxy above ran 1.06 ms non-cacheable against 0.69 ms with its input GPU-cached; coherent against either was never measured (now the bench's input bit 7).

**The rule.** A buffer may be mapped GPU-cached (index 0: write-back in the GPU's L2, snooping nothing) only when no CPU cache holds a line of it that matters while the GPU uses it:
- **No dirty line.** The CPU never writes it thru its caches while a GPU job may hold it, and the lines of its last CPU write (the kernel's zeroing when it gave the frames included) are in DRAM before the first GPU job. A GPU write at index 0 never reaches the CPU's caches, so a dirty line evicted after the job's end flush writes the old bytes over the GPU's.
- **No stale line read.** Nothing reads it after a GPU write thru the CPU's caches: not the CPU, and not a GPU mapping that snoops them (a snoop that hits answers from the CPU's line, which is how the 2026-11-05 test read the CPU's newer words), unless those lines are invalidated first. Clean lines a CPU prefetcher pulls in thru a write-back mapping are harmless under this: nothing reads them.

In practice: what the GPU writes and the GPU or the panel's engine reads, or what another DMA master writes and the GPU reads. Everything the CPU writes thru its caches and the GPU reads (plan words, queue records, uniforms, kernels' words, CPU-drawn surfaces) and everything the GPU writes and the CPU reads thru its caches stays coherent. The stale-uniforms rule ("Coherency" above, GPU-KISTS.md section 3) is about the GPU's own L2 and holds for both mappings; the GPU's side needs nothing new: every job ends with END_FLUSH (the L2 and the load-store caches cleaned and invalidated, `ferros_gpuq::END_FLUSH`), so at a job's start the L2 holds nothing of a client's and at its end everything it wrote is in DRAM, before its `DONE`.

**Who chooses.** The client that owns the buffer, as it registers it with the GPU service: op 8 on `gpu`. Not the kernel's stamp: the stamp is the kernel's word on what memory a client holds, which the service trusts; the attribute is the client's word on how it uses its own memory, and it reaches nothing of anyone else's (its block's frames and its surfaces in its own space, the phases in the display's), so it rides the request as op 5's camera byte does, and needs no kernel change. A client that breaks the rule reads its own stale bytes and shows its own stale pixels, nobody else's.

**The API** (ferros_sys::gpu): `Cached { phases, surfaces, frames }` (the display's phases; a bit a surface slot; a bit a 2 MiB frame of the caller's block from its start, `set_frames(first, n)`), sent by `gpu::cached(service, &c)` or `Queue::cached(&c)`. On the wire: `[8][flags u8: bit 0 the phases][surfaces u32][n u8][n × (first frame u32, frames u32)]`, the cached frames as runs, `[0]` or `[1]` back. Each request states the whole and what it leaves out is coherent; a client that never sends one is mapped as before, and each new client of a slot starts coherent (and with its camera cached, op 5's default, which a slot's last client could leave cleared until now).

**The service** (payloads/gpu serve.rs `tables`): each leaf takes its attribute from the slot's `Cached`: a block's frames (2 MiB level-2 entries), a surface in its owner's space (4 KiB pages), the phases (2 MiB). A changed declaration makes the tables again and installs them at once when the group runs (LOCK and FLUSH_PT, which clean and invalidate the L2: op 5's path). The windows the display composes stay coherent in its view whatever their owners declared, as does the fixed arena of a kernel from before 2026-11-13.

**Which buffers qualify today:**

| Buffer | On the GPU | Why |
|---|---|---|
| A camera view (since 2026-11-20, op 5) | cached | the camera's DMA writes it, the kernel cleans and invalidates its frames as it gives them (process.rs `cam_ask`), the GPU reads it |
| The display's phases | cached from today; op 86's 6 back to coherent, 5 cached again (the measure) | the CPU maps them non-cacheable (cachemap `DISPLAY_PHASES`, the kernel's own map of them too), so no CPU cache ever holds a line: NEON's writes, the check's reads and the glass console's spans go to DRAM, the GPU's land there at each job's end flush, and the panel's engine reads DRAM, never snooping (GPU-COMPOSE.md knob 17). NEON writes phase j while the GPU writes k ≠ j (GPU-COMPOSE.md R5): disjoint 16 MiB buffers. |
| The display's block | coherent | the front layer, the bake's tables and the kernels' words (the CPU writes, the GPU reads), the check (the GPU writes, the CPU reads). Its workgroup storage (`SHARED_AT`, the layered kernel's scratch) is the GPU's alone and qualifies with the clean below. |
| A client's surface (Lumis's developed frame, Mahere's map, every kist's window) | coherent | the display composes windows on NEON too (the crossover, one frame in 2^5 the other way, every frame step 2 does not take), reading thru its caches: a line kept from one pass would show over the GPU's next write, and the display's coherent GPU read would take that line too. A surface qualifies only when no reader snoops: the display composing it on the GPU alone with its view mapping it cached, or invalidating before NEON reads it. |
| What only the GPU writes and reads in a client's block (Lumis's stack plane in progress, for Lumis to name; scratch; workgroup storage) | cached once its owner opts in, with the clean below | the CPU never touches it |

**The CPU's side.** A CPU that must read a GPU-cached buffer invalidates its own lines of it first (`dc ivac`); a CPU that must write one thru its caches cleans after (`dc cvac`), before the next GPU job. EL0 can do neither (SCTLR_EL2.UCI clear), so either is a kernel service. Today's qualifying buffers need neither: the phases because the CPU's mapping of them is non-cacheable, the camera's view because only the camera writes it and its frames were cleaned as they were given.

The one place a clean is needed is the hand-off of pool frames. The kernel zeroes a GPU block's and a surface's frames as it takes them (frames.rs `take_top`, `dc zva`, and `clean_step`'s zeroing ahead) and leaves the zeros' lines dirty in the CPU's caches; only the camera's take (`clean_invalidate`), the wipe after a jump and the scrub before a reset clean what they zeroed. Under a coherent mapping that is harmless (the GPU's write takes the CPU's line with it); under a cached one a zero line evicted after a job's end flush would overwrite the GPU's bytes. So the kernel's zeroing now cleans what it zeroed (frames.rs `zero`, 2026-12-03: `dc cvac` after each `dc zva` and a `dsb sy` at the end, as `scrub` and `wipe_step` do). It is the zeroing itself and not only `take_top`'s, because every zeroing feeds the frames `take_top` hands out: `clean_step`, `prepare`, `reclaim_step` and `test_frame` mark the frames they zero known clean, and a take hands those out unzeroed. The cost: each frame's 2 MiB written to DRAM when it is zeroed instead of whenever its lines are evicted (the same bytes, sooner), about a tenth of a millisecond a frame zeroed and cleaned (`wipe_step`'s figure) against about 90 µs zeroed alone (`prepare`'s), mostly off the kernel lock. Block frames or a surface may be declared cached only with a kernel from this change on; under an older one, an owner first writes such memory whole thru its coherent mapping (a GPU job, which takes the CPU's lines with it), then declares it cached.

**Measured on the Pro** (2026-12-03, a cold boot on a kernel with the clean above, the attest screen up; SOC_C 44 °C before, 47 after).

The bench (`gpu.bin` spawned with the service stopped, G3D 890 MHz, G3DL2 900 MHz, MIF 2028 MHz; 1M pixels, 8 bytes in and 4 out each, 12 MiB a run; the 16-pixel row is the dispatch's fixed cost):

| Bulk buffers | 16 px | 0 FMAs | 24 FMAs | 48 FMAs |
|---|---|---|---|---|
| non-cacheable (02) | 103 µs | 850 µs | 847 µs | 850 µs |
| GPU-cached (06) | 85 µs | 551 µs | 555 µs | 561 µs |
| coherent (82) | 89 µs | 586 µs | 571 µs | 553 µs |

- **The snoop costs next to nothing here:** coherent is within a few percent of GPU-cached, both about 23 GB/s over the whole run (about 27 with the dispatch taken off), where non-cacheable is about 15. The 14 to 17 GB/s this section began from is the non-cacheable figure, not the coherent one.
- This proxy's input is in gpu-mem, which the CPU maps non-cacheable, so no snoop ever hits a CPU line. A snoop that finds lines (a client's block, written back on the CPU) is not measured.

The display's compose (`gpu` and `display` stored from this commit's tree, compbench 23 with the new third byte: op 86's 6 or 5, then on, for 20 s, a full-screen BAKED window at 120 a second):

| Phases on the GPU | Jobs | The GPU's own a job | The round a job | Left to NEON | By the crossover |
|---|---|---|---|---|---|
| coherent (6) | 2332 | 2310 µs | 2415 µs | 1 | 80 |
| GPU-cached (5) | 2336 | 2184 µs | 2293 µs | 1 | 78 |

- GPU-cached phases take about 5 % off a whole-screen compose (126 µs of the GPU's own a job). The windows it reads stay coherent.
- The render thread's own time was 21 µs a frame either way, and 2392 shows went out in 20 s each way.
- The first coherent run, right after the display's start (its first op 86 on), composed nothing on the GPU: every show went to NEON and the stats counted no job and no NEON frame, so `compose` left at its first test. The same run again later composed as above. That first-ON path is not looked into here.

## The sampler (2026-12-10)

The owner, 2026-12-10, on glyphs kept as 16-bit signed distance maps and sampled at any angle: "we need the sampler anyways, I just do not want any polygonal floating point triangle raster disaster", and "yes, the sampler needs figured out". Built on the host and in the service, and **run on the Pro** the same day (gputest's input 17 on forge 0e975426; what it showed is at the end). Nothing draws with it yet.

**What it is.** No raster, no vertex or fragment stage. A compute kernel's `TEX_SINGLE` (a sample thru a sampler) or `TEX_FETCH` (one texel, unfiltered) is a message to the core's texture unit, as a `LOAD` is one to its load/store unit, and comes back as f32 channels in registers. valhall encodes both for a 2D texture at level 0 (`Builder::tex_single_2d`, `tex_fetch_2d`; the fetch is word for word Mesa's one texture test vector).

**What the instruction reads**, all of it memory in the job's own address space (valhall::tex packs and reads each; the layouts are Mesa's genxml/v11.xml, filled as panvk fills them):
- the job's **resource table**, named by the command stream's SRT register (r0:r1; `tex::srt`: its address, 64-aligned, with the count of its entries in the low six bits): entries of 16 bytes, each a descriptor table by its address and its bytes;
- a **descriptor table**: descriptors of 32 bytes; the instruction's handle (`tex_handle`) names a table and an index for the texture and a table and an index for the sampler;
- the **texture**: format, width, height, and the address of its plane descriptor;
- the **plane**: the texels' address and the bytes from a row to the next;
- the **sampler**: linear or nearest; repeat, edge or mirror off the edge; coordinates 0 to 1 or in texels.
Two formats, 16 bits a channel as the owner's values are: R16 (one channel) and RGBA16 (four).

**Where the descriptors live: design A, the system's clients only.** Two designs were put to the owner. A: the descriptors lie in the client's own block and its job's record carries the resource table's address and count. B: a job carries typed requests (where, width, height, one of a short list of formats, the filter) and the service builds the descriptors in its own read-only memory, so the hardware never reads a descriptor a client wrote, at the cost of room a job that grows with its textures and a format list the service keeps. His answer to "any reason we might want b? and if so, should we support both?" was A ("Prolly a"), and to the order below, "Yup. Works for me!" (typed to the puck-layers session):
0. A now, for the system's own clients only, the display first.
1. A stowed kist gets no sampler yet: the service refuses a job of a kist's that names a table.
2. When a stowed kist needs to sample, it is decided then, with the Pro's measurements: A judged safe for a kist, or B built, the display moved onto it and A removed. Never both.

Why A is enough for a system client: every client's jobs run in an address space of its own that maps only its own memory and the service's read-only pages for it ("Clients kept apart"), so whatever a descriptor names, a table, a plane, texels, is read thru that space or faults there, exactly as a kernel's own `LOAD` of the same address would; and the texture unit only reads. Why a kist waits: the texture unit does more with a descriptor than the load/store unit does with an address. It parses it, and for a compressed format it decodes whatever the plane points at; the service cannot screen a descriptor that lies in memory its client can rewrite after any check. The address space still bounds what is read; what is not known is what the hardware does with a hostile descriptor (a hang or a fault that takes the GPU, and so the glass, from everyone), and the cases below show only that the plain bad ones fail cleanly.

**As built.**
- ferros_gpuq: a job's record has `RESOURCES` (word 2), read only when its `KERNEL` word carries `TABLED` (bit 63). A client from before never wrote word 2, so nothing its block holds there is read as a table; a service from before reads the bit as 2^31 uniforms and refuses the job. `Ring::submit_tabled` (ferros_sys `Queue::submit_tabled`) writes both; `Dispatch::srt` reaches the stream as the SRT pair, 0 for every job without one. No table of the service's own and no count of its own: the count is the register's six bits.
- payloads/gpu (the queue's path; a call names no table): a job naming a table is refused (`S_REFUSED`, the queue goes on, one console line a client) when its client runs as a kist, or when the table does not lie whole in the client's block (`ferros_gpuq::table_within`). The service reads no descriptor.
- The caches: a job's end already invalidates every GPU cache (`END_FLUSH`: the L2 and the load/store caches cleaned and invalidated, the others invalidated), so texels or descriptors the CPU wrote between two jobs are read as written. The texture unit keeps nothing a flush does not reach that input 17 could find: its ramp run again after every bad case came back the same at all 4096 places.
- The emulator (valhall::sim `run_srt`) runs both instructions over the same descriptors, with the Pro's filter (`tex::linear`, which a CPU reference shares; "The filter" below). Host tests: valhall tests/tex.rs (10, among them gputest's own kernel and lattice against the model, every value the same bits), ferros_gpuq tests/ring.rs `a_jobs_resource_table`.
- The SSA layer records a sample: `ssa::sample(slot, s, t, channel)`, one channel of the texture and sampler named by the handle in the caller's uniform `slot`, compiled to two copies into the staging pair and one `TEX_SINGLE`. A recording with a sample has no form (`form::to_vsf` refuses it), because a form is what a stowed kist's kernel is read from and a kist has no sampler.

**What the Pro showed** (gputest input 17 as a system client with a queue, 2026-12-10, forge 0e975426, run by the ferros session; every case's status and the queue's state as below):
0. It runs: a compute job with a resource table and a texture instruction ends done, with no flag in the shader program descriptor for it.
1. A fetch of every texel of a 64 by 64 gradient is the texel, and a nearest sample at 2^14 places off every edge is the model's at every one.
2. **A pointer outside the client's space faults as a load does.** The plane's texels, the texture's plane descriptor, and a descriptor table, each at G#C0000000, which the space does not map: status `S_OUTSIDE` with that address each time (AS_FAULTSTATUS G#8C002C1, G#20E002C1 and G#D002C1, a translation fault in the client's own address space), that client's group ended and nothing else, and the empty kernel done once the queue was opened again.
3. **A malformed descriptor fails nothing.** A texture descriptor of zeros, a sampler named as the texture, an index past its table's bytes, a table past the register's count, and no resource table at all: each job ended done with 0 in its channel, the queue not ended, the empty kernel done after it. The index past the bytes and the table past the count had a whole valid descriptor lying there and still read 0, so the GPU holds an index to the entry's size and a table to the register's count.
4. The service's refusals: a table outside the block, a table of no entries, and any table once the client had made itself a kist, each `S_REFUSED` with the queue going on.

**The filter**, as the Pro's sampler does it and `tex::linear` now models it:
- The place along each axis is rounded to 2^-8 of a texel, to the nearest, a tie to the even one. A ramp of two texels (0 and 65535) at 2^12 places between their centres came back as 257 values, never stepping back, changing first at places 9, 24, 41 and 56, the ends exactly 0 and 1: every place the model's.
- The four texels' weights are whole 256ths that sum to 256, and they are **not** the two fractions' products. With a the fraction along x and b along y (each 0 to 255), the far texel's weight is w = (a b + 128) >> 8, the right one's a - w, the lower one's b - w, the near one's 256 + w - a - b: the product rounded to 8 bits, a half up, and the rest whatever keeps each fraction's own sum. So a sample between four texels is up to half a 256th of the texels' range away from true bilinear.
- How that is known: the first run counted the Pro's values for the gradient against exact products and found 11153 of 16384 places apart, the most by 33257 of 2^24, the first at 388 (the lattice's first place between different texels on both axes: before it the edge holds one axis to a single texel), and 15639, 34761 and 1 with repeat in normalized coordinates. Of the rules tried on the host (each weight cut, rounded a half up, rounded to even; the far one cut, rounded up, rounded to even with the rest by sums; two passes with the middle value rounded) this one alone gives all six numbers, and rounding to even misses the fifth by one (tests/tex.rs `the_weights_are_the_pros`).
- **Confirmed on the Pro** (the second run, 2026-12-11, forge 697e94a9, by the ferros session; kept at /mnt/Harbor/Android/husky/logs-2026-12-10/gputest-sampler-input17-run2.txt): with the model changed to that rule, the gradient's 16384 places are the model's to the bit, linear with edge in texels and again with repeat in normalized coordinates, and so are the ramp, the nearest gradient, the fetch and the four channels. Input 17's verdict fails on any value apart from the model since c392af8d.
- **A texture that read 0: it is the row's length** (run 3, 2026-12-11, boot b87, gputest from 7606ee60; the console in /mnt/Harbor/Android/husky/logs-2026-12-11/gputest-sampler-input17-run3.txt). The second run was to read the four weights off directly: a 2 by 2 texture whose texel (x, y) is all of channel x + 2y. Every channel came back 0 at every place, status done, as a malformed descriptor reads. Run 3 probed one place of it four ways: with rows of 16 bytes (its own two texels and nothing more, the plane 32 bytes in all) it read 0 thru descriptor 7 and thru descriptor 3; with rows of 64 bytes it read the model's weights (168, 24, 56 and 8 of 256) thru both; and descriptor 7 over the four-channel texture's plane read that texture to the bit. So a descriptor's index is nothing, and a plane whose rows are 16 bytes does not read. Run 4 (the same day and boot, gputest from 24185db1; gputest-sampler-input17-run4.txt beside run 3's) read the same four texels with rows of 32, 80 and 128 bytes as well: 32 and 80 read 0, 128 the model's weights. Of the six lengths tried (16, 32, 64, 80, 128, and 208 below) only the multiples of 64 read, so the rule taken from here on is that a plane's rows are a multiple of 64 bytes apart; a length past 128 that is a multiple (192, 256) is not yet tried.
- **The weights, measured each by itself** (run 3): at all 2^16 pairs of fractions every weight is a whole 2^-8 and the four sum to 1; 1280 pairs are the exact products; of the rules for 8 bits, cut fits 1280 pairs, half up 64512, half to even 64896, and the model's all 65536. In normalized coordinates with repeat no pair has other weights. `tex::linear` is the Pro's filter.
- **The GPU's time goes with a job's place in the run, not with its sampler** (run 3): the ramp, the first job, 359 us; the linear gradient after it 4 us; the nearest one 357; linear with repeat 6; the fetch 824; four channels 25; then six gradient jobs back to back with nothing between them but their waits, linear and nearest mixed, 5 to 7 us each. What makes a job long is not found (the first after a pause, by the look of it). And the short readings cannot be the work's whole time: 2^16 samples of four channels, a MiB of answers written, read 28 us. So the stamps are not bracketing all of a short job's work, and no cost should be taken from them until that is understood; a job's round trip is the honest measure meanwhile.
- **A puck's square as a texture** (owner, 2026-12-11: "can we point it at the existing buffer for transforms so we don't have to do the transform ourselves ... the puck was late"). The deck's kernel resamples a square shown at another size or turn itself today: four loads of two words, their bounds and sixteen multiplies a pixel (gpu_deck.rs `item`, `bilerp`). The sampler could do that read: a plane anywhere in the display's GPU space is allowed (a puck's frames are mapped there read-only), a texture instruction takes its handle from a register, so a circle's own descriptor can be named from the arrow table, and one instruction gives the four channels; its weights are 8-bit as the kernel's own are, and a place off the square reads the edge's texel with no bound in the kernel. Not built. It stands on a square's rows reading: a square's row is its side's texels, 8 bytes each, any length. Run 4 sampled a 26 texel square (rows of 208 bytes, descriptor 15) at 1024 places across its edges: status done, and all 4096 values differ from the model, the most by 16736175 of 2^24 (the line does not say they are 0, but nothing else is that far from every value). 208 is no multiple of 64, as the rule above has it. So a square is the sampler's to read only when its rows are a multiple of 64 bytes apart, a side that is a multiple of 8 texels or a stride padded to one; a puck's square today has rows of exactly its side. That is a change to how a square is laid out (ferros_puck, the display's CPU reads, the deck's kernel's own loads), not to the kernel alone, and is not built.

Not built: mip levels, any format but the two, B, and anything that draws with a sample (the glyph maps).

## The glyph tables (2026-12-11; the generator built, nothing on a device)

The owner, 2026-12-11: "I just want a nice system keyboard we can use everywhere that works excellenter. And of course, the glyph table will be built by the CPU ... Signed distance from line edge for all fonts"; "WE generate them and ship them. Of course we keep them uncompressed on disk"; to 64 texels an em, "then I'm down!"; "glyph widths/heights for the map, I'd presume we can crop those?"; and the go: "do that for the text, wherever or everywhere or however you want, I'll take a look on the glass once you get it installed and then we can go from there."

- **The table** (tools/glyph-table): a face's glyphs at 64 texels an em, each texel the distance from its centre to the outline's own curves, positive inside, 2^15 on the edge and 8 texels to either end of 16 bits. One scale a face, so a distance means the same in every glyph. Each glyph cropped to its box and 8 texels of margin, the boxes on shelves across a page 1024 texels wide: rows of 2048 bytes, a multiple of 64 as the texture unit needs ("The sampler", run 4). One VSF: the numbers, the page as a tensor of u16, a section a glyph (its character, its box in the page, the box's place from the pen, the pen's move).
- **Oxanium +glyphs**: 233 glyphs (printable ASCII, tatau's twelve digits, Latin-1, the macrons, the system's own signs; those the face has), a page of 1024 by 660 texels, 1.3 MiB, made in 0.13 s on the host.
- **Checked on the host** (`--check`): a line lettered from the table, read with the Pro's own 8-bit weights, against the outlines' coverage at the same size. At 12, 20 and 32 pixels an em no pixel is a quarter off and the mean is under a hundredth of a pixel's whole; at 64 one pixel is; at 160 the corners round by about a texel of the cell at the shown size (281 pixels past a quarter along a line of 30 characters), which is what a larger cell or a second page for large lettering would buy. ExtraLight reads the same.
- **Not chosen by the owner**: the span (8 texels here), weights from one table by moving the threshold, pages past 256 glyphs, how the shipped copy is packed, where the device keeps it.
- **The page's shape reads on the Pro** (run 5, 2026-12-11, boot b87, gputest from 353a69a3; gputest-sampler-input17-run5.txt): a texture of one 16-bit channel, 1024 by 660 texels, rows of 2048 bytes, texels made in place, sampled at 2^14 places from before its first texel to past its last each way: none differs from the model. The largest read before was 64 by 64.
- **Run 6** (2026-12-11, boot b90, forge fbdc062d; /mnt/Harbor/Android/husky/logs-2026-12-11/gputest-sampler-input17-run6.txt): a puck's square at its largest laid out for the sampler reads right. Four channels of 16 bits, 1347 texels a side, rows padded to 1352 texels (10816 bytes, a multiple of 64), the padding all ones. One to one on every tenth texel's centre: all 65536 values the model's, and every one its texel back as 16 bits, so a one to one read thru the sampler is the pixel to the bit. At 8.7 texels a step from before the square to past its last texel and its padding: all 65536 the model's with the edge held at 1347, so the padding is never read. Status done both times. So the sampler can take every circle's interior from a square whose rows are padded to a multiple of 8 texels (owner, 2026-12-11: "could we point the item interior at the last known good map that's padded to make our sampler happy and always keep it pointed"); the square's layout in crates/puck and the deck's kernel are not changed yet.
- **Where a table lives** follows the owner's ruling on faces (2026-12-08): the attest face's in the display capsule beside its face, the others' in the vault with theirs.
- **The lettering kernel** (payloads/display/src/gpu_letters.rs, 2026-12-11; recorded and checked on the host, loaded by nothing yet): one invocation a pixel of a run's rect. The CPU writes, when the words change, a u16 a pixel column (which glyph's pen slot the column lies in) and a record a glyph (its box on the glass, its box in the page); the pixel samples that glyph and the one to each side and takes the largest value, which is the union's distance where neighbours overlap (owner, 2026-12-11, of kerned letters: "Just set to max of the two"), makes a pixel's eased ramp across the edge of it, and puts the run's colour by that coverage in front of what the layer holds (`under`). Every pixel is written once by one invocation. 193 words, peak 15 registers.
- **Checked** (tools/compose-check `letters`): in the emulator, with Oxanium's own table as the page and a line kerned a fifth tighter than the face sets it so neighbours overlap, in front of random pixels: all 3325 pixels of the run's rect are the CPU reference's to the bit, 624 of them with ink, none written outside.
- **The owner's rulings, 2026-12-11**: keys and letters on the GPU in one step ("keys on the GPU in the same step"); the table shipped as differences from the previous pixel so the release's own packing takes it, raw on disk after the install ("if we ship and do the diff from previous px for our maps, the ROM should compress that itself well, then we just put the uncompressed cropped glyphs on disk during install"). Measured on Oxanium's page under zlib: 443 KiB raw, 338 KiB as left differences.
- **The difference form** (tools/glyph-table `--out`, 2026-12-11): the page's field is `page_differences`, each texel less the one before it in reading order modulo 2^16, checked to sum back to the page before it is written; `--raw` writes `page` itself, as it lies on a device after an install. Oxanium +glyphs, the whole file: gzip -9 leaves 334 KiB of the differences against 438 KiB of the raw page, xz -9 239 KiB against 337 KiB. What packs a release is not measured here.
- **The device's test** (gputest input 18, 2026-12-11): gputest's build.rs makes Oxanium's table, records the display's lettering kernel and runs four cases in the emulator (21.3 px with advances at 0.8, compose-check's own case; 12 px; 64 px with advances at 0.9; 160 px with the glyphs off every edge of the rect), each into a layer of 512 by 128 random pixels; on the device the same words run on the GPU and every pixel of the layer is held against the emulator's. It says how many pixels differ and by how much in a lane; only a job not done or a pixel written outside its rect fails it. Spawn: `ferros-bridge spawn gputest.bin 12 --name gputest --use gpu --dma layers-32` (input G#12, 18).
- **Run 0 on the Pro** (2026-12-11, boot b87, forge 453b9fd3; /mnt/Harbor/Android/husky/logs-2026-12-11/gputest-lettering-input18-run0.txt): every job done, and in all four cases no pixel of the rect differs from the emulator's (3325, 5376, 40032 and 14000 pixels; 624, 1030, 4218 and 2260 lettered, the host's counts), none written outside. So the Pro's GPU letters from the table to the bit of the emulator, and by compose-check of the CPU's arithmetic. GPU time read 408, 38, 38 and 20 us, the first job the long one as in the sampler's runs; no cost is taken from these.
- **The keys** (payloads/display/src/gpu_keys.rs, 2026-12-11; owner: "keys on the GPU in the same step"): one invocation a pixel of the keyboard's rect writes the pixel once, the label (the lettering's `coverage_at`, at its key's own scale) in front of the shift's mark's triangle, the key and the black surround, under only. A pixel finds its key as crates/honeycomb's `nearest` does (the nearest centre of its row and the row below, the column's sag undone) and takes the distance inside the key's edge: the least of its sides', its cap's and, for the bar, its column's distance down to the circle. The face's share, the bevel's line (the first pixel inside the edge, its colour by the side the point is nearest, as honeycomb's draw picks it) and the surround's share all come from distances thru one eased ramp a pixel wide. The CPU writes a record a key (16 words: face, four lines, the label's colour, the sides, the label's scale; `gpu_layout.rs` `key`, `kslot`), the labels' glyph records and a row of columns for each of the five rows of keys, and two numbers a screen column (the sag, the surround's top); the kernel walks no keys and takes no root. 539 words, peak 25 registers. tools/compose-check runs it in the emulator for a keyboard 320 pixels wide, letters and alt with shift: all 60480 pixels of the rect are the reference's to the bit, none written outside, no point a sixteenth of a pixel inside a key given to another key than honeycomb's, a hex's distance within 0.004 px of honeycomb's. The bar's foot is measured down its column, where honeycomb measures across the circle (up to 3.9 px apart deep in a key at that size, the same at the edge's own pixels in the middle of the bar, a little long toward the screen's edges as the caps are). The looks differ from the CPU's draw in the ways a distance differs from a column's cover: the edges are eased, and a bevel line turns its corner by the nearest side. Loaded by nothing yet.
- **The fill** (payloads/display/src/keys_fill.rs, 2026-12-22; owner: "If the GPU isn't up, we fucked up or they need a new device. I'd like as much as possible on the GPU unless timings say otherwise", so the attest screen's keyboard goes to the GPU with the system's): everything the kernel reads, made from a honeycomb `Keyboard` as it stands and a mask of the keys lit. A key's greys are `draw_key`'s own rule (`KEY`, `LIT`, `BAR_KEY`, the bevel's four lines, the tints), the ▲ by the shift's state, each label's glyphs centred on its key's label place. The caller gives the room and the code of a working value; labels that outgrow the glyphs' room refuse the fill. tools/compose-check now runs the kernel over this fill (tinted keys, three lit, letters and alt with shift): all 60480 pixels the reference's to the bit, and looked at as a picture on the host, where it reads as the keyboard. Not yet a module of the display's build: it needs crates/honeycomb there.
- **In the display** (2026-12-22, step 0 of the keys' work): the display's build makes Oxanium's table itself (build.rs `keys_face`, tools/glyph-table's table.rs by its path: 1024 by 660 texels) and ships the page in the display's image as each texel's difference from the one before, with the glyphs' records as a table; it records the keys' kernel beside the others. At its start the display sums the page into its GPU block (keys.rs `load`, 1.3 MiB of u16), writes the resource table, the texture, the sampler and the plane the kernel samples it thru, and loads the kernel into a room of its own (gpu_layout.rs `KEYS_K_AT`). The tables the kernel reads follow the hit map in the block (`keys_layout`): the keys' records, a column's two numbers, the labels' columns, and their glyphs' records, a record a screen column of each of the five rows, since a column names one glyph. The console says `the keys' kernel loaded` with its words, the page's rows and the glyphs. Nothing runs the kernel yet. Builds for the device and for a page; on no device yet.
- **The keys' op and layer** (2026-12-22, step 1; the kernel's load line seen on komodo that day, the keys themselves on no device yet). The keyboard's program (payloads/ahau, the system keyboard and the attest screen alike) hands the display its keyboard as it stands with op 104 (ferros_sys `window::OP_KEYS`): the layout, the page, shift, alt, the keys lit, the tints, the bar's words, and whether it stands on the black surround (the system keyboard does, the attest screen's keys stand on its own ground). The display makes the same honeycomb for its glass, fits the bar to the glass the eye sees, fills the tables and runs the keys' kernel over the keyboard's rows into a layer of its own (`deck_layout`'s `keys_layer`, a screen of canvas pixels), one job. The windows' kernel reads that layer as one more window directly in front of the keyboard's own (gpu.rs `eligible`), so it is in the capture as well. Nothing is published by the op: the program's next show of its window is the frame, and it sends the keys before that show. The keys go down when the program says so (a screen drawn again from nothing, the update screen) or when its window leaves the glass. The console says the job's GPU time at the first job and at every power of two after, with the labels' characters that had no glyph.
  - **In this step ahau still draws its keys** into its window as before, under the layer: a display that refuses the op leaves today's keyboard on the glass. That drawing (the boards, the labels thru the display, the tint pass) goes in the next step, once the GPU's keys have been seen on a device; it is not to ship past it (owner, 2026-12-22: no CPU path kept behind the GPU's).
  - **The face's table** holds every character the keyboard's pages show (tools/glyph-table `characters`, twelve added: 247 glyphs, 710 rows); tools/compose-check runs the kernel over the letters and each page of symbols and fails on a label with no glyph.
  - **Not yet**: the keys on the hit map from the layer (touches still follow ahau's own pixels, which are still there); the keyboard docked under the deck, which still shows ahau's pixels alone; a frame the cores compose (a blend mode, a layered window, more than four windows) shows ahau's own keys in this step and would show none after the next.
- **Not built**: ahau's own drawing gone, the keys owned on the hit map from their layer, the docked keyboard from the same layer.

## A job past its guard (2026-12-28; the measure run 2026-12-30, a barrier tried)

On husky the display's deck job (455 by 455 pixels, one phase) passed its guard of 1024 ms twice, on 2026-12-27 and after a cold start on 2026-12-28, each time about twenty seconds into the Satellite puck's loop.
The service said CS_FAULT 0, CS_FAULT_INFO 0 and CS_STATUS_CMD_PTR 0, and no address space had faulted.
That says nothing of where the job stood: the firmware writes a stream's status words only when asked (CSG_REQ's STATUS_UPDATE, bit 5) or when it suspends the group, so the pointer read 0 whatever the stream had done.
The display then gives its circles up for its life (payloads/display gpu.rs), so every puck shows its icon and each pushed square redraws the deck whole.

So the guard's branch (serve.rs `reap`) now asks for the status first, 64 ms at most, and says three more lines before it ends the group. Nothing else changes.
- **The job and its stream:** the job's number and sequence, how long since the service took it, how many are in flight on the slot; the stream's insert as the firmware's page holds it and as the service counts it, its extract and its active word; then CS_STATUS_WAIT, CS_STATUS_REQ_RESOURCE, CS_STATUS_SCOREBOARDS, CS_STATUS_BLOCKED_REASON and CS_FATAL, marked fresh or not updated.
- **The requests:** CS_REQ against CS_ACK, CSG_REQ against CSG_ACK, the group's doorbell and interrupt words, CSG_STATUS_EP_CURRENT, CSG_STATUS_EP_REQ, CSG_STATUS_STATE, and the global request, acknowledge and doorbell words.
- **The GPU:** GPU_STATUS, SHADER_READY against SHADER_PRESENT, SHADER_PWRTRANS, SHADER_PWRACTIVE, TILER_READY, L2_READY, MCU_STATUS, the raw GPU and job interrupts, GPU_FAULTSTATUS, the clock's want and the jobs in flight over every slot.

**Run on husky, 2026-12-28 08:56** (73363c51, Satellite's loop playing, the SoC at 86 °C): the status was fresh, the stream stood one job short of its insert (extract G#3B9700 of G#3B9800, CS_STATUS_CMD_PTR G#10001700), the group was started and held its seven cores' endpoints (CSG_STATUS_EP_CURRENT 7), and no shader core was powered: SHADER_READY 0 of G#1110055, SHADER_PWRTRANS 0, SHADER_PWRACTIVE 0, with the tiler, the L2 and the firmware up.
So the firmware held a job for cores it had switched off and was not switching on. Why is not known; two things stand beside it, neither measured apart: the service sets the cores' power-off delay to a frame and a quarter of the shortest frame spacing seen, and the loop's jobs come farther apart than that, so the cores go off after nearly every job; and the device was hot both times.
The three lines were longer than a console line's 200 bytes and lost their ends (the wait words among them), so they are six shorter ones since, with the power-off delay as the firmware holds it and how long the GPU had been without a job when this one was taken.

How to read them:
- extract equal to insert with CS_STATUS_BLOCKED_REASON 0: the stream ran every word, so the job's last word (its sequence) or its interrupt was lost on the way back.
- extract behind insert with CS_STATUS_WAIT's scoreboard bits set (BLOCKED_REASON 1): the stream waits on a compute job the cores never finished; SHADER_READY and SHADER_PWRTRANS say whether they were powered.
- BLOCKED_REASON 5 (a resource) or CSG_STATUS_EP_CURRENT 0: the group asked for cores and was given none.
- the status "not updated in 64 ms" with GLB_DB_REQ unlike GLB_DB_ACK: the firmware itself stopped answering, and MCU_STATUS says whether it still runs.
- CSG_ACK's state not 1 (START): the firmware had already suspended or ended the group.
**The fourth guard, with the six lines whole (husky, 2026-12-29, a bar job of 18 by 13 pixels):** the same shape as the three before. Insert G#751800, extract G#751700; STATUS WAIT 0, BLOCKED_REASON 0, REQ_RESOURCE 1; STATUS_STATE 1, the group idle by the firmware's word; SHADER_READY 0 of G#1110055 with nothing in transition, the tiler and L2 on. New in it: the cores' power-off delay was 10063 us, and the job before landed 289 us after this one was taken, so the job was rung while the one before was still in flight. So the stream is not waiting on anything, and the firmware holds a group with work to be idle.
Two readings are left, and the next guard separates them: the service now rings the stream's doorbell once more before it ends the group and says what follows in 64 ms ("slot k's doorbell rung again"). If the job runs, the first ring was lost between the stream's last look at its insert and the firmware's calling the group idle, and the mend is the service's (a ring whenever a job is taken with one in flight is not enough: this was one). If it does not, the cores do not come on for a ring at all. The group is ended either way.

**The second ring runs the job (husky, 2026-12-30, kernel 497AB5CE, d9eb4139's measure):** sixteen guards read that morning, all on slot 0 (the display's deck jobs), every one the same: the stream one job short of its insert, no shader core on, the job taken 300 to 2700 us before the one before it landed, and at the second ring "the job ran" within 470 to 530 us with every core on. So the cores come on for a ring, and the first ring did not make the firmware see the new insert.
The rate before any change: fourteen guards in the 434 s before the service was restarted, over about fourteen thousand deck jobs, each a one-second hold of the deck's GPU work (the display says "a deck frame was not composed").
**The mend tried:** `append` wrote the insert to the user-IO page (Normal non-cacheable memory) and rang the doorbell (Device memory) with no barrier between the two stores; the one barrier it had stood before the insert, ordering the ring's words and not the insert itself. A `dmb osh` now stands between the insert and the doorbell, as Linux's `writel` puts one before every register write.
With it: no guard in the 457 s after the restart, over about nine thousand deck jobs, where the rate before gives nine. That is one run on one device, the deck drawing at about ten frames a second and Satellite's loop not playing; a guard seen with this build would say the barrier is not the whole of it. The second ring and its lines stay in.

