#!/bin/bash
# Mahere for a ferros device as a ferros process, a kist (STD-TARGET.md): Mahere's touch-device app (mahere-device, the app its Android build runs, over the same crates as its desktop) under its ferros shell (mahere-ferros) on the ferros target, std from the ferros-rust fork, a development build, then the flat image the kernel loads. Mahere's manifests carry the cfg(target_os = "ferros") arms; this script adds only what a published crate cannot say yet: fluor and kete from their source trees (fluor's host-ferros and kete's ferros vault are not published), valhall from this repo (the map's GPU kernel, never published), libc with a ferros arm, and a lockfile of the ferros build's own (mahere/ferros/Cargo.lock) so Mahere's Cargo.lock stays as its desktop and Android builds want it. Pass extra cargo arguments after the script name.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
code=$(cd "$here/.." && pwd)
# MAHERE, FLUOR and KETE name other trees (a worktree of any) in place of the siblings.
# vsf is patched to the sibling too: fluor and kete name it by path, Mahere by version, and without the patch the image linked both, each with its own 8.9 MB text codebook (the Mahere session, 2026-12-08: two identical HUFF blobs in the ELF).
mahere=${MAHERE:-$code/mahere}
fluor=${FLUOR:-$code/fluor}
kete=${KETE:-$code/kete}
export __CARGO_TESTS_ONLY_SRC_ROOT="$code/ferros/forks/rust/library"
export CC_aarch64_unknown_ferros=aarch64-linux-gnu-gcc
export AR_aarch64_unknown_ferros=aarch64-linux-gnu-ar
# No branch protection in the C: Fedora's cross gcc defaults to pac-ret, and its PACIASP/AUTIASP would sign with the pointer-authentication keys, which hold shares of the ira and wairua (the kernel keeps them switched off for EL0 as well, cachemap.rs).
# The registers the target reserves (targets/aarch64-unknown-ferros.json: x24 to x28; x28 the arc base and x27 its mask, which ferros_rt reads) are reserved in the C too (2026-11-17, the Pro: gcc used x27 and x28 freely in PQClean, so a C KEM calling back into Rust for its random bytes made ferros_rt read a C value as the arc base, and the entropy syscall trapped on an address below the arc, killing every CLUTCH encapsulation).
export CFLAGS_aarch64_unknown_ferros="-ffreestanding -fno-stack-protector -fno-builtin -mbranch-protection=none -ffixed-x24 -ffixed-x25 -ffixed-x26 -ffixed-x27 -ffixed-x28 -O2 -isystem $here/tools/std-sysroot/include"
export CARGO_TARGET_AARCH64_UNKNOWN_FERROS_RUSTFLAGS='--cfg getrandom_backend="custom"'
export CARGO_TARGET_DIR="$mahere/target/ferros"
# Release by default (owner, 2026-11-11, Mahere on the Pro: "DAAAAMNNNN is it SSSLLLOOOWWW!": the development build ran every pixel loop unoptimised over 4 Mpx a frame); MAHERE_PROFILE=debug for a development build.
profile=${MAHERE_PROFILE:-release}
profile_flag=$( [ "$profile" = release ] && echo --release )
cd "$mahere"
"$here/tools/std-fresh.sh" "$CARGO_TARGET_DIR"
cargo +nightly build -Zjson-target-spec -Zbuild-std=core,alloc,std,panic_abort -Zbuild-std-features=compiler-builtins-mem \
    --target "$here/targets/aarch64-unknown-ferros.json" \
    --config "resolver.lockfile-path='$mahere/ferros/Cargo.lock'" \
    --config "patch.crates-io.fluor.path='$fluor'" \
    --config "patch.crates-io.kete.path='$kete'" \
    --config "patch.crates-io.vsf.path='$code/vsf'" \
    --config "patch.crates-io.valhall.path='$here/crates/valhall'" \
    --config "patch.crates-io.libc.path='$code/ferros/forks/libc'" \
    --config "patch.crates-io.ferros_fluor.path='$here/crates/fluor'" \
    --config "patch.crates-io.ferros_theme.path='$here/crates/theme'" \
    --config "patch.crates-io.ferros_sys.path='$here/crates/sys'" \
    -p mahere-ferros --features fluor/host-ferros $profile_flag "$@"
"$here/tools/std-fresh.sh" "$CARGO_TARGET_DIR" built
out="$CARGO_TARGET_DIR/aarch64-unknown-ferros/$profile/mahere"
aarch64-linux-gnu-objcopy -O binary "$out" "$out.bin" && echo "$out.bin: $(stat -c %s "$out.bin") bytes"
