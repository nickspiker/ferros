---
name: gpu-online
description: "Mali-G715 CSF online under ferros 2026-11-04 night (payloads/gpu): MCU boots r52p0 firmware, ping, group+queue, a 3-instruction CS job writes G#CAFEF00D; gpu-mem at G#B400_0000; traps (secure carveout at G#B600_0000, arc-offset syscall buffers)"
metadata:
  node_type: memory
  type: project
  originSessionId: a83238a3-4495-4510-b376-d5e6ba884c36
  modified: 2026-11-05T05:02:42.617Z
---

GPU online 2026-11-04 night (GPU.md "Online"): `payloads/gpu` (native, `bridge spawn gpu.bin --name gpu --dma gpu-regs --dma gpu-mem --store gpu`) does kbase r52p0's sequence and runs a CS job (MOVE, MOVE32, SYNC_SET32) that writes G#CAFE_F00D in ~140 us; cold boot verified. Spec with file:line for every value: scratchpad gpu-spec.md (session), condensed into GPU.md.

Kernel side: `gpu-regs` (G#1F00_0000 16 MiB, EL0), `gpu-mem` (G#B400_0000 32 MiB NC, top of the old big pool), vault `gpu.fw` (mali_csffw-r52p0.bin from husky vendor.img, Harbor /mnt/Harbor/tmp/husky-gpu), G3D S2MPU fenced to gpu-mem, `pd::gate_at_boot` no longer gates the GPU (~50 mW).

**Traps:**
- The secure DRAM carveout starts at G#B600_0000 and no device-tree node shows it: writes vanish and reads take a synchronous external abort (DFSC G#10).
- (2026-11-04) A pointer into a DMA region passed as a syscall buffer was masked into the arc and overwrote the process's own code. Since 2026-11-08 a buffer in one of the process's own DMA regions is used directly and anything else traps ([[syscall_buffers_resolve_or_trap]]).

**How to apply:** take command-stream and descriptor layouts from Mesa's v11 genxml (on Harbor). Confirmed on the device: MOVE48, MOVE32, SYNC_SET32, STORE_MULTIPLE, WAIT, REQ_RESOURCE, SET_STATE_IMM32, RUN_COMPUTE, FLUSH_CACHE2.

**Next:** a resident `gpu` endpoint (each client its own AS and group), then tapuwae as a shader ([[tapuwae-neon-then-gpu]]).

**Compute works** (same night): a 3-instruction Valhall shader runs 16 and 16384 invocations, and a 26-instruction Mandelbrot kernel (divergent float loop, BRANCHZ.reconverge) is bit-exact against the CPU (ferros-mandel-spec.md on Harbor). The words with their sources are at Harbor /mnt/Harbor/tmp/mesa-panfrost/ferros-compute-spec.md. Mesa's genxml (v10/v11/v12), cs_builder.h and ISA.xml are fetched there too.

**More traps:**
- Pad every submission to 64 bytes: the CS front end caches the ring's 64-byte line, so a job that starts mid-line runs as stale NOPs.
- A 32-bit sync object is 8 bytes: SYNC_SET32 zeroes the next word.

**Coherency (2026-11-05):**
- The GPU snoops the CPU's caches both ways when its page tables map the memory coherent (MEMATTR index 6 shared + SH both) with COHERENCY_ENABLE left at none (31). Setting ACE-Lite (0) broke all access.
- So there's no dc cvac or copy for CPU↔GPU sharing; only the S2MPU fence must admit the region.
- Clocks: ABL leaves the GPU at 150/160 MHz (`diag dvfs set 8 900000` then `set 7 890000` for the top). The present pass is memory-bound (MIF).
- The present-stage kernel (92 instructions) spec is in Harbor /mnt/Harbor/tmp/mesa-panfrost/ferros-present-spec.md (with its model in the session scratchpad).
- (2026-11-19, ferros_clip gpu) One invocation's stores to one address do not land in the order they were made: a kernel that stored a growing word at every step left about 40 of 393k invocations a frame with an older value, different ones each run (the emulator never shows it). Store each address once, or send the not-yet-final stores to a scratch word in the same cache line. And valhall's SSA recorder is one global: two threads recording at once corrupt each other (host tests take a lock).
- (2026-11-20, the 8a, branch gpu-kists-lumis) A group ended mid-job leaves that job's writes dirty in the GPU's L2 (no end-of-job flush runs); the next client's flush writes them back after the frames may be someone else's. Flush the caches (GPU_COMMAND FLUSH_CACHES G#2_3304, wait GPU_IRQ bit 17) after ending a group with a job in it, before its memory goes. `diag "gpu fence"` reads the GPU S2MPU's latched fault with both address words and clears it. The GPU's timestamp (GPU_TIMESTAMP G#98) is the CPU's counter; STORE_STATE stamps give per-job GPU time. Shader cores power down 800 us after idle: a job a frame pays about 0.35 ms of power-up. A gpu-clock turn is about 566 us of the kernel's core.

**GPU after a RAM reload (2026-11-25, b1180):** a RAM reload leaves pd_g3d off ("gpu: G3D's S2MPU denied all after the jump: G#E4 (E4 = pd_g3d off)"), and the kernel deliberately starts no GPU service without a proven power-on ("gpu fresh: a domain down: left down and denied, no GPU service"). Every GPU client (display, Mahere, Lumis) then draws on the CPU: Mahere full-screen 280 to 340 ms a frame, ~2 fps. A cold boot finds g3d up (b1179: configuration G#1, hard-reset and fenced). So after a reload the GPU is off until a cold boot; the real fix is the pd_g3d power-on from ferros (owner 2026-11-21 "GPU + hardware after a jump"), still open.

**GPU-cached buffers measured (2026-12-03, commits 456778a6, f53a9555, 050a3afa):** op 8 `Cached` on `gpu` lets a client map its own memory write-back on the GPU (MEMATTR index 0) instead of coherent (index 6, the default); the kernel's frame zeroing now cleans (`dc cvac`) so no dirty zero line can overwrite a GPU write. The bench on the Pro (G3D 890 MHz, MIF 2028 MHz, 12 MiB moved): non-cacheable about 15 GB/s, GPU-cached and coherent both about 23 GB/s, within a few percent of each other. The 14-17 GB/s ceiling seen before was the non-cacheable mapping, not the snoop. Cached phases took about 5% off the display's whole-screen compose (2184 vs 2310 us a job). So coherent stays the default and cached memory is not a big lever; the one unmeasured case is a snoop that finds CPU lines (the bench input in a CPU write-back block). docs/GPU.md "GPU-cached buffers" has the tables.
