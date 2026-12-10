# ferros — Claude Code Project Instructions

## What This Is
ferros is a mobile OS distilled down to what an OS actually is, in Rust; inspired by Redox OS, but its own kernel, sharing no code with it. Ring memory, hardware key storage, killswitch ready. See README.md for full overview. The design documents live in docs/ (one per subsystem: BOOT, HV, VAULT, DISPLAY, …), the ferros.org source in web/.

## Conventions
- All numeric output uses `[base36]#[number]` format (G# for hex, A# for decimal) — NEVER use 0x prefix
- Pure Rust in the hypervisor, kernel, seed, runtime and payloads: no C. Four hand-written `global_asm!` entry stubs (hv header/copy, kernel `_entry`, seed start, ferros_rt `_entry`) and one chainlifted listing (kernel/keyreg/keys.s: safe Rust lifted to assembly by tools/keyreg-lift.sh, audited, frozen). std processes (tools/std-build.sh) may link C crates (blake3 NEON, PQClean) through the cc crate. `unsafe` only at audited hardware boundaries
- Binary OCD: powers of 2 for counts, timeouts, loops
- EWE encoding on disk — no fixed-width integers on persistent storage, ever
- Write-verify-then-mirror protocol for all persistent writes
- Dozenal versioning: Zil(0), Zila(1), Zilor(2), Ter(3)
- USB comms use serialized VSF + Photon Transport (not CDC-ACM)

## Build
```bash
# Pixel 8 (default)
cargo build -p ferros_kernel --target aarch64-unknown-none --release

cargo run -p ferros-mkimg -- boot target/aarch64-unknown-none/release/ferros_kernel -o ferros.img
cargo run -p ferros-bridge -- reload target/aarch64-unknown-none/release/ferros_kernel
```

## Target Hardware
- **Pixel 8 Pro** (husky, Tensor G3, serial in memory) — PRIMARY. ARMv9, EL2 via `fastboot oem pkvm disable`. Boots cold from ABL (tools/husky-cold.sh); the Linux handoff (tools/husky-hotload.sh) is for register captures. Not "Pixel 8"/shiba/G9BQD — that was the original purchase note.
- **M1 MacBook Air**: REMOVED 2026-12-10 (owner: the first desktop target, a ways away, the design changed; git history keeps the old bring-up).
- **Fairphone 5** (QCM6490) — DROPPED. Bricked + Qualcomm security restrictions. Do not touch.

## Architecture
- `ferros_seed` — trust anchor (self-verify, kernel ring scan, jump)
- `ferros_kernel` — bare-metal aarch64 kernel (no_std); feature flag: `pixel8` (default)
- `ferros_hal` — HAL trait definitions (`UsbBulk`, `UsbEvent`) + shared utils
- `ferros_cable` — Photon Transport (blast mode, per-chunk BLAKE3)
- `ferros_vault` — persistent object store (tract, plow, HAMT, spine)
- `ferros_ledger` — categorized event chain, VSF from entry zero
- `tools/ferros-bridge` — host-side USB bridge (diag, reload, reboot)
- `tools/ferros-mkimg` — ELF to boot.img
- `tools/ferros-install` — partition tool (resize, create, format, genesis, kernel, seed)

## Founding rules (owner, 2026-11-23: every session and agent reads these first)
The design premise is unlimited and compact. Check every change against these before starting, and bring anything that touches them to the owner as a design first.
1. **One branch, one line, one checkout, every repo.** ferros is `forge` only, on origin and at /mnt/Harbor/Code/ferros, kept current. No branches, no worktrees, no stashes, no per-agent farms. Commit straight to forge (fetch, rebase, push) under the git lock (`target/farm/GIT-LOCK`).
2. **The seed is the only fixed-size thing on storage, and it runs on every boot.** Everything else lives in the vault and rotates with it: the kernel ring, the logs, the kernel's own store, settings, stills, clips. Build to the existing specs (RING.md, SEED.md, VAULT_ROOT.md, VAULT.md), never a parallel design. The one exception: RAW video's fast write, one copy split across both rings with a marker, no read-back.
3. **No fixed ceilings anywhere.** No preset sizes, windows, regions or tables on storage, and no declared caps on memory: a process gets RAM and space as it uses them, up to what the device has. As wide as it needs and no wider, like VSF. Running out is a clear refusal, never a guessed constant.

## Do NOT
- Commit **unfiled** patent material from `Intellectual Property/`. As of 2026-08-20 **all patents are FILED** (ISOMEM provisional on file with USPTO, etc.), so that directory is public and committable (`.tex`/`.pdf`/`.ots`/figures; Latex build artifacts stay gitignored). This guard only re-arms if genuinely new, unfiled patent work ever appears — then ask before committing, since a public push is irreversible.
- Use 0x prefix for numbers
- Add cleanup code, destructors, or shutdown procedures in critical paths
- Touch FP5/QCM6490-specific code — it's dropped

