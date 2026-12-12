. /mnt/Harbor/Code/ferros/tools/lib/profile.sh
#!/usr/bin/env bash
# ferros hv on husky (HV.md): build the EL2 layer, pack it in front of the slot-a Linux Image as one boot.img v4 kernel, and (with --flash) hand it to tools/husky-cold.sh to sign, keep and flash.
# Blob = [hv flat binary padded to G#18_0000][Linux Image], LZ4-legacy compressed as ABL expects; ABL loads it at G#8008_0000, so the Image lands 2 MiB aligned at G#8020_0000.
# The Linux Image defaults to the one unpacked from the 2026-10-13 boot_a backup (the kernel Android runs today).
# The boot gate (hv/src/gate.rs): the blob also carries the image the gate starts on ferros's path, packed past Linux's image_size (rounded up to 2 MiB) behind a 4 KiB header {"FERROSGT", u64 length}.
# By default that image is the SEED (owner, 2026-12-11; ONE-VAULT.md decisions 2, 5, 9): the boot slots hold only the image that runs the seed, the kernel lives in the vault, and the seed reads it from there on every boot. Output: target/hv/boot_a_hv.img.
#   The seed is signed with the ferros key named by FERROS_SEED_KEY (a path, handed to ferros-mkimg and never read or printed here); it then starts only kernels that key signed, so it must be the key the vault's kernel was signed with.
#   --unsigned-seed packs a development seed with no key (it checks no signature, its own or a kernel's, and says so): for a `fastboot boot` trial only. Output: target/hv/unsigned_seed_hv.img, which tools/husky-cold.sh refuses to flash.
# --rescue packs a KERNEL in the seed's place, as every gate did before: a RAM kernel that opens the same vault, for recovery by `tools/husky-cold.sh --boot`. Output: target/hv/rescue_hv.img, which tools/husky-cold.sh refuses to flash.
# --no-ferros leaves the packed image out (the hv goes to fastboot, or to Android on a capture build: oracle captures).
# Usage: tools/husky-hv.sh [--image <Linux Image>] [--rescue | --unsigned-seed | --no-ferros] [--flash]
set -eu
# Only husky: every fastboot and adb call goes to it, and fastboot refuses a phone that is not (tools/lib/devices.sh).
. /mnt/Harbor/Code/ferros/tools/lib/devices.sh
device_pin husky || exit 1
cd "$(dirname "$0")/.."
BACKUP=/mnt/Harbor/tmp/husky-backup-2026-10-13/boot_a.img
W=target/hv; mkdir -p $W
IMAGE=""; FLASH=0; PACK=seed; SIGNED=1
while [ $# -gt 0 ]; do case $1 in --image) IMAGE=$2; shift 2;; --flash) FLASH=1; shift;; --no-ferros) PACK=none; shift;; --rescue) PACK=rescue; shift;; --unsigned-seed) SIGNED=0; shift;; *) echo "unknown arg $1"; exit 2;; esac; done
# Only the gate that carries the signed seed goes to a slot.
if [ $FLASH = 1 ] && { [ $PACK = rescue ] || { [ $PACK = seed ] && [ $SIGNED = 0 ]; }; }; then
  echo "--flash takes the signed seed's gate only: a rescue kernel and an unsigned seed are started from RAM (tools/husky-cold.sh --boot <image>), never written to a slot" >&2; exit 2
fi
if [ $PACK = seed ] && [ $SIGNED = 1 ]; then
  [ -n "${FERROS_SEED_KEY:-}" ] || { echo "FERROS_SEED_KEY is not set: the path of the ferros key that signs the seed (the key the vault's kernel is signed with); or --unsigned-seed for a fastboot boot trial" >&2; exit 2; }
  [ -f "$FERROS_SEED_KEY" ] || { echo "no key at FERROS_SEED_KEY" >&2; exit 2; }
fi
cargo build -q -p ferros-mkimg
MKIMG=target/debug/ferros-mkimg
if [ -z "$IMAGE" ]; then
  # target/hv/Image is the only copy left since /mnt/Harbor/tmp was cleared (2026-11-17); the backup it came from is gone.
  [ -f $W/Image ] || [ -f $BACKUP ] || { echo "no Linux Image: neither $W/Image nor $BACKUP (pass --image)"; exit 1; }
  [ -f $W/Image ] || $MKIMG unpack-kernel --boot $BACKUP -o $W/Image
  IMAGE=$W/Image
fi
# The Linux Image must be ferros's own build of the Android kernel (/mnt/Harbor/husky-kernel: TTL and hop limit 63, the handoff), never Google's stock one.
# On 2026-12-10 a factory image's stock kernel was copied to target/hv/Image and Android sent at TTL 64 for two days before the owner asked.
# The mark looked for is the handoff's own name in the Image, which the stock kernel does not carry and which is built from the same tree as the 63.
# FERROS_STOCK_LINUX=1 packs a stock kernel on purpose (a comparison capture).
if [ "${FERROS_STOCK_LINUX:-0}" != 1 ] && ! grep -aq ferros_handoff "$IMAGE"; then
  echo "$IMAGE is not ferros's build of the Android kernel (no ferros_handoff in it): a stock kernel sends at TTL 64. Build /mnt/Harbor/husky-kernel at the Android base's kernel tag with the patches, or set FERROS_STOCK_LINUX=1 to pack a stock kernel on purpose" >&2; exit 1
fi
cargo build -q -p ferros_hv --target aarch64-unknown-none-softfloat --release
aarch64-linux-gnu-objcopy -O binary target/aarch64-unknown-none-softfloat/release/ferros_hv $W/hv.bin
HV=$(stat -c %s $W/hv.bin); PAD=$((0x180000))
[ $HV -le $PAD ] || { echo "hv.bin is $HV bytes, over the G#18_0000 pad"; exit 1; }
FERROS_BIN=""; OUT=$W/boot_a_hv.img
case $PACK in
  seed)
    # The seed (seed/, docs/SEED.md), as the gate packs it: its bytes from the first to __bss_start, the range its signature covers (ferros-mkimg seed --flat). The gate copies them to G#8008_0000 and enters them as the bootloader enters a boot image; the seed copies itself up to G#8408_0000 and reads the kernel into the room below.
    cargo build -q -p ferros_seed --target aarch64-unknown-none --release
    if [ $SIGNED = 1 ]; then
      $MKIMG seed target/aarch64-unknown-none/release/ferros_seed --key "$FERROS_SEED_KEY" --flat -o $W/seed.bin
    else
      $MKIMG seed target/aarch64-unknown-none/release/ferros_seed --flat -o $W/seed.bin
      OUT=$W/unsigned_seed_hv.img
      echo "== UNSIGNED development seed: it checks no signature; for fastboot boot only"
    fi
    FERROS_BIN=$W/seed.bin
    ;;
  rescue)
    # The cold ferros kernel (link base G#8008_0000) in the gate, as every gate carried it before the seed: started from RAM, it opens the vault the seed reads.
    # FERROS_KERNEL_FEATURES: extra cargo features for the kernel. The Microsoft OS 2.0 descriptors (`msos`, docs/FLASHER.md "Windows and the driver") are a default since 2026-12-04, in the kernel and in the usb process that serves them (payloads/usb).
    cargo build -q -p ferros_kernel --target aarch64-unknown-none --release "${PROFILE_FLAGS[@]}" ${FERROS_KERNEL_FEATURES:+--features "$FERROS_KERNEL_FEATURES"}
    aarch64-linux-gnu-objcopy -O binary target/aarch64-unknown-none/release/ferros_kernel $W/ferros.bin
    FERROS_BIN=$W/ferros.bin
    OUT=$W/rescue_hv.img
    ;;
