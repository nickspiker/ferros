#!/bin/bash
# std/hello as a masked kist (docs/SANDBOX.md "Masked std apps": "a masked hello sealed and run on a device"): the first std program a production device can stow with no warrant, because its code is masked and the device's own checker reads it at the stow.
# Built by tools/ferros-masked-std-build.sh in its strict mode (the program, std, core, alloc and panic_abort in one module, compiler_builtins beside it, every instruction thru ferros-as, the host's checker with no refusal or no image), then signed by the owner's developer key with every egg and its whole public bundle (kistcat kist; KISTS.md "Trust on first stow"), as tools/clock-kist.sh signs the Clock. No warrant is made and the ferros key is never read.
# What it proves when it runs: ferros_rt's entry and relocations under the mask, its heap in a ring arc, thread-locals (the thread pointer's two forms), twelve threads with their stacks from the heap, a mutex and a condition variable, two sleeps and both clocks.
# Its proof on a production device, which keeps no console: the kernel keeps every process's end in the flash log with its exit value and its last line (process.rs `death_line`), so `ferros-bridge log kept` shows "Masked hello: ended, exit G#0000000000000000; its last line: done in A#<n> us; exit 0" when every step before it ran; a fault or a panic is kept there in its place, with its frames.
# Its rights: none asked. It has no window: a tap on its circle runs it once and it ends.
# The device must run a kernel whose checker takes the thread pointer's forms (crates/sandbox since 0667b52b, 2026-12-09); an older one refuses it at the stow's code stage ("the checker refused its code").
# The option is the kist's identity across versions (ORACLE.md section 5): blake3 of "ferros kist masked std hello", minted 2026-12-09; never change it. Raise VERSION with every capsule offered.
# BTI=1 builds it with landing pads and signs it so (SANDBOX.md "BTI").
# FERROS_MASKED_STD_OUT: the build's directory, as the build script takes it (default target/masked-std). The key: $FERROS_DEVELOPER_KEY (default the owner's), its public record beside it (.pub.vsf); the paths are passed, the key never leaves kistcat's process.
# Written to target/kists/hello-masked.capsule.vsf. Not stowed: the session that holds the device offers it (`cargo run -p ferros-send -- send target/kists/hello-masked.capsule.vsf`).
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here"
key=${FERROS_DEVELOPER_KEY:-/mnt/Harbor/Code/keys/developer-nick.key.vsf}
record=${key%.key.vsf}.pub.vsf
root=${FERROS_MASKED_STD_OUT:-$here/target/masked-std}
FERROS_REPO="$here" FERROS_MASKED_STD_OUT="$root" tools/ferros-masked-std-build.sh std/hello stdhello
M=$root/stdhello
out=target/kists/hello-masked.capsule.vsf
mkdir -p target/kists
cargo run -q --release --manifest-path tools/kistcat/Cargo.toml -- kist --key "$key" --record "$record" \
    --masked "$M/stdhello.bin" --text-len "$(cat "$M/stdhello.textlen")" ${BTI:+--bti} \
    --name "Masked hello" --option c077ba356a445131077c68aa52fa101f81aa3a99601af13a2412a432a5fcfd1d --version "${VERSION:-0}" \
    --out "$out"
echo "hello-masked-kist: $out, A#$(stat -c %s "$out") bytes, blake3 $(b3sum --no-names "$out")"
