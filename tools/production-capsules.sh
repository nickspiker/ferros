#!/usr/bin/env bash
# The system capsules a release carries (docs/FLASHER.md "Production images"; owner, 2026-12-04: a production kernel runs native code only when the ferros key signed it): every process the kernel and init start from the vault, built from this tree with FERROS_PRODUCTION (the development paths of the map, the display, touch and the stower compiled out) in a target directory of their own, each checked (tools/payload-check.sh) and left as a flat image <name>.bin in target/production/capsules.
# tools/flash/publish.sh signs each with the ferros key by path: FERROS_FLASH_CAPSULES_AKITA (and _HUSKY) = that directory.
# Not here: vault, which rides in the kernel image and ships and rolls back with it (VAULT-OUT.md decision 0); usb rides there too and is here as well, since init keeps it running from the vault. The std processes (icons, the stower's icon decoder) build with tools/std-build.sh and are not in the set yet.
# The images are what the release names by its commit: with other work open in the tree, run this in a clean export of the commit (git archive), the sibling repositories beside it.
# Usage: tools/production-capsules.sh [name ...]   (default: the whole set)
set -euo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd)
cd "$REPO"
SET=(init display touch ahau map usb pcie1 ip sensors nfc bt modem fgtw gpu kists gps audio camera torch wallgen ramps)
[ $# -gt 0 ] && SET=("$@")
T=$REPO/target/production/el0
R=$T/aarch64-unknown-none/release
OUT=$REPO/target/production/capsules
rm -rf "$OUT" && mkdir -p "$OUT"
pkgs=(); for n in "${SET[@]}"; do pkgs+=(-p "ferros-payload-$n"); done
# The `el0` alias (.cargo/config.toml) spelled out, its own target directory: a production payload never mixes with the bench's.
FERROS_PRODUCTION=1 cargo build -q --release --target aarch64-unknown-none --target-dir "$T" \
    --config "target.aarch64-unknown-none.rustflags=['-C', 'target-feature=-strict-align', '--cfg', 'chacha20_force_neon', '-C', 'force-frame-pointers=yes']" \
    --config "profile.release.debug='line-tables-only'" "${pkgs[@]}"
FERROS_EL0_RELEASE=$R tools/payload-check.sh "${SET[@]}"
for n in "${SET[@]}"; do
    aarch64-linux-gnu-objcopy -O binary "$R/$n" "$OUT/$n.bin"
done
echo "== ${#SET[@]} production images in $OUT, commit $(git rev-parse --short HEAD 2>/dev/null || echo "${FERROS_FLASH_COMMIT:-?}")"
