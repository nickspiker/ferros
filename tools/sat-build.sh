#!/bin/bash
# The satellite puck for a ferros device (std/sat, docs/PUCKS.md): the std/sat package on the ferros target, std from the ferros-rust fork, then the flat image the kernel loads.
# std/sat names Mahere's crates by path (a sibling of this tree) and ferros's own puck, sys, glyphs and rt crates.
# FERROS_SAT_SOURCE (`http://host[:port]`, no slash at the end) is where the built puck fetches its spans and blocks; without it the puck says so on the console and its circle keeps its icon. It is the build's alone and never written in this tree.
# Pass extra cargo arguments after the script name.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
pkg="$here/std/sat"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$pkg/target/ferros}"
target=aarch64-unknown-ferros

export __CARGO_TESTS_ONLY_SRC_ROOT="$here/forks/rust/library"
export CC_aarch64_unknown_ferros=aarch64-linux-gnu-gcc
export AR_aarch64_unknown_ferros=aarch64-linux-gnu-ar
export CFLAGS_aarch64_unknown_ferros="-ffreestanding -fno-stack-protector -fno-builtin -mbranch-protection=none -ffixed-x24 -ffixed-x25 -ffixed-x26 -ffixed-x27 -ffixed-x28 -O2 -isystem $here/tools/std-sysroot/include"
export CARGO_TARGET_AARCH64_UNKNOWN_FERROS_RUSTFLAGS='--cfg getrandom_backend="custom"'
cd "$here"
"$here/tools/std-fresh.sh" "$CARGO_TARGET_DIR"
cargo +nightly build -Zjson-target-spec -Zbuild-std=core,alloc,std,panic_abort -Zbuild-std-features=compiler-builtins-mem \
    --manifest-path "$pkg/Cargo.toml" \
    --target "$here/targets/$target.json" \
    --release --bin sat "$@"
"$here/tools/std-fresh.sh" "$CARGO_TARGET_DIR" built
out="$CARGO_TARGET_DIR/$target/release/sat"
aarch64-linux-gnu-objcopy -O binary "$out" "$out.bin" && echo "$out.bin: $(stat -c %s "$out.bin") bytes"
# The source is the build's alone (std/sat/src/puck.rs `SOURCE`): without it the fetching code is compiled out, and the image shows its icon and fetches nothing.
# Said here because the capsule's version comes from Cargo.toml either way (2026-12-29: an image with no source is A#2245496 bytes against A#3896696 with one).
[ -n "${FERROS_SAT_SOURCE:-}" ] && echo "built to fetch from $FERROS_SAT_SOURCE" || echo "built with NO source (FERROS_SAT_SOURCE is not set): this image fetches nothing" >&2
