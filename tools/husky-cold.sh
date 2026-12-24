. /mnt/Harbor/Code/ferros/tools/lib/profile.sh
#!/usr/bin/env bash
# Build the hv gate that carries the SEED, sign it, keep it, and flash it onto both of husky's boot slots, the booting slot first.
#
# What the slots hold (owner, 2026-12-11; ONE-VAULT.md decisions 2, 5, 9): only the image that runs the seed, the same image in both. On this development device that is the hv gate with the Linux Image Android needs and the signed seed packed in (tools/husky-hv.sh). The kernel lives in the vault and the seed reads it from there on every boot; a kernel update is a vault write and touches no slot.
# So before the first write this asks the running ferros whether the vault holds a kernel the seed can start (`preflight`: `ferros-bridge kernel status` must say an active kernel, proven), and refuses when it does not say so or cannot be asked: a seed in the slots with no kernel in the vault starts nothing.
# ABL boots the slot of the UFS boot LUN whatever devinfo says, and `fastboot --set-active` strands husky in fastboot (BOOT.md, 2026-10-23), so nothing here switches slots: the booting slot (`getvar current-slot`) is flashed and booted first, and only once it has booted ferros does the other slot get the same image.
# Every deploy writes both slots that way, and there is no other order (FERROS_ONE_SLOT and FERROS_BOTH_AT_ONCE are gone): if the new build does not boot ferros from the booting slot the script stops there, and the other slot still holds the last good build for ABL to fall back to (the A/B fallback, proven 2026-10-28).
# A seed that halts leaves its halt word, and the gate then goes to fastboot in place of starting it again (hv/src/gate.rs `seed_halted`).
#
# Never written to a slot: a rescue gate (a kernel packed in the seed's place, `tools/husky-hv.sh --rescue`) and an unsigned seed's gate. They are started from RAM with `--boot`, which writes nothing to the device.
#
# Signing (BOOT.md "Signed and unlocked"): `ferros-mkimg avb-footer` makes the gate a whole boot partition with its own vbmeta, signed with the owner's key, which the device's top-level vbmeta already chains `boot` to.
# The template is a boot partition signed earlier (target/avb/boot.img, else the newest image kept below): it gives the partition size, Google's boot properties and the rollback index; its own contents do not matter.
# The key goes in by path only and is never printed.
# Every image flashed is kept with its blake3 in /mnt/Harbor/Android/husky/images/ (`<name>.img` + `<name>.img.b3`), so any of them can go back on with `tools/husky-cold.sh <kept image>`. A seed's gate is kept as `seed_*`; the gates kept before the seed (`boot_*`) carry their own kernel and go back on without the vault being asked.
#
# No buttons needed: from Android it goes `adb reboot bootloader`; from ferros `bridge reboot fastboot` (EL3 reboot-mode stamp + watchdog reset).
#
# Usage:
#   FERROS_SEED_KEY=<ferros key> tools/husky-cold.sh    build the seed's gate, ask the vault, sign, keep, flash the booting slot, boot it, then the other slot
#   tools/husky-cold.sh <img>        same with a prebuilt gate image (signed here), or a kept signed partition image (flashed as is, after its blake3 is checked)
#   tools/husky-cold.sh --boot <img> sign the image if it is not signed yet and start it from RAM (`fastboot boot`): nothing is written to the device. For a first trial of a seed's gate, and for a rescue gate.
#   tools/husky-cold.sh --android    leave ferros for Android once, by the gate's own door (`bridge diag android`), no slot switch
#   tools/husky-cold.sh --read       last ferros report, from Android's dmesg
# Iterate without reflashing: `ferros-bridge reload target/aarch64-unknown-none/release/ferros_kernel --key <ferros key>` (sent, stored in the vault, restarted thru the seed; built, not run on a device), or `ferros-bridge ram-reload <the same ELF or its flat .bin>` for the straight-into-RAM jump that stores nothing.
set -euo pipefail
# Only husky: every fastboot and adb call goes to it, and fastboot refuses a phone that is not (tools/lib/devices.sh).
. /mnt/Harbor/Code/ferros/tools/lib/devices.sh
device_pin husky || exit 1

