#!/usr/bin/env bash
# The system capsules a release carries (docs/FLASHER.md "Production images"; owner, 2026-12-04: a production kernel runs native code only when the ferros key signed it): every process the kernel and init start from the vault, built from this tree with FERROS_PRODUCTION (the development paths of the map, the display, touch and the stower compiled out) in a target directory of their own, each checked (tools/payload-check.sh) and left as a flat image <name>.bin in target/production/capsules.
# tools/flash/publish.sh signs each with the ferros key by path: FERROS_FLASH_CAPSULES_AKITA (and _HUSKY) = that directory.
# Not here: vault, which rides in the kernel image and ships and rolls back with it (VAULT-OUT.md decision 0); usb rides there too and is here as well, since init keeps it running from the vault.
# The std process `icons` (std/icondec, the stower's icon decoder, which the kernel starts by that name on the stower's call: process.rs ON_DEMAND) builds with tools/std-build.sh in a target directory of its own and lands as icons.bin; nothing in it differs on a production build. Until 2026-12-06 it was not in the set, and a production device decoded no kist's icon: every kist circle the theme's plain fill (docs/KISTS.md "Restoring on a production build").
# The images are what the release names by its commit: with other work open in the tree, run this in a clean export of the commit (git archive), the sibling repositories beside it.
# Usage: tools/production-capsules.sh [name ...]   (default: the whole set)
set -euo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd)
cd "$REPO"
SET=(init display touch ahau map usb pcie1 ip sensors nfc bt modem fgtw gpu kists gps audio camera torch wallgen ramps icons)
[ $# -gt 0 ] && SET=("$@")
# The std processes asked for, by their capsule's name and their crate under std/; the rest are payloads.
STD=()
PAYLOADS=()
for n in "${SET[@]}"; do
    case "$n" in
        icons) STD+=("icons:icondec") ;;
        *) PAYLOADS+=("$n") ;;
    esac
done
T=$REPO/target/production/el0
R=$T/aarch64-unknown-none/release
OUT=$REPO/target/production/capsules
rm -rf "$OUT" && mkdir -p "$OUT"
pkgs=(); for n in "${PAYLOADS[@]}"; do pkgs+=(-p "ferros-payload-$n"); done
# The `el0` alias (.cargo/config.toml) spelled out, its own target directory: a production payload never mixes with the bench's.
[ ${#PAYLOADS[@]} -gt 0 ] && FERROS_PRODUCTION=1 cargo build -q --release --target aarch64-unknown-none --target-dir "$T" \
    --config "target.aarch64-unknown-none.rustflags=['-C', 'target-feature=-strict-align', '--cfg', 'chacha20_force_neon', '-C', 'force-frame-pointers=yes']" \
    --config "profile.release.debug='line-tables-only'" "${pkgs[@]}"
[ ${#PAYLOADS[@]} -gt 0 ] && FERROS_EL0_RELEASE=$R tools/payload-check.sh "${PAYLOADS[@]}"
for n in "${PAYLOADS[@]}"; do
    aarch64-linux-gnu-objcopy -O binary "$R/$n" "$OUT/$n.bin"
done
S=$REPO/target/production/std
for e in "${STD[@]}"; do
    name=${e%%:*}
    crate=${e#*:}
    CARGO_TARGET_DIR=$S FERROS_PRODUCTION=1 tools/std-build.sh "std/$crate" >/dev/null
    FERROS_EL0_RELEASE=$S/aarch64-unknown-ferros/release tools/payload-check.sh "$crate"
    cp "$S/aarch64-unknown-ferros/release/$crate.bin" "$OUT/$name.bin"
done
echo "== ${#SET[@]} production images in $OUT, commit $(git rev-parse --short HEAD 2>/dev/null || echo "${FERROS_FLASH_COMMIT:-?}")"
