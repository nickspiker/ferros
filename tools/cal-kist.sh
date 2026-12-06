#!/bin/bash
# Cal, the light sensors' calibration kist (payloads/cal; owner, 2026-12-03, the calibration with his lights and spectrometer): a black window with a meter and two buttons, "capture" (the light sensors read with the glass black) "sweep" (the panel's own light at the sensor mapped) and "white" (a full white field held for the i1 Pro), each on the console (docs/SENSORS.md "The light mailbox").
# Built masked (tools/ferros-masked-build.sh), then signed by the owner's developer key with every egg and its whole public bundle (kistcat kist; KISTS.md "Trust on first stow"), its developer's name from the key's public record. Written to target/kists/cal.capsule.vsf.
# It wants one right (version 26): `items`, the person's things, making the kind "light sensor calibration", so each capture and each sweep step is kept in the hold the moment it is read (payloads/cal keep.rs; the console ring overwrote fourteen minutes of the owner's captures, 2026-12-05 evening); asked once at its first launch after the stow, its grant slot 7. Everything else it uses is the implicit set (display, touch, its surface), and the light mailbox opens with no proof, as the thermometer's. tools/cal-pull.sh reads the kept readings back.
# Then stowed, unless --no-stow (docs/KISTS.md "Stowing"): `ferros send` offers it to the device over USB, its stower checks and seals it, and the person attested there says Stow or Cancel on its screen.
# The option is Cal's identity across versions (ORACLE.md §5): minted once on 2026-12-03 as blake3("ferros kist cal 2026-12-03"), kept; never change it.
# The version is in the capsule's signed declaration; raise it with every capsule published ($VERSION, default 27: 0 the first stow, 1 the meter, 2 the sweep, 3 its find by bands, 4 the full fields, 5 the lux metric and 21 px fine patches, 6 the grid, 7 one button and the measured centre, 8 fields read once the gain settles, 9 capture back, 10 the sweep's patches marked as the panel's own codes, `window::PANEL`, for the display's present stage of 2026-12-04, 11 to 13 the held fields, 14 the gain ladder, 15 the buttons sized from the window so the row fits at every scale, 16 the ladder's steps settled by the AoC's stamps over a whole integration time, 17 two integration times after each show before the run, 18 the run a band of clear counts held over a whole integration time, 19 every sample on the console and 32 s a step at most, 20 the ladder in the AoC's 200 ms bucket, not HBM, 21 capture on the chip's own block, 22 the sweep too, both windows, 23 a withdrawal by mistake, 24 the sweep again, 25 sums in code 8 units, no restart at a gain change, 26 every capture and sweep step kept in the hold, 27 a capture's lost the growth of the driver's counter).
# The key: $FERROS_DEVELOPER_KEY (default the owner's), its public record beside it (.pub.vsf); the paths are passed, the key never leaves kistcat's process.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here"
key=${FERROS_DEVELOPER_KEY:-/mnt/Harbor/Code/keys/developer-nick.key.vsf}
record=${key%.key.vsf}.pub.vsf
tools/ferros-masked-build.sh cal
M=target/masked/cal
out=target/kists/cal.capsule.vsf
mkdir -p target/kists
cargo run -q --release --manifest-path tools/kistcat/Cargo.toml -- kist --key "$key" --record "$record" \
    --masked $M/cal.bin --text-len "$(cat $M/cal.textlen)" \
    --name Cal --option 740394985aef8bc8546a514c5bba88074e129def042dab78a2189e7bbd459006 --version "${VERSION:-27}" \
    --want items "to keep every calibration reading on this device as it is taken" \
    --makes "light sensor calibration" "each capture and sweep step, its counts and what the panel showed" \
    --out "$out"
[ "${1:-}" = --no-stow ] && exit 0
# Not -q: a build, or a wait on another build's lock, says so instead of looking like a silent device.
cargo run -p ferros-send -- send "$out"
