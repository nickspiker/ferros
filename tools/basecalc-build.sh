#!/bin/bash
# basecalc for a ferros device as a ferros process, a kist (docs/KISTS.md "basecalc"): the std/basecalc package (basecalc's own engine, its library without the terminal, behind the kist's keypad under fluor's ferros host) on the ferros target, std from the ferros-rust fork, then the flat image the kernel loads.
# std/basecalc names basecalc, fluor, vsf and kete by path (siblings of this tree), and basecalc names spirix the same way; the engine library is on basecalc's main (since 2026-11-23, 90cb1b6).
# libc with a ferros arm is std/basecalc's own patch (its Cargo.toml), so the host's tests and this build share one lockfile.
# The engine's numbers are Spirix's (pure Rust) since 2026-12-15: until then they were rug's over GMP, MPFR and MPC, which this script built in C first.
# Pass extra cargo arguments after the script name.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
code=$(cd "$here/.." && pwd)
# In a worktree of ferros (.claude/worktrees/<name>) the siblings are four levels up.
[ -d "$code/ferros/forks/rust" ] || code=$(cd "$here/../../../.." && pwd)
pkg="$here/std/basecalc"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$pkg/target/ferros}"
target=aarch64-unknown-ferros

export __CARGO_TESTS_ONLY_SRC_ROOT="$code/ferros/forks/rust/library"
export CC_aarch64_unknown_ferros=aarch64-linux-gnu-gcc
export AR_aarch64_unknown_ferros=aarch64-linux-gnu-ar
export CFLAGS_aarch64_unknown_ferros="-ffreestanding -fno-stack-protector -fno-builtin -mbranch-protection=none -ffixed-x24 -ffixed-x25 -ffixed-x26 -ffixed-x27 -ffixed-x28 -O2 -isystem $here/tools/std-sysroot/include"
export CARGO_TARGET_AARCH64_UNKNOWN_FERROS_RUSTFLAGS='--cfg getrandom_backend="custom"'
profile=${BASECALC_PROFILE:-release}
cd "$here"
profile_flag=$( [ "$profile" = release ] && echo --release )
"$here/tools/std-fresh.sh" "$CARGO_TARGET_DIR"
cargo +nightly build -Zjson-target-spec -Zbuild-std=core,alloc,std,panic_abort -Zbuild-std-features=compiler-builtins-mem \
    --manifest-path "$pkg/Cargo.toml" \
    --target "$here/targets/$target.json" \
    $profile_flag "$@"
"$here/tools/std-fresh.sh" "$CARGO_TARGET_DIR" built
out="$CARGO_TARGET_DIR/$target/$profile/basecalc"
aarch64-linux-gnu-objcopy -O binary "$out" "$out.bin" && echo "$out.bin: $(stat -c %s "$out.bin") bytes"
