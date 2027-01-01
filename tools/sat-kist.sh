#!/bin/bash
# The satellite puck as a stowed kist (std/sat, docs/PUCKS.md "The satellite puck"): its image (tools/sat-build.sh; `--no-build` takes the last one) signed into a capsule declaring `puck` (its circle), `gps` (its place) and `udp` (the fetch), in that order: the puck reads its slots by it (std/sat/src/puck.rs).
# FERROS_SAT_SOURCE (`http://host[:port]`) is where the built puck fetches; it is the build's (tools/sat-build.sh) and no address is the puck's own until the owner names one.
# Its name is Zenith since 2027-01-01 (the owner: "I don't like satellite", "zenith it is!"); the option, the crate and the label "satellite images" keep theirs.
# The option is the puck's identity across versions (ORACLE.md section 5: minted once, 2026-12-24, blake3 of "ferros puck satellite"); never change it.
# The key: a developer key (a native image, so no project key: KISTS.md "Whose key signs a kist"), handed to the bridge as $FERROS_DEV_KEY (one already set wins); the path is passed, the key never leaves the bridge's process.
# Its own icon in the one icon format (assets/pucks/satellite.vsf, tools/app-icons), signed with the capsule: what its circle shows until its first square is ready (owner, 2026-12-11). Signed without one while that file does not exist, its circle slate grey, and said.
# Environment: FERROS_BRIDGE (the bridge to run), CARGO_TARGET_DIR (the build's), SAT_VERSION (else std/sat/Cargo.toml's), SAT_CAPSULE (the output).
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here"
build=1; stow=1
for a in "$@"; do
    case $a in
        --no-build) build=0 ;;
        --no-stow) stow=0 ;;
        *) echo "usage: tools/sat-kist.sh [--no-build] [--no-stow]" >&2; exit 1 ;;
    esac
done
[ "$build" = 0 ] || tools/sat-build.sh
bin=${CARGO_TARGET_DIR:-$here/std/sat/target/ferros}/aarch64-unknown-ferros/release/sat.bin
version=${SAT_VERSION:-$(sed -n -E 's/^version = "([0-9.]+)"$/\1/p' std/sat/Cargo.toml | head -n 1)}
[ -n "$version" ] || { echo "no version: set SAT_VERSION or check std/sat/Cargo.toml" >&2; exit 1; }
out=${SAT_CAPSULE:-target/sat.capsule.vsf}
B=${FERROS_BRIDGE:-target/debug/ferros-bridge}
icon=assets/pucks/satellite.vsf
icon_arg=()
if [ -f "$icon" ]; then icon_arg=(--icon "$icon"); else echo "sat-kist: no icon at $icon: slate grey until its square" >&2; fi
FERROS_DEV_KEY="${FERROS_DEV_KEY:-/mnt/Harbor/Code/keys/developer-nick.key.vsf}" "$B" capsule "$bin" "$out" --kist Zenith --option 7864f9cc375237c5b5988daa743e367abae4281de3657c116d99557c48438e92 --version "$version" \
    --want puck "its circle on the deck" --want gps "the ground around where you are, to 10 km" --want udp "to fetch the satellite's picture of your region" --asked-at-launch gps --asked-at-launch udp "${icon_arg[@]}"
[ "$stow" = 1 ] || exit 0
# Not -q: a build, or a wait on another build's lock, says so instead of looking like a silent device.
cargo run -p ferros-send -- send "$out"
