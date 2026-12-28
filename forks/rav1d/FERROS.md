# rav1d, ferros's copy

rav1d 1.1.0 as crates.io holds it (the Rust port of dav1d, BSD-2-Clause, `COPYING`), with the changes listed here and no others (owner, 2026-12-28, of the fault below: "another fork we need to make and fix").
A package takes it with `rav1d = { path = "../../forks/rav1d" }` under `[patch.crates-io]`.

## Changes

0. `src/decode.rs`, `rav1d_submit_frame`'s `on_error`: the frame header is read only if it is still there.
   With one frame thread, a frame that fails to decode comes back thru `rav1d_decode_frame_exit`, which takes the frame's header, and `on_error` then unwrapped it.
   The panic is inside `dav1d_send_data`, an `extern "C"` function, so it cannot unwind and the process ends: any stream with a frame the decoder declines ended its reader.
   Found by tools/sat-fuzz on its first run (every worker dead within three cases); with the change, 262144 cases under the address checker with no panic and no death (docs/PUCKS.md "The decoder under damage").