for v in FERROS_SLOT_B_ONLY FERROS_NO_SLOT_A FERROS_PURE_B FERROS_UNSIGNED; do
    if [ -n "${!v:-}" ]; then
        echo "$v is gone (2026-11-18): slot b cannot be chosen without a slot switch, and every flash is the signed gate" >&2
        exit 2
    fi
done
# The owner's rule (2026-12-11): every deploy writes both slots, the booting slot first and the other only after ferros has booted from it. Neither half of that is optional.
for v in FERROS_ONE_SLOT FERROS_BOTH_AT_ONCE; do
    if [ -n "${!v:-}" ]; then
        echo "$v is gone (2026-12-11): both slots hold the same image, written the booting slot first and the other only once ferros has booted from it; to try an image without writing it, tools/husky-cold.sh --boot <image>" >&2
        exit 2
    fi
done

REPO=/mnt/Harbor/Code/ferros
BRIDGE=$REPO/target/debug/ferros-bridge
MKIMG=$REPO/target/debug/ferros-mkimg
AVB_KEY=${AVB_KEY:-/mnt/Harbor/Code/keys/avb.vsf}
KEEP=/mnt/Harbor/Android/husky/images
AVB_TEMPLATE=${AVB_TEMPLATE:-$REPO/target/avb/boot.img}
# Other devices may share this host's adb (2026-10-23: a Pixel 3a); every adb call here means the husky. Its serial is read live, never written down.
husky() {
    if [ -z "${ANDROID_SERIAL:-}" ]; then
        local s
        s=$(adb devices -l 2>/dev/null | awk '/product:husky/{print $1; exit}')
        [ -n "$s" ] && export ANDROID_SERIAL=$s
    fi
    return 0
}
husky

to_fastboot() {
    if fastboot devices | grep -q .; then return; fi
    if lsusb -d 1209:4665 >/dev/null 2>&1; then
        echo "== ferros -> fastboot"
        timeout 30 "$BRIDGE" reboot fastboot >/dev/null 2>&1 || true
        for _ in $(seq 40); do fastboot devices | grep -q . && return; sleep 2; "$REPO/tools/usb-kick.sh" --if-wedged; done
        # `bridge reboot fastboot` lands in fastboot ~40 s after the command (fixed 2026-10-24: the vault's watchdog pets, from the map's writes on the worker cores, had been holding off the reset; platform.rs RESET_ORDERED). Should it not take, the route through Android: its `adb reboot bootloader` always lands in fastboot; the gate boots Android without asking on the marker `diag android` leaves (BOOT.md).
        if lsusb -d 1209:4665 >/dev/null 2>&1; then
            echo "== fastboot did not take; ferros -> Android -> fastboot"
            timeout 60 "$BRIDGE" diag android >/dev/null 2>&1 || true
            for _ in $(seq 60); do husky; adb get-state >/dev/null 2>&1 && break; sleep 2; done
        fi
    fi
    husky
    if adb get-state >/dev/null 2>&1; then
        echo "== Android -> fastboot"
        adb reboot bootloader
    fi
    for _ in $(seq 60); do fastboot devices | grep -q . && return; sleep 2; "$REPO/tools/usb-kick.sh" --if-wedged; done
    echo "no fastboot after the Android route either: the device needs hands (Power+VolDown)" >&2
    exit 1
}

