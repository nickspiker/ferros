#!/usr/bin/env bash
# The scribble pad as a kist (docs/APK.md "The pad as a kist"): its APK compiled by toka on this machine against ferros's own Android library (crates/android, built masked), then signed into a masked capsule by the bridge, ready for `ferros send`; this script never sends it.
# Steps: the library masked (tools/ferros-masked-build.sh crates/android android --entry ferros_android_main; --no-build takes the last one), toka in release, `toka --dex <apk> --with <library.elf>` (every member bound, the checker's 0 refused), then `ferros-bridge capsule <image> <capsule> --masked --text-len N --kist ...`.
# The option is the pad's identity across versions (ORACLE.md §5: minted once, kept): blake3("ferros apk pad"), minted 2026-11-28; never change it.
# The key: the ferros project key, the bridge's default (the pad is ferros's own test app); $FERROS_DEV_KEY names another, and the key never leaves the bridge's process.
# Paths: the APK is the committed fixture beside this script ($PAD_APK names another, e.g. build/pad.apk after build.sh); the library comes from $FERROS_MASKED_OUT (default the repo's target/masked); the image and the capsule land in build/ (ignored); $FERROS_BRIDGE names a built bridge (default `cargo run -p ferros-bridge`).
# Today toka runs on the developer's machine; compiling at stow, on the device, is a later stage (docs/APK.md).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../../../.." && pwd)"
build=1
for a in "$@"; do
    case "$a" in
        --no-build) build=0 ;;
        *) echo "usage: toka/tests/apk/pad/kist.sh [--no-build]" >&2; exit 1 ;;
    esac
done
apk="${PAD_APK:-$here/pad.apk}"
masked="${FERROS_MASKED_OUT:-$repo/target/masked}"
lib="$masked/android/android.elf"
out="$here/build"
mkdir -p "$out"
if [ "$build" = 1 ]; then
    FERROS_REPO="${FERROS_REPO:-$repo}" FERROS_MASKED_OUT="$masked" "$repo/tools/ferros-masked-build.sh" crates/android android --entry ferros_android_main
fi
cargo build -q --release --manifest-path "$repo/toka/Cargo.toml"
"$repo/toka/target/release/toka" --dex "$apk" --with "$lib" -o "$out/pad.bin" --text-len-out "$out/pad.textlen"
capsule="$out/pad.capsule.vsf"
if [ -n "${FERROS_BRIDGE:-}" ]; then
    bridge=("$FERROS_BRIDGE")
else
    bridge=(cargo run -q --manifest-path "$repo/Cargo.toml" -p ferros-bridge --)
fi
"${bridge[@]}" capsule "$out/pad.bin" "$capsule" --masked --text-len "$(cat "$out/pad.textlen")" --kist "Scribble pad" --option 9217af7b72d42f0aa495669e34d6cdb87b116e96201e578334bc84023d134322 --version 0
echo "ready: cargo run -p ferros-send -- send $capsule"
