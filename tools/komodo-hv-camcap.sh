#!/usr/bin/env bash
# komodo's camera captures (docs/CAMERA.md "komodo: the capture session"): Android runs a camera under an oracle hv started from RAM, the hv logs the bus's registers into the console ring, and ferros reads the ring after the reset.
# Nothing is flashed: every image goes by `fastboot boot`, around komodo's own Android kernel, and the slot stays ferros's.
# Android lives on slot b there, so the hv leaves the slot as the bootloader gave it (hv gate.rs); pKVM stays as shipped, enabled: every good capture of 2026-12-22 ran so.
# The ring: komodo's bootloader keeps it across a reset by the watchdogs on some starts and writes its own log over it on others (3 kept of 5, 2026-12-22), so `capture` says how many lines it got and is run again when it got none.
# Usage: tools/komodo-hv-camcap.sh build [controller, default 108C] [target, default 3D]   host only: target/komodo-camcap/i2c.img
#        tools/komodo-hv-camcap.sh capture <out prefix> [seconds open, default 12]         from ferros or fastboot: the session, the reset, the ring read into <out>.bin and <out>.txt
#        tools/komodo-hv-camcap.sh decode <out prefix> [controller] [target]               host only: the transfers and, when whole, the init table
#        tools/komodo-hv-camcap.sh build isp                                              host only: target/komodo-camcap/isp.img, the camera block's own registers (G#1C00_0000 to G#1C3F_FFFF: the links, their PHYs, the front end, the PDMA) armed late, with the PDMA's lists read mid-stream
# CAM_CMD: the command that opens the camera on Android (default Pixel Camera's still intent). IMG: the image `capture` starts (default i2c; isp after `build isp`).
set -u
cd "$(dirname "$0")/.."
. tools/lib/devices.sh
W=$PWD/target/komodo-camcap
GOOGLE=/mnt/Harbor/Code/keys/komodo/images/factory-cp1a.260505.005/boot.img
B=target/debug/ferros-bridge
ORACLE=$W/oracle-i2c/release/oracle-i2c
wait_s() { read -t "$1" -r _ < /dev/zero || true; }
case ${1:-} in
build)
    ctrl=${2:-108C}; target=${3:-3D}; img=i2c
    mkdir -p "$W"
    cargo build -q -p ferros-mkimg -p ferros-bridge
    [ -f "$W/Image" ] || target/debug/ferros-mkimg unpack-kernel --boot "$GOOGLE" -o "$W/Image"
    q=""
    for o in 0000 0004 0008 0020 0024 0030 0040 0048 0050; do q="$q,G#${ctrl}_$o"; done
    for v in $(env | grep -o '^FERROS_HV_[A-Z0-9_]*' || true); do unset "$v"; done
    what="FERROS_HV_ORACLE_PAGES=G#${ctrl}_0000 FERROS_HV_ORACLE_I2C_TARGET=G#$target FERROS_HV_ORACLE_QUIET=${q#,}"
    [ "$ctrl" = isp ] && { img=isp; what="FERROS_HV_ORACLE_PAGES=G#1C00_0000-G#1C3F_F000 FERROS_HV_ORACLE_LATE=1 FERROS_HV_PDMA_DUMP=1"; }
    env FERROS_HV_ORACLE_CAP=$((1 << 15)) FERROS_HV_ORACLE_ARM_AFTER_MS=60000 $what FERROS_HV_BOARD=komodo FERROS_HV_CORE=1 FERROS_HV_STAGE2=1 FERROS_HV_ORACLE=1 FERROS_HV_NO_PMU_READ=1 \
        CARGO_TARGET_DIR=$W/cargo cargo build -q -p ferros_hv --target aarch64-unknown-none-softfloat --release || exit 1
    aarch64-linux-gnu-objcopy -O binary "$W/cargo/aarch64-unknown-none-softfloat/release/ferros_hv" "$W/hv-$img.bin"
    target/debug/ferros-mkimg gate --hv "$W/hv-$img.bin" --image "$W/Image" --cmdline "loglevel=4 ferros_cap.image=$img" -o "$W/$img.bare.img" >/dev/null || exit 1
    target/debug/ferros-mkimg avb-footer --key /mnt/Harbor/Code/keys/avb.vsf --google-boot "$GOOGLE" --image "$W/$img.bare.img" -o "$W/$img.img" | tail -1
    CARGO_TARGET_DIR=$W/oracle-i2c cargo build -q --release --manifest-path tools/oracle-i2c/Cargo.toml
    ;;
capture)
    OUT=${2:?an output prefix}; HOLD=${3:-12}
    S=$(cat target/devices/komodo.serial)
    lsusb -d 1209:4665 >/dev/null 2>&1 && timeout 60 $B reboot fastboot >/dev/null 2>&1
    for i in $(seq 0 40); do command fastboot devices 2>/dev/null | grep -q "$S" && break; wait_s 2; done
    device_pin komodo >/dev/null 2>&1 || { echo "komodo is not in fastboot"; exit 1; }
    fastboot boot "$W/${IMG:-i2c}.img" 2>&1 | grep -i "booting\|fail"
    for i in $(seq 0 60); do [ "$(adb -s "$S" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && break; wait_s 3; done
    # The oracle arms at 60 s: the camera service's own probe of every sensor at boot stays out of the log.
    until adb -s "$S" shell 'test $(cut -d. -f1 /proc/uptime) -ge 75' 2>/dev/null; do wait_s 3; done
    adb -s "$S" shell "input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard; sleep 1; ${CAM_CMD:-am start -a android.media.action.STILL_IMAGE_CAMERA} >/dev/null 2>&1; sleep $HOLD; input keyevent KEYCODE_HOME; sleep 3" 2>/dev/null
    # Linux's reset is done by the hv's watchdogs on a komodo capture build (hv main.rs `watchdog_reset`): the next start is ferros from the slot.
    adb -s "$S" reboot
    for i in $(seq 0 60); do lsusb -d 1209:4665 >/dev/null 2>&1 && break; wait_s 3; done
    wait_s 5
    timeout 200 $B read FD3FF000 200000 "$OUT.bin" >/dev/null 2>&1 || { echo "the ring was not read"; exit 1; }
    # The ring's text in order: a zone is u32 "DBGC", u32 start, u32 size, then the ring; a full ring reads from start around, one not yet full up to start.
    head -c 12 "$OUT.bin" | od -A n -t u4 | { read -r _ start size; tail -c +13 "$OUT.bin" > "$OUT.body"; if [ "$size" -ge $((0x200000 - 12)) ]; then { tail -c +$((start + 1)) "$OUT.body"; head -c "$start" "$OUT.body"; } > "$OUT.txt"; else head -c "$start" "$OUT.body" > "$OUT.txt"; fi; rm -f "$OUT.body"; }
    echo "$(grep -a -c 'ferros hv: S2' "$OUT.txt") oracle lines in $OUT.txt (none: the bootloader wrote over the ring, run it again)"
    ;;
decode)
    OUT=${2:?an output prefix}; ctrl=${3:-108C}; target=${4:-3D}
    "$ORACLE" "$OUT.txt" --base G#${ctrl}_0000 --max-bytes 16 > "$OUT.transfers.txt" 2>/dev/null
    echo "$(wc -l < "$OUT.transfers.txt") transfers, $(grep -c MISMATCH "$OUT.transfers.txt") with bytes lost"
    "$ORACLE" "$OUT.txt" --base G#${ctrl}_0000 --holds G#$target --init "$OUT.init" 2>&1 | tail -1
    ;;
*) sed -n '2,9p' "$0"; exit 1;;
esac