android_up() {
    for _ in $(seq 120); do
        husky
        [ "$(timeout 3 adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = "1" ] && return 0
        sleep 3
    done
    return 1
}

read_report() {
    adb shell su -c "'dmesg | grep -E \"ferros: (UFS READ|r\\[0[0-3])\"'" 2>/dev/null || echo "(no ferros report in dmesg)"
    echo "bootreason: $(adb shell getprop ro.boot.bootreason | tr -d '\r')"
}

# Wait for the boot after a `fastboot reboot`: 0 = ferros on USB, 1 = fastboot, 2 = Android, 3 = nothing for $1 seconds.
wait_boot() {
    local t0 limit=$1
    t0=$(date +%s)
    while :; do
        # With FERROS_BUS set (two ferros devices on the host) only that bus counts: the other device answered at once and the slot check ran against a Pro still booting (2026-11-10).
        # FERROS_PORT (the sysfs name, e.g. 1-2.2) picks the socket when both devices share a bus behind a hub (2026-11-12).
        if { [ -n "${FERROS_PORT:-}" ] && [ "$(cat /sys/bus/usb/devices/$FERROS_PORT/idProduct 2>/dev/null)" = 4665 ]; } || { [ -z "${FERROS_PORT:-}" ] && lsusb -d 1209:4665 2>/dev/null | grep -q "^Bus 0*${FERROS_BUS:-[0-9]*} "; }; then
            echo "== ferros on USB after $(( $(date +%s) - t0 ))s"
            return 0
        fi
        if [ $(( $(date +%s) - t0 )) -gt 20 ] && fastboot devices | grep -q .; then
            echo "== landed in fastboot after $(( $(date +%s) - t0 ))s"
            return 1
        fi
        husky
        # `adb get-state` can answer for a moment after `fastboot reboot` (2026-10-23: "Android came up after 0s" while ferros was booting); only a real adb device on the bus counts.
        if [ "$(adb get-state 2>/dev/null)" = device ] && lsusb | grep -q "18d1:4ee[1-9a-f]"; then
            echo "== Android came up after $(( $(date +%s) - t0 ))s"
            return 2
        fi
        [ $(( $(date +%s) - t0 )) -gt "$limit" ] && { echo "== nothing on USB after ${limit}s"; return 3; }
        "$REPO/tools/usb-kick.sh" --if-wedged
        sleep 1
    done
}

# The slot ABL booted, from its own log in RAM (G#FD80_0000): "[RIPCURRENT] boot slot: a|b".
booted_slot() {
    local f
    f=$(mktemp)
    for _ in $(seq 20); do timeout 5 "$BRIDGE" status >/dev/null 2>&1 && break; sleep 1; done
    timeout 60 "$BRIDGE" read FD800000 10000 "$f" >/dev/null 2>&1 || true
    strings "$f" | awk '/boot slot:/ {s=$NF} END {print s}'
    rm -f "$f"
}

# fastboot's own verdict on every write (Claude memories/husky_flash_paths.md: a night of captures once ran on a stale build behind a failed flash the script hid).
flash() {
    local out
    out=$(fastboot flash "$1" "$2" 2>&1) || true
    echo "$out" | grep -E "Sending|Writing|FAIL" | sed "s/^/   $1: /"
    if echo "$out" | grep -q FAIL || ! echo "$out" | grep -q "^Writing.*OKAY"; then
        echo "== $1 was NOT written" >&2
        return 1
    fi
}

# The gate as a whole signed boot partition: $1 the gate image, $2 where the signed partition goes. Nothing is left at $2 unless the signing succeeded.
sign_gate() {
    [ -f "$AVB_KEY" ] || { echo "no AVB key at $AVB_KEY: refusing an unsigned gate" >&2; return 1; }
    rm -f "$2"
    if ! "$MKIMG" avb-footer --key "$AVB_KEY" --google-boot "$AVB_TEMPLATE" --image "$1" -o "$2" 2>&1 | sed 's/^/   avb: /' || [ ! -s "$2" ]; then
        echo "== signing failed" >&2
        rm -f "$2"
        return 1
    fi
}

# Before the first write of a seed's gate: the running ferros is asked what kernels its vault holds, and the answer must say an active kernel, proven (`ferros-bridge kernel status`, whose line is ferros_onevault `kernels_words`: "active kernel <16 hex digits> of A#<n> bytes, proven, ...").
# Fails closed: a bridge without the verb, a device that is not running ferros, an answer in other words, an unproven or absent kernel, or a vault on one half all refuse, and nothing is written.
# "unproven" does not match: the words looked for are "bytes, proven".
preflight() {
    local out
    if ! out=$(timeout 60 "$BRIDGE" kernel status 2>&1); then
        echo "$out" | sed 's/^/   kernel status: /' >&2
        echo "== the device did not answer 'ferros-bridge kernel status' (ferros must be running, with a kernel and a bridge that have the verb): the vault is not known to hold a kernel; nothing flashed" >&2
        echo "== from fastboot: 'fastboot reboot' into the build the slots hold, or tools/husky-cold.sh --boot <rescue image>, then run this again" >&2
        exit 1
    fi
    echo "$out" | sed 's/^/   kernel status: /'
    if echo "$out" | grep -q "DEGRADED"; then
        echo "== the vault is on one half: nothing flashed" >&2
        exit 1
    fi
    if ! echo "$out" | grep -Eq "active kernel [0-9A-F]{16} of A#[0-9]+ bytes, proven"; then
        echo "== the vault does not say it holds an active, proven kernel: a seed in the slots would start nothing, or a kernel that has never run; nothing flashed" >&2
        echo "== put a kernel in the vault (a kernel update is a vault write), start it once from the seed with tools/husky-cold.sh --boot <the seed's gate> so it proves itself, then run this again" >&2
        exit 1
    fi
}

case "${1:-}" in
    --read)
        read_report
        exit 0
        ;;
    --android)
        # The gate's development door: `diag android` leaves the marker and resets; the gate then boots Android once (BOOT.md "Back to Android"). From fastboot, boot the gate first.
        if fastboot devices | grep -q .; then
            fastboot reboot >/dev/null 2>&1
            wait_boot 600 || { echo "ferros did not come up to take the request" >&2; exit 1; }
        fi
        timeout 60 "$BRIDGE" diag android >/dev/null 2>&1 || true
        android_up && echo "== Android up" || { echo "Android did not come up" >&2; exit 1; }
        read_report
        exit 0
        ;;
