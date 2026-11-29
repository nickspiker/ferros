#!/usr/bin/env bash
# Toddler draw as a kist (docs/APK.md "The second app"): its APK compiled by toka on this machine against ferros's own Android library (crates/android, built masked), then signed into a masked capsule by the bridge, ready for `ferros send`; this script never sends it.
# The steps are the pad's (toka/tests/apk/pad/kist.sh): the library masked (--no-build takes the last one), toka in release, `toka --dex <apk> --with <library.elf>`, then `ferros-bridge capsule ... --kist "Toddler draw"`.
# The option is the app's identity across versions (ORACLE.md §5: minted once, kept): blake3("ferros apk toddlerdraw"), minted 2026-11-29; never change it.
# The key: the ferros project key, the bridge's default; $FERROS_DEV_KEY names another, and the key never leaves the bridge's process.
# Paths: the APK is the committed fixture beside this script ($TODDLER_APK names another, e.g. build/toddler.apk after build.sh); the library comes from $FERROS_MASKED_OUT (default the repo's target/masked); the image and the capsule land in build/ (ignored); $FERROS_BRIDGE names a built bridge.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../../../.." && pwd)"
build=1
for a in "$@"; do
    case "$a" in
        --no-build) build=0 ;;
        *) echo "usage: toka/tests/apk/toddler/kist.sh [--no-build]" >&2; exit 1 ;;
    esac
done
apk="${TODDLER_APK:-$here/toddler.apk}"
masked="${FERROS_MASKED_OUT:-$repo/target/masked}"
lib="$masked/android/android.elf"
out="$here/build"
mkdir -p "$out"
if [ "$build" = 1 ]; then
    FERROS_REPO="${FERROS_REPO:-$repo}" FERROS_MASKED_OUT="$masked" "$repo/tools/ferros-masked-build.sh" crates/android android --entry ferros_android_main
fi
cargo build -q --release --manifest-path "$repo/toka/Cargo.toml"
"$repo/toka/target/release/toka" --dex "$apk" --with "$lib" -o "$out/toddler.bin" --text-len-out "$out/toddler.textlen"
capsule="$out/toddler.capsule.vsf"
if [ -n "${FERROS_BRIDGE:-}" ]; then
    bridge=("$FERROS_BRIDGE")
else
    bridge=(cargo run -q --manifest-path "$repo/Cargo.toml" -p ferros-bridge --)
fi
"${bridge[@]}" capsule "$out/toddler.bin" "$capsule" --masked --text-len "$(cat "$out/toddler.textlen")" --kist "Toddler draw" --option bf5854bb4f105b47c20320f692df8eafe5893673a35aa246c498a237869f3699 --version 0
echo "ready: cargo run -p ferros-send -- send $capsule"
