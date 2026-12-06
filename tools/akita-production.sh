#!/usr/bin/env bash
# The hosted production image for a board (docs/FLASHER.md "Production images"; owner, 2026-11-24: "Bare ferros, no hypervisor"): FERROS_PRODUCTION (no Ready? gate, no development doors, every Android path compiled out), carrying the usb and vault capsules a fresh device starts from (the install door's USB, trusted as the kernel is: the decision of 2026-12-04), wrapped by `ferros-mkimg boot --pad 16`, signed with the ferros AVB key (keys/avb.vsf, by path, never printed or copied).
# With the base build's factory image (Google's, the build the release pins for the board: tools/flash/publish.sh BASES), `ferros-mkimg avb-sign` makes both the boot partition (Google's boot.img of that build gives its size, properties and rollback index) and the top-level vbmeta (Google's, its `boot` chain re-pointed at the ferros key and re-signed with it, every other descriptor Google's), checked as ABL checks them; the lock needs that vbmeta (FLASHER.md "Re-lock").
# Without one, `ferros-mkimg avb-footer` signs the boot partition alone from a template (an earlier signed boot partition of the board), and there is no vbmeta: such a release cannot be locked.
# The one kernel serves both boards (board.rs finds which at boot); the board decides only the template and the base.
# Output: target/production/<board>/boot.img and vbmeta.img, each with its .b3, for FERROS_FLASH_BOOT_<BOARD> and FERROS_FLASH_VBMETA_<BOARD> (publish.sh); the kernel and its capsules under target/production/.
# Usage: tools/akita-production.sh [akita|husky] [<factory zip of the base build> | --template <signed boot partition>] (tools/husky-production.sh is this with husky)
set -euo pipefail
REPO=/mnt/Harbor/Code/ferros
cd "$REPO"
BOARD=${1:-akita}
case "$BOARD" in akita|husky) ;; *) echo "board: akita or husky, not $BOARD" >&2; exit 2;; esac
KEY=${AVB_KEY:-/mnt/Harbor/Code/keys/avb.vsf}
[ -r "$KEY" ] || { echo "no AVB key at $KEY: a production image is never unsigned" >&2; exit 1; }
P=target/production
OUT=$P/$BOARD
R=target/el0/aarch64-unknown-none/release
MKIMG=target/debug/ferros-mkimg
BRIDGE=target/debug/ferros-bridge
mkdir -p "$OUT"

cargo build -q -p ferros-mkimg -p ferros-bridge
# The capsules the kernel carries, from this tree, signed with the ferros key (the bridge's `capsule`: $FERROS_DEV_KEY, default keys/ferros.key.vsf, by path).
# usb: the kernel embeds target/akita-usb.capsule.vsf by that name whatever the board (kernel/build.rs), with the Microsoft OS 2.0 descriptors (a default of payloads/usb).
cargo el0 -q -p ferros-payload-usb -p ferros-payload-vault
aarch64-linux-gnu-objcopy -O binary $R/usb $R/usb.bin
aarch64-linux-gnu-objcopy -O binary $R/vault $R/vault.bin
"$BRIDGE" capsule $R/usb.bin target/akita-usb.capsule.vsf >/dev/null
"$BRIDGE" capsule $R/vault.bin $P/vault.capsule.vsf >/dev/null
# The commit the kernel names (its A/B updater's words, kernel/build.rs): FERROS_COMMIT, else publish.sh's FERROS_FLASH_COMMIT, else the checkout's HEAD; a clean export without .git names it by one of the two.
C=${FERROS_COMMIT:-${FERROS_FLASH_COMMIT:-$(git -C "$REPO" rev-parse HEAD 2>/dev/null || true)}}
[ -n "$C" ] && export FERROS_COMMIT=$C
# Its own target directory: a production build never mixes with the development kernel's.
FERROS_PRODUCTION=1 FERROS_VAULT_CAPSULE=$REPO/$P/vault.capsule.vsf cargo build -q -p ferros_kernel --target aarch64-unknown-none --release --target-dir $P
ELF=$P/aarch64-unknown-none/release/ferros_kernel
IMG=$P/ferros_production.img
"$MKIMG" boot "$ELF" --pad 16 -o "$IMG" >/dev/null
echo "== kernel image: $IMG ($(stat -c%s "$IMG") bytes), blake3 $(b3sum --no-names "$IMG" | cut -c1-16)"

rm -f "$OUT/boot.img" "$OUT/vbmeta.img" "$OUT"/*.b3
if [ "${2:-}" = --template ]; then
    T=${3:?the template: a signed boot partition of $BOARD}
    "$MKIMG" avb-footer --key "$KEY" --google-boot "$T" --image "$IMG" -o "$OUT/boot.img" 2>&1 | sed 's/^/   avb: /'
    echo "== no base build given: no vbmeta, so a release with this image cannot be locked"
else
    ZIP=${2:?the $BOARD factory zip of the base build (or --template <signed boot partition>)}
    W=$(mktemp -d)
    trap 'rm -rf "$W"' EXIT
    INNER=$(unzip -Z1 "$ZIP" | grep "/image-$BOARD-.*\.zip$" | head -1)
    [ -n "$INNER" ] || { echo "$ZIP holds no image-$BOARD-*.zip: not a $BOARD factory image" >&2; exit 1; }
    unzip -q -o -j "$ZIP" "$INNER" -d "$W"
    unzip -q -o "$W/$(basename "$INNER")" boot.img vbmeta.img -d "$W"
    "$MKIMG" avb-sign --key "$KEY" --google-vbmeta "$W/vbmeta.img" --google-boot "$W/boot.img" --gate "$IMG" --out-vbmeta "$OUT/vbmeta.img" --out-boot "$OUT/boot.img" 2>&1 | sed 's/^/   avb: /'
    echo "$(b3sum --no-names "$OUT/vbmeta.img")  vbmeta.img" > "$OUT/vbmeta.img.b3"
    echo "== base: $(basename "$INNER" .zip)"
fi
[ -s "$OUT/boot.img" ] || { echo "== signing failed" >&2; exit 1; }
echo "$(b3sum --no-names "$OUT/boot.img")  boot.img" > "$OUT/boot.img.b3"
echo "== $BOARD: $OUT/boot.img ($(stat -c%s "$OUT/boot.img") bytes), blake3 $(cut -c1-16 "$OUT/boot.img.b3")"
[ -f "$OUT/vbmeta.img" ] && echo "== $BOARD: $OUT/vbmeta.img ($(stat -c%s "$OUT/vbmeta.img") bytes), blake3 $(cut -c1-16 "$OUT/vbmeta.img.b3")"
VB=""
[ -f "$OUT/vbmeta.img" ] && VB=" FERROS_FLASH_VBMETA_${BOARD^^}=$REPO/$OUT/vbmeta.img"
echo "   publish: FERROS_FLASH_BOOT_${BOARD^^}=$REPO/$OUT/boot.img$VB tools/flash/publish.sh"
