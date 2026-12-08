#!/bin/bash
# Keeps a std build directory from linking a stale std or ferros_rt. Usage: tools/std-fresh.sh <cargo target dir> before the build, tools/std-fresh.sh <cargo target dir> built after it; __CARGO_TESTS_ONLY_SRC_ROOT names the library the build takes std from, as the build scripts set it.
# WHY: cargo's -Zbuild-std does not look at the modification times of the library it builds std from (the fork's library and crates/rt, which the fork's std names by path), so a build directory made before a change to either says Finished and links the old one.
# Measured 2026-12-08: after crates/rt/src/time.rs changed at 14:52, Mahere's build directory kept its 12:48 ferros_rt and linked the old time reader, Lumis's 0.2.112 linked a ferros_rt of 2026-11-30, and the production set's icondec one of 2026-12-06.
# Before the build: each profile directory whose stamp is older than any file of those sources, or that has no stamp, loses its fingerprints, so everything in it compiles again, and the time is marked. After it: every profile directory's stamp takes the marked time, so an edit made during a build is seen by the next.
set -e
src=${__CARGO_TESTS_ONLY_SRC_ROOT:?std-fresh: the library std is built from is not named}
rt=$src/../../../crates/rt
[ -d "$rt" ] || { echo "std-fresh: no ferros_rt at $rt" >&2; exit 1; }
if [ "$2" = built ]; then
    for p in "$1"/aarch64-unknown-ferros/*/; do
        [ -d "$p" ] && cp -p "$1/.ferros-std-started" "$p.ferros-std-stamp"
    done
    exit 0
fi
for p in "$1"/aarch64-unknown-ferros/*/; do
    [ -d "$p.fingerprint" ] || continue
    if [ ! -e "$p.ferros-std-stamp" ] || [ -n "$(find -L "$src" "$rt" -type f -newer "$p.ferros-std-stamp" -print -quit)" ]; then
        echo "std-fresh: std's sources are newer than $p (or it has no stamp): everything in it compiles again"
        rm -rf "$p.fingerprint"
    fi
done
mkdir -p "$1"
touch "$1/.ferros-std-started"
