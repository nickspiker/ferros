#!/bin/bash
# The test kist of asking at use (payloads/asktest; docs/KISTS.md "Asking at use": "A yes goes live"): one asked want (udp), a word registered for its rights' bell, and a console line saying whether the want's slot holds the right at its start and after each ring.
# A development loop with nobody at the screen, as tools/aliastest-kist.sh: built native (cargo el0), signed by the developer key at $FERROS_DEV_KEY, kept in the attested person's list by the bridge's development stow, launched and granted thru init's `launch` endpoint by epcall, as the map does both.
#   tools/asktest-kist.sh build     the capsule, target/kists/asktest.capsule.vsf
#   tools/asktest-kist.sh stow      into the person's list, its want answered no (a launch still waits on an answer until the launch that waits on nothing is built)
#   tools/asktest-kist.sh launch    launched: the console says "asktest: started: its slot is empty"
#   tools/asktest-kist.sh yes       the want answered yes in the list, then init's OP_GRANT: "asktest: the rights' bell rang: its slot holds the right", the same process
#   tools/asktest-kist.sh no        the want answered no, then init's OP_RELAUNCH (a revoke is kill and relaunch): "asktest: started: its slot is empty", a new process
# The option was minted 2026-12-22; never change it.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here"
R=target/el0/aarch64-unknown-none/release
B=target/debug/ferros-bridge
out=target/kists/asktest.capsule.vsf
op() { "$B" spawn $R/epcall.bin "$1$(b3sum --no-names $out)" --name epcall --use launch | grep -a "^proc:" | tail -n 1; }
case "${1:-}" in
    build)
        cargo el0 -q -p ferros-payload-asktest -p ferros-payload-epcall
        for x in asktest epcall; do aarch64-linux-gnu-objcopy -O binary $R/$x $R/$x.bin; done
        cargo build -q -p ferros-bridge
        mkdir -p target/kists
        "$B" capsule $R/asktest.bin $out --kist "Ask test" --option 3a77111b010bd5f806b24820388edb78db9bae2195890d5a73f0f6f5486994ba --version 0 --want udp "to show a yes going live"
        ;;
    stow)
        "$B" kist stow $out | tail -n 2
        "$B" kist answer "Ask test" udp off | tail -n 1
        ;;
    launch) op 00;;
    yes)
        "$B" kist answer "Ask test" udp on | tail -n 1
        op 03
        ;;
    no)
        "$B" kist answer "Ask test" udp off | tail -n 1
        op 01
        ;;
    *) sed -n '2,9p' "$0"; exit 1;;
esac
