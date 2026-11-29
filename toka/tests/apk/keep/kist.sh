#!/usr/bin/env bash
# Google Keep as a kist (docs/APK.md "Keep"): the APK as it ships, compiled by toka on this machine against ferros's own Android library (crates/android, built masked), then signed into a masked capsule by the bridge, ready for `ferros send`; this script never sends it.
# The APK is read from ferros-ref (Google-signed, verified, never copied into the repo): $KEEP_APK names another.
# Steps: the library masked (tools/ferros-masked-build.sh crates/android android --entry ferros_android_main; --no-build takes the last one), toka in release, `toka --dex <apk> --with <library.elf>` (the manifest's application and launcher; every member the library lacks a stub that names it on the console), then `ferros-bridge capsule <image> <capsule> --masked --text-len N --kist ...`.
# The option is Keep's identity across versions on ferros (ORACLE.md §5: minted once, kept): blake3("ferros apk keep"), minted 2026-11-29; never change it.
# The rights it asks for, with its reasons: items (a note is one of your things) and udp (the network, which Keep syncs over); the display, touch, the surface and its own storage (the domain its preferences live in) are the implicit set's.
# The key: the ferros project key, the bridge's default; $FERROS_DEV_KEY names another, and the key never leaves the bridge's process.
# Paths: the library comes from $FERROS_MASKED_OUT (default the repo's target/masked); the image, its method listing (`dex-scan --methods`, for the Java stack the library says on the console) and the capsule land in build/ (ignored); $FERROS_BRIDGE names a built bridge (default `cargo run -p ferros-bridge`).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../../../.." && pwd)"
build=1
for a in "$@"; do
    case "$a" in
        --no-build) build=0 ;;
        *) echo "usage: toka/tests/apk/keep/kist.sh [--no-build]" >&2; exit 1 ;;
    esac
done
apk="${KEEP_APK:-/mnt/Harbor/ferros-ref/apk/keep-5.26.461/com.google.android.keep.apk}"
masked="${FERROS_MASKED_OUT:-$repo/target/masked}"
lib="$masked/android/android.elf"
out="$here/build"
mkdir -p "$out"
if [ "$build" = 1 ]; then
    FERROS_REPO="${FERROS_REPO:-$repo}" FERROS_MASKED_OUT="$masked" "$repo/tools/ferros-masked-build.sh" crates/android android --entry ferros_android_main
fi
cargo build -q --release --manifest-path "$repo/toka/Cargo.toml"
"$repo/toka/target/release/toka" --dex "$apk" --with "$lib" -o "$out/keep.bin" --text-len-out "$out/keep.textlen" 2> "$out/keep.toka.txt" || { cat "$out/keep.toka.txt" >&2; exit 1; }
head -n 2 "$out/keep.toka.txt"
"$repo/toka/target/release/dex-scan" --methods "$apk" > "$out/keep.methods.txt"
capsule="$out/keep.capsule.vsf"
if [ -n "${FERROS_BRIDGE:-}" ]; then
    bridge=("$FERROS_BRIDGE")
else
    bridge=(cargo run -q --release --manifest-path "$repo/Cargo.toml" -p ferros-bridge --)
fi
"${bridge[@]}" capsule "$out/keep.bin" "$capsule" --masked --text-len "$(cat "$out/keep.textlen")" --kist "Keep" --option 14f68dde7d781f43aaa9a846747e13ab8d73424cf07a9881758618cc5ec3a439 --version 0 --want items "Keep's notes and lists are your things" --want udp "Keep syncs your notes over the network"
echo "ready: target/debug/ferros send $capsule"