esac
# The blob and the boot image in Rust (ferros-mkimg gate, 2026-10-28; Python is not allowed here): the same bytes before compression as the old Python packer and mkbootimg.py made, checked byte for byte.
# HV_CMDLINE: extra kernel command line in the boot image header (ABL appends it). Oracle captures of boot-time drivers use HV_CMDLINE=loglevel=4 so the kernel's boot log stays out of the pstore console ring the captures travel through.
$MKIMG gate --hv $W/hv.bin --image $IMAGE ${FERROS_BIN:+--ferros $FERROS_BIN} --cmdline "${HV_CMDLINE:-}" -o $OUT
echo "== image: $OUT ($(stat -c %s $OUT) bytes), packed: $PACK"
if [ $FLASH != 1 ]; then
  case $OUT in
    $W/boot_a_hv.img) echo "not flashing (add --flash, or: tools/husky-cold.sh $PWD/$OUT; from RAM with nothing written: tools/husky-cold.sh --boot $PWD/$OUT)";;
    *) echo "not for a slot; from RAM with nothing written: tools/husky-cold.sh --boot $PWD/$OUT";;
  esac
  exit 0
fi
# One flash path for husky: tools/husky-cold.sh signs the gate, keeps it in keys/husky/images, and flashes the booting slot, then the other once ferros has booted from it (no slot switch: BOOT.md, 2026-10-23).
exec tools/husky-cold.sh "$PWD/$W/boot_a_hv.img"