esac

BOOT_ONLY=0
if [ "${1:-}" = --boot ]; then
    BOOT_ONLY=1
    shift
    [ -n "${1:-}" ] || { echo "--boot takes an image (tools/husky-hv.sh makes them in target/hv)" >&2; exit 2; }
fi

( cd "$REPO" && cargo build -q -p ferros-mkimg && cargo build -q -p ferros-bridge )
if [ -n "${1:-}" ]; then
    GATE=$1
else
    # The hv gate with the signed seed packed in (tools/husky-hv.sh, which wants FERROS_SEED_KEY), the image both slots boot.
    ( cd "$REPO" && tools/husky-hv.sh >/dev/null )
    GATE=$REPO/target/hv/boot_a_hv.img
    # The gate must be newer than the seed it packs, and the packed seed newer than the seed that was built (2026-12-03: two flashes wrote the morning's gate again while the image it packs had been rebuilt, the new build never reached the device, and nothing here said so).
    [ "$REPO/target/hv/seed.bin" -nt "$REPO/target/aarch64-unknown-none/release/ferros_seed" ] || { echo "== target/hv/seed.bin is older than the seed's build (target/aarch64-unknown-none/release/ferros_seed): the seed was not signed and packed again; nothing flashed" >&2; exit 1; }
    [ "$GATE" -nt "$REPO/target/hv/seed.bin" ] || { echo "== $GATE is older than target/hv/seed.bin, the seed it packs: the gate was not rebuilt; nothing flashed" >&2; exit 1; }
fi
[ -f "$GATE" ] || { echo "no image at $GATE" >&2; exit 1; }
mkdir -p "$KEEP"

