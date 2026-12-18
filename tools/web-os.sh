#!/bin/bash
# ferros's own programs built for a browser: the page's kernel (tools/web-kernel) and the payloads it runs, each a WebAssembly module, beside the kernel's two scripts.
# The payloads are the device's, built from the same sources for wasm32 (docs/TOKA.md "Intrinsics"); nothing here is a second copy of them.
# One memory holds them all, shared, as a device's RAM does: each module is linked at its own place in it (the map below), so a region two processes hold is the same bytes to both.
# Nightly, since a module over shared memory needs the standard library built with atomics (-Z build-std), and the kernel sleeps on the memory's words (the wait and notify instructions).
# Into target/web/os for now, with the page that tries it (host/test.html): it is not the site's until it shows the deck.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
# The script's own argument, kept before the map's lines take the positions.
want="$1"
out="$here/target/web/os"
# The memory's map, in MiB: a 32-bit memory's 4096, and who lies where. A program's place starts with its first stack (1 MiB), then its image, then what its arc grows into, up to the place's end.
# The places are the address space's partition, which a link needs fixed; a program that outgrows its place is refused more, said on the console.
# Kept as low as it goes: a browser on a small device refuses a memory it has no addresses for, and the map's end is the whole of what the page asks.
kernel=(16 64)
regions=(64 1024)
declare -A place=([display]="1024 1280" [map]="1280 1408" [touch]="1408 1424" [wintest]="1424 1488")
pages=$((1488 * 16))
# Shared memory, imported, so every module is over the one memory; the stack pointer and the table exported, so a thread starts on its own stack at its own entry.
flags="-C target-feature=+atomics,+bulk-memory,+mutable-globals -C link-arg=--shared-memory -C link-arg=--import-memory -C link-arg=--max-memory=4294967296 -C link-arg=--export=__stack_pointer -C link-arg=--export-table"
std="-Z build-std=core,alloc,compiler_builtins"
mkdir -p "$out/kernels"
# Where a payload's build writes its GPU kernels' shaders, each under its recording's key (payloads/display build.rs `loaded`): the page's GPU service reads them from there.
export FERROS_WEB_KERNELS="$out/kernels"
RUSTFLAGS="$flags" cargo +nightly rustc $std --manifest-path "$here/tools/web-kernel/Cargo.toml" --target wasm32-unknown-unknown --release -- -C link-arg=--global-base=$((kernel[0] << 20)) -C link-arg=--export=__wasm_init_tls -C link-arg=--export=__tls_size -C link-arg=--export=__tls_align
cp "$here/tools/web-kernel/target/wasm32-unknown-unknown/release/ferros_web_kernel.wasm" "$out/kernel.wasm"
{
    echo "// The memory's map (tools/web-os.sh writes this file): addresses in bytes."
    echo "export const plan = {"
    echo "    pages: $pages,"
    echo "    kernel: { image: $((kernel[0] << 20)), end: $((kernel[1] << 20)) },"
    echo "    regions: { base: $((regions[0] << 20)), end: $((regions[1] << 20)) },"
    echo "    place: {"
    for p in "${!place[@]}"; do
        set -- ${place[$p]}
        echo "        $p: { image: $((($1 + 1) << 20)), end: $(($2 << 20)) },"
    done
    echo "    },"
    echo "};"
} > "$out/plan.js"
# The display and the map are production builds (FERROS_PRODUCTION, docs/FLASHER.md "Production images"): no orange outside the glass's edge, no development pages or ops.
# The touch server is not: the page's pointers reach it thru its injection op, which a production build does not have, there being no touch controller behind its port to play instead; the window test is a development program.
declare -A production=([display]=1 [map]=1)
for p in "${!place[@]}"; do
    set -- ${place[$p]}
    if [ -n "${production[$p]}" ]; then export FERROS_PRODUCTION=1; else unset FERROS_PRODUCTION; fi
    RUSTFLAGS="$flags" cargo +nightly rustc $std --manifest-path "$here/Cargo.toml" -p "ferros-payload-$p" --bin "$p" --target wasm32-unknown-unknown --release --target-dir "$here/target/web" -- -C link-arg=--global-base=$((($1 + 1) << 20))
    cp "$here/target/web/wasm32-unknown-unknown/release/$p.wasm" "$out/$p.wasm"
done
cp "$here/tools/web-kernel/host/"* "$out/"
# `--site`: the same files into the site's source, the page as its index, for a deploy of web/ (web/README.md); built, not kept (.gitignore).
# Under /alumina/os, with the two headers a shared memory needs (web/_headers).
if [ "$want" = "--site" ]; then
    site="$here/web/alumina/os"
    rm -rf "$site"
    mkdir -p "$site"
    cp -r "$out/"* "$site/"
    mv "$site/test.html" "$site/index.html"
fi
ls -l "$out"
