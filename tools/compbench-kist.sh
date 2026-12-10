#!/bin/bash
# The circle benchmark (compbench mode 25, docs/PUCK-LAYERS.md "The measurement") as a kist, so a production device can run it: a tap on its circle runs the five circle kernels once, keeps every line in the flash log (read back with `ferros-bridge log kept`) and ends.
# Native, not masked: a production build gives a masked kist three empty GPU slots (docs/GPU-KISTS.md 1.6, KISTS.md "Native kists warranted by the ferros key"), and the benchmark is nothing but GPU work. Signed by the owner's developer key, as his other native kists are (FERROS_DEV_KEY, default keys/developer-nick.key.vsf; the path is passed, the key never leaves the bridge's process). A production build runs it only with the ferros key's warrant (`kistcat warrant`), which is made on the owner's word in the session that signs with that key, never by this script.
# Its rights: none asked. The GPU's three slots follow the implicit six (ferros_sys::gpu `kist_slots`), which the feature `kist` reads.
# The option is the kist's identity across versions (ORACLE.md section 5): blake3 of "ferros kist circle bench", minted 2026-12-09; never change it. Raise VERSION with every capsule offered.
# Built in its own target directory (the `el0` alias spelled out), checked (tools/payload-check.sh), flattened, signed to target/kists/compbench.capsule.vsf. Not stowed: the owner stows it (`cargo run -p ferros-send -- send <capsule>`).
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here"
key=${FERROS_DEV_KEY:-/mnt/Harbor/Code/keys/developer-nick.key.vsf}
T=$here/target/compbench-kist
R=$T/aarch64-unknown-none/release
out=$here/target/kists/compbench.capsule.vsf
mkdir -p "$here/target/kists"
cargo build -q --release --target aarch64-unknown-none --target-dir "$T" \
    --config "target.aarch64-unknown-none.rustflags=['-C', 'target-feature=-strict-align', '--cfg', 'chacha20_force_neon', '-C', 'force-frame-pointers=yes']" \
    --config "profile.release.debug='line-tables-only'" -p ferros-payload-compbench --features kist
FERROS_EL0_RELEASE=$R tools/payload-check.sh compbench
aarch64-linux-gnu-objcopy -O binary "$R/compbench" "$R/compbench.bin"
cargo build -q -p ferros-bridge
FERROS_DEV_KEY="$key" target/debug/ferros-bridge capsule "$R/compbench.bin" "$out" --kist "Circle bench" --option 898b81da5b7348c25895e8dd493f6a6f1bfe00f796145a5823368c48f494121e --version "${VERSION:-0}"
echo "compbench-kist: $out blake3 $(b3sum --no-names "$out")"
