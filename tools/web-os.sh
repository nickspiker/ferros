#!/bin/bash
# ferros's own programs built for a browser: the page's kernel (tools/web-kernel) and the payloads it runs, each a WebAssembly module over shared memory, beside the kernel's two scripts.
# The payloads are the device's, built from the same sources for wasm32 (docs/TOKA.md "Intrinsics"); nothing here is a second copy of them.
# Nightly, since a module over shared memory needs the standard library built with atomics (-Z build-std), and the kernel sleeps on its memory's words (the wait and notify instructions).
# Into target/web/os for now, with the page that tries it (host/test.html): it is not the site's until it shows the deck.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
out="$here/target/web/os"
# Shared memory, imported, so every thread's instance is over the one memory; as much as a 32-bit memory can hold, the address space and not a budget; the stack pointer and the table exported, so a thread starts on its own stack at its own entry.
flags="-C target-feature=+atomics,+bulk-memory,+mutable-globals -C link-arg=--shared-memory -C link-arg=--import-memory -C link-arg=--max-memory=4294967296 -C link-arg=--export=__stack_pointer -C link-arg=--export-table"
std="-Z build-std=core,alloc,compiler_builtins"
mkdir -p "$out"
RUSTFLAGS="$flags -C link-arg=--export=__wasm_init_tls -C link-arg=--export=__tls_size -C link-arg=--export=__tls_align" cargo +nightly build $std --manifest-path "$here/tools/web-kernel/Cargo.toml" --target wasm32-unknown-unknown --release
cp "$here/tools/web-kernel/target/wasm32-unknown-unknown/release/ferros_web_kernel.wasm" "$out/kernel.wasm"
for p in map; do
    RUSTFLAGS="$flags" cargo +nightly build $std --manifest-path "$here/Cargo.toml" -p "ferros-payload-$p" --target wasm32-unknown-unknown --release --target-dir "$here/target/web"
    cp "$here/target/web/wasm32-unknown-unknown/release/$p.wasm" "$out/$p.wasm"
done
cp "$here/tools/web-kernel/host/"* "$out/"
ls -l "$out"
