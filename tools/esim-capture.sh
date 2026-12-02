#!/usr/bin/env bash
# The eSIM capture under Android on the Pro (WATEO.md step 1, owner 2026-12-01: "Provision under Android and monitor?"): the LPA's ES10 traffic to the eUICC two ways at once, Android's own radio log (the LPA logs every APDU it sends the chip) and a kprobe trace of every AP to CP frame (tools/esim-trace.sh), with a mark between the steps the person does on the screen. Everything lands in /mnt/Harbor/Code/keys/husky/esim-capture-<date>/: the captures carry the EID and the ICCID and never enter the repo.
# Usage: tools/esim-capture.sh [--switch-only], from anywhere   (the Pro in Android, rooted, on the cable; then follow the prompts). --switch-only skips the download: the EID read and the disable and enable of a profile already on the chip, which costs no activation code and gives the framing the first run lost (2026-12-02).
set -uo pipefail
SWITCH_ONLY=0; [ "${1:-}" = "--switch-only" ] && SWITCH_ONLY=1
ADB=${ADB:-$HOME/android-sdk/platform-tools/adb}
# The trace script beside this one, wherever this one is run from.
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=/mnt/Harbor/Code/keys/husky/esim-capture-$(date +%Y%m%d-%H%M%S)
mkdir -p "$OUT"
say() { echo "== $*"; }
die() { echo "STOP: $*" >&2; exit 1; }
# A dead adb transport from an earlier reset (the device enumerated, adb blind): one server restart before giving up.
$ADB get-state 2>/dev/null | grep -q device || { $ADB kill-server 2>/dev/null; sleep 2; $ADB start-server >/dev/null 2>&1; sleep 3; }
$ADB get-state 2>/dev/null | grep -q device || die "no device on adb (the Pro in Android with USB debugging on)"
$ADB shell su -c id 2>/dev/null | grep -q uid=0 || die "no root (Magisk's su)"
say "the device: $($ADB shell getprop ro.product.device) Android $($ADB shell getprop ro.build.version.release)"
$ADB push "$HERE/esim-trace.sh" /data/local/tmp/esim-trace.sh >/dev/null && $ADB shell su -c "chmod 755 /data/local/tmp/esim-trace.sh" || die "the trace script did not push"
# The activation codes as the owner reads them off the order, never written anywhere but the terminal.
[ $SWITCH_ONLY = 1 ] || say "the Hologram codes (the CSV at keys/hologram): enter one on the device under Settings, Network, SIMs, add eSIM, enter manually; the PDF beside it has the same as a QR"
[ $SWITCH_ONLY = 1 ] || awk -F, 'NR>1 {print "  profile " NR-1 ": " $7}' /mnt/Harbor/Code/keys/hologram/HOLOGRAM_H216855_G3-eSIM-DD.csv
say "the radio and main logs from now, verbose, to $OUT"
$ADB logcat -c
$ADB logcat -b radio -b main -v threadtime '*:V' > "$OUT/logcat.txt" 2>/dev/null &
LOGCAT=$!
$ADB shell su -c "/data/local/tmp/esim-trace.sh on" | tee "$OUT/probes.txt"
grep -q esimtx "$OUT/probes.txt" || die "the txq_write probe did not arm (the symbol or the tracefs path differs; compare /data/adb/post-fs-data.d/ril-debug.sh on the device)"
# The host port wedges at the device's USB changes (a -71 storm, "Claude memories/feedback_usb_port_wedge.md"): before every mark, wait for adb back, kicking the port when the kernel gave it up, and start the log again if the drop ended it.
wait_adb() {
    local tries=0
    until $ADB get-state 2>/dev/null | grep -q device; do
        "$HERE/usb-kick.sh" --if-wedged >/dev/null 2>&1 || true
        sleep 2
        # The modem's state changes reset the device on the host's side (a -71 and "reset SuperSpeed USB device"), which leaves it enumerated with adb's transport dead: a server restart finds it again (2026-12-02, three times in one capture).
        tries=$((tries + 1))
        if [ $((tries % 4)) = 0 ]; then
            $ADB kill-server 2>/dev/null; sleep 1; $ADB start-server >/dev/null 2>&1
        fi
    done
    if ! kill -0 $LOGCAT 2>/dev/null; then
        say "the log ended with the USB drop; started again (what the drop covered is in the device's own buffer: adb logcat -b radio -d)"
        $ADB logcat -b radio -b main -v threadtime '*:V' >> "$OUT/logcat.txt" 2>/dev/null &
        LOGCAT=$!
    fi
}
# The mark is one word: the device shell parses the command line su is handed, so no spaces, quotes or parentheses go in it.
step() {
    say "$2"
    read -r -p "   press enter when done: " _
    wait_adb
    date +%T >> "$OUT/steps.txt"; echo "  $1 $2" >> "$OUT/steps.txt"
    $ADB shell su -c "/data/local/tmp/esim-trace.sh mark $1"
}
$ADB shell su -c "/data/local/tmp/esim-trace.sh mark 'start'"
step step0 "step 0: read the EID (Settings, About phone, SIM status, EID) and note it on paper"
if [ $SWITCH_ONLY = 0 ]; then
    step step1 "step 1: add the eSIM with profile 1's code (enter manually), let it download; do not enable yet"
    step step2 "step 2: enable the new SIM for mobile data, wait for the signal bars, open a page over it"
fi
step step3 "step 3: disable it (turn it off in SIMs), wait, enable it again"
step step4 "step 4: look at the Hologram dashboard: the SIM live, the data used; then stop here (delete only if told the code is reusable)"
wait_adb
$ADB shell su -c "/data/local/tmp/esim-trace.sh mark 'end'"
# The device's own radio buffer too, for whatever a drop cut out of the live log.
$ADB logcat -b radio -d -v threadtime > "$OUT/logcat-radio-buffer.txt" 2>/dev/null
# The dump before the probes come off: removing a kprobe event drops its records from the ring, so a dump after `off` reads an empty buffer (two runs lost that way, 2026-12-02).
$ADB shell su -c "/data/local/tmp/esim-trace.sh dump /data/local/tmp/esim-trace.txt" && $ADB pull /data/local/tmp/esim-trace.txt "$OUT/trace.txt" >/dev/null
$ADB shell su -c "/data/local/tmp/esim-trace.sh off" >/dev/null
$ADB shell su -c "rm /data/local/tmp/esim-trace.txt"
kill $LOGCAT 2>/dev/null
say "the LPA's APDU lines in the radio log:"
grep -c -i "EuiccCard\|ApduSender\|es10\|ES10\|openLogicalChannel\|iccTransmitApdu" "$OUT/logcat.txt" || true
say "frames in the trace: $(grep -c esimtx_txq_write "$OUT/trace.txt") up, $(grep -c esimrx_pass "$OUT/trace.txt") down; files in $OUT"
