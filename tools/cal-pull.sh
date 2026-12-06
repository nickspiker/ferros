#!/usr/bin/env bash
# Every reading Cal kept (payloads/cal keep.rs, version 26 on: each capture and each sweep step, one item of kind "light sensor calibration" in the person's hold, kept the moment it is read) pulled into a directory the owner names, one complete VSF file a reading.
# The console is the live readout only: its ring is 256 KiB shared with every process, about six minutes of lines, so it is never the keeper (2026-12-05 evening: it overwrote fourteen minutes of captures).
# Usage: tools/cal-pull.sh <dir>   e.g. /mnt/Harbor/Code/keys/husky/cal-2026-12-05/kept   (device data never goes in this repo)
# Each file is <made, Eagle oscillations, 16 hex digits>-<the item's id, first 8 bytes>.vsf, so `ls` lists them in the order taken; a file already there with the card's BLAKE3 is left alone, so a pull again brings only what is new.
# A file holds section `capture` or `sweep` (the reading: its number, its session, when, what the panel showed, the console's line), then `dark` (and `lit` for a sweep step): integrations, astep, atime, delay, lost, and a field per channel, its gain code (u) and its sum in code 8 units (f5).
# `vsfinfo <file>` shows one.
# Needs the device attested (the hold is the person's) and its USB link; the bridge's `items pull` does the work, as the person, who may open every kind.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
[ $# -eq 1 ] || { echo "usage: tools/cal-pull.sh <dir>   (outside the repo: device data lives under /mnt/Harbor/Code/keys/husky/)" >&2; exit 1; }
dir=$(realpath -m "$1")
case "$dir/" in
    "$here"/*) echo "$dir is inside the ferros repo: device data never goes in it (/mnt/Harbor/Code/keys/husky/ is the place)" >&2; exit 1 ;;
esac
mkdir -p "$dir"
cd "$here"
# Cal's option, its identity across versions (tools/cal-kist.sh): only Cal's readings, whatever else of the kind the hold holds.
cargo run -q -p ferros-bridge -- items pull "light sensor calibration" "$dir" --option 740394985aef8bc8546a514c5bba88074e129def042dab78a2189e7bbd459006