# The template: target/avb/boot.img, else the newest kept image (each is a signed partition with the same size and properties).
if [ ! -f "$AVB_TEMPLATE" ]; then
    AVB_TEMPLATE=$(ls -t "$KEEP"/*.img 2>/dev/null | head -1)
    [ -n "$AVB_TEMPLATE" ] || { echo "no signing template: neither target/avb/boot.img nor a kept image in $KEEP" >&2; exit 1; }
fi
PART_SIZE=$(stat -c%s "$AVB_TEMPLATE")

if [ $BOOT_ONLY = 1 ]; then
    # From RAM: the bootloader runs a whole signed partition image and nothing less (SEED.md "Measured on husky", 2026-12-10), so the image is signed as a slot's would be, beside it in target/hv, and handed to `fastboot boot`. No partition is written and no image is kept.
    if [ "$(stat -c%s "$GATE")" = "$PART_SIZE" ]; then
        RAM=$GATE
    else
        RAM=$REPO/target/hv/ram_$(basename "$GATE")
        sign_gate "$GATE" "$RAM" || { echo "== nothing started" >&2; exit 1; }
    fi
    to_fastboot
    echo "== fastboot boot $(basename "$RAM"): from RAM, no slot written"
    fastboot boot "$RAM"
    if wait_boot 300; then
        echo "== ferros is up from $(basename "$GATE"). The seed's words, if a seed ran: $BRIDGE read FD600800 80 (stage times, then the stage word at G#FD60_0878); its lines: $BRIDGE read FD3FF000 10000"
        exit 0
    fi
    echo "== no ferros on USB from $(basename "$GATE"). No slot was written: the device resets into the build its slots hold (or sits in fastboot); the seed's stage word is then read from that build with $BRIDGE read FD600800 80" >&2
    exit 1
fi

# What may go to a slot: never an image made to be started from RAM.
case "$(basename "$GATE")" in
    rescue_* | unsigned_* | ram_*)
        echo "== $(basename "$GATE") is not for a slot (a rescue kernel's gate, an unsigned seed's, or an image signed for a RAM start): the slots hold only the signed seed's gate. From RAM: tools/husky-cold.sh --boot $GATE" >&2
        exit 2
        ;;
esac

# Whether the vault must hold a kernel before this image goes on: yes for every image but a gate kept from before the seed (`boot_*`, a whole signed partition), which carries its own kernel and is the way back.
ASK_VAULT=1
if [ "$(stat -c%s "$GATE")" = "$PART_SIZE" ]; then
    # Already a whole signed partition: a kept image goes back on as it is, its blake3 checked first.
    PART=$GATE
    if [ -f "$PART.b3" ]; then
        ( cd "$(dirname "$PART")" && b3sum -c --quiet "$(basename "$PART").b3" ) || { echo "$PART does not match its blake3" >&2; exit 1; }
        echo "== kept image: $PART (blake3 checked)"
    else
        echo "== whole-partition image with no .b3 beside it: $PART, flashed as is"
    fi
    case "$(basename "$PART")" in
        boot_*)
            ASK_VAULT=0
            echo "== a gate kept from before the seed: it carries its own kernel, the vault is not asked"
            ;;
    esac
    [ $ASK_VAULT = 0 ] || preflight
else
    # Asked before anything is signed or kept, and long before the first write.
    preflight
    BRANCH=$(git -C "$REPO" rev-parse --abbrev-ref HEAD | tr '/' '-')
    COMMIT=$(git -C "$REPO" rev-parse --short=8 HEAD)
    git -C "$REPO" diff --quiet HEAD -- || COMMIT=${COMMIT}_dirty
    TMP=$KEEP/.signing.img
    sign_gate "$GATE" "$TMP" || { echo "== nothing flashed" >&2; exit 1; }
    # The name carries the build and the start of the image's own blake3: every signing has a fresh salt, so the same build signed twice is two images.
    B3=$(b3sum --no-names "$TMP")
    NAME=seed_${BRANCH}_${COMMIT}_${B3:0:8}.img
    mv "$TMP" "$KEEP/$NAME"
    echo "$B3  $NAME" > "$KEEP/$NAME.b3"
    PART=$KEEP/$NAME
    echo "== kept: $PART (blake3 ${B3:0:16}..)"
fi

to_fastboot
HOME_SLOT=$(fastboot getvar current-slot 2>&1 | awk '/current-slot/ {print $2}')
case "$HOME_SLOT" in
    a) OTHER=b ;;
    b) OTHER=a ;;
    *) echo "fastboot did not name the current slot ('$HOME_SLOT')" >&2; exit 1 ;;
esac
echo "== booting slot: $HOME_SLOT"

# The booting slot first, the other slot only once it has booted ferros (BOOT.md "write slot B, verify, only then slot A"): a build that dies early stops here, with the other slot still the last good one.
flash "boot_$HOME_SLOT" "$PART"
fastboot reboot
if wait_boot 900; then
    SLOT=$(booted_slot)
    if [ "$SLOT" != "$HOME_SLOT" ]; then
        echo "== slot $HOME_SLOT did not boot ferros (ABL booted slot '${SLOT:-?}'); slot $OTHER left as it was" >&2
        exit 1
    fi
else
    echo "== no ferros from slot $HOME_SLOT (the seed started nothing and the gate went to fastboot, an Android-only gate, or the build died); slot $OTHER left as it was" >&2
    exit 1
fi
echo "== slot $HOME_SLOT boots this build; now slot $OTHER"
to_fastboot
flash "boot_$OTHER" "$PART"
fastboot reboot
if wait_boot 600; then
    echo "== both slots carry $(basename "$PART"); slot $(booted_slot) booted"
    sleep 1
    "$BRIDGE" diag 2>/dev/null || echo "(diag failed: retry $BRIDGE diag)"
    exit 0
fi
exit 1
