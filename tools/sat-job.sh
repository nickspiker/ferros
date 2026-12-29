#!/bin/bash
# The satellite baker as a standing job (docs/PUCKS.md "The job"; owner, 2026-12-28: "I'd say we just build it for real and I'll watch the meter").
# Each scan of a bird, as it lands in NOAA's bucket: the three pictures baked north of the equator, the blocks and spans a device fetches made from them, and those copied to where they are served from.
# Nothing here signs: the spans are unsigned until the feed's key exists, and no key is ever on the machine this runs on.
#
# sat-job.sh BIRD WORK
#   BIRD      18 or 19
#   WORK      a folder of this job's own: bakes/ (a scan's cells, kept while its span may still be coded), root/ (blocks/ and spans/, what is served), last (the scan baked last)
#   SAT_BAKE  the sat-bake binary (default: sat-bake on the PATH)
#   SAT_SYNC  a command run after each scan with the folder to copy as its last argument, once for root/blocks and then once for root/spans (blocks first: a span never names a block that is not there yet); none, and nothing is copied
#
# It asks NOAA's listing for a new scan once a minute while there is none.
# A bird scans every ten minutes and NOAA offers a notice of each new file (an SNS topic); this job does not take it yet, so the minute's wait is a stand-in and not a deadline of anything.
set -u -o pipefail
bird=$1
work=$2
bake=${SAT_BAKE:-sat-bake}
mkdir -p "$work/bakes" "$work/root" "$work/part"
last=$(cat "$work/last" 2>/dev/null || true)
while true; do
    scan=$("$bake" latest --bird "$bird") || { echo "no listing; again in a minute"; sleep 60; continue; }
    if [ "$scan" = "$last" ]; then
        sleep 60
        continue
    fi
    began=$(date +%s)
    ok=1
    for picture in daylight emitted crossover; do
        # Baked aside and moved in whole: `blocks` reads every folder under bakes/, and a half-written one is not a bake.
        part="$work/part/$scan-$picture"
        rm -rf "$part"
        mkdir -p "$part"
        "$bake" bake --bird "$bird" --out "$part" --picture "$picture" --north --scan "$scan" | tail -1 || ok=0
        [ "$ok" = 1 ] && [ ! -e "$work/bakes/$scan-$picture" ] && mv "$part" "$work/bakes/$scan-$picture"
    done
    if [ "$ok" != 1 ]; then
        echo "scan $scan: a picture did not bake; again in a minute"
        sleep 60
        continue
    fi
    baked=$(date +%s)
    "$bake" blocks --bakes "$work/bakes" --out "$work/root" | tail -1 || { echo "scan $scan: the blocks were not made; again in a minute"; sleep 60; continue; }
    coded=$(date +%s)
    if [ -n "${SAT_SYNC:-}" ]; then
        $SAT_SYNC "$work/root/blocks" && $SAT_SYNC "$work/root/spans" || echo "scan $scan: not copied"
    fi
    # A bake is read again only while its span fills and at the one scan after it is over: 260 minutes covers both, two spans and the scan after.
    find "$work/bakes" -mindepth 1 -maxdepth 1 -mmin +260 -exec rm -rf {} +
    # A block is kept 6144 minutes, a little over four days (owner, 2026-12-29, of a clip longer than a day: "add the extra time for cache"): the spans name a day and two hours of them today, and a window of two or three days finds its blocks still here.
    # Keeping costs disk alone, about 11 GB a day; nothing is baked or coded again.
    find "$work/root/blocks" -type f -mmin +6144 -delete
    last=$scan
    echo "$scan" > "$work/last"
    echo "scan $scan: baked in $((baked - began)) s, coded in $((coded - baked)) s, copied in $(($(date +%s) - coded)) s; $(du -sh "$work/root" | cut -f1) served, $(du -sh "$work/bakes" | cut -f1) of bakes"
done
