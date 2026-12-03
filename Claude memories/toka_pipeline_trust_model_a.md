---
name: toka_pipeline_trust_model_a
description: Trust model A (device compiles everything it runs, never trusts precompiled capsules); toka bytecode = WASM forked + extended (i128, 64-bit addresses, spirix Scalar/Circle) at both ends of the rustc/LLVM pipe; no off-device masking pass; native aarch64 capsules are dev-only
metadata:
  type: project
---

Decided with the owner 2026-10-15:
- **Trust model A**: ferros compiles every program it runs (code arrives as bytecode; the on-device toka compiler emits masked native code). "No reason to trust pre-compiled capsules." So no off-device LLVM masking pass and no NaCl-style verifier — masking lives in the on-device compiler.
- **Priority (owner, 2026-10-15): cover the real hardware 1:1 first** — the crypto/NEON/wide/SVE2 instructions these cores implement (CPU-FEATURES.md, read from the ID registers: AES+PMULL, SHA1/2-512/3, SM3/4, CRC32, LSE incl. 128-bit CASP, DotProd, I8MM, FP16/BF16, SVE2+crypto, MTE3, PAuth2/BTI; no RNDR). spirix Scalar/Circle instructions wait until hardware runs them natively.
- **toka bytecode = WASM forked and extended**: fork LLVM's WebAssembly backend + rustc's wasm target into a toka target and grow both ends together — native i128/u128, 64-bit addresses (from memory64), then spirix Scalar / Circle as first-class value types with their ops. Plain WASM stays a valid subset (other languages' ingress).
- **Native `aarch64` capsule sections are dev-only** (hardware bring-up); a production build should refuse them. A cheap `aarch64-unknown-ferros` target spec (ABI: x27/x28 reserved, no rodata pointer tables) is still useful for the kernel and bring-up drivers.
- Order agreed earlier stands: native bring-up through the first Photon beam, then the toka pipeline; drivers stay behind `ferros_sys` so the move is a recompile.

**Reaffirmed 2026-11-26** (owner: "Still seems like we basically ship WASM", after asking whether stripped source is the smallest stage). Measured on Photon's ferros dev build, zstd -19, assets (24.5 MB, ship regardless) excluded: stripped Rust source 75 MB / 8.8 MB compressed (8.1 without std); MIR text 1.58 GB / 95 MB; LLVM bitcode (no debug) 259 MB / 86 MB; native .text 17-19 MB / 7.0 MB. Source ties native; every middle stage is ~10x. Source rejected because the device would need all of rustc and would run build.rs/proc macros; AST/HIR/THIR/MIR are rustc-internal and unstable. ferros-as (host masking assembler, 2026-11-26) is the bridge until the toka back end runs.
**Back end = Cranelift, forked** (owner 2026-11-26: "Crainlift it is! Let's build it!"). Fork at /mnt/Harbor/Code/wasmtime (v51.0.0 + ferros commits on `main`, LOCAL ONLY, not on GitHub until the owner says): shared setting `ferros_mask` masks at emission (aarch64/inst/ferros.rs). toka crate at ferros/toka (own workspace/lock, path deps ../../wasmtime). M0 done 2026-11-26 (forge 62a1f47d): .wat + rustc wasm32 crate checker-clean in ring/fixed/bti/exact; nothing run yet. M1 (image on device: entry stub, svc intrinsic, arc layout) needs an owner design first. docs/TOKA.md is the design doc.

Related: [[ferros_process_model_husky]], [[photon_on_ferros_no_bootstrap]].
