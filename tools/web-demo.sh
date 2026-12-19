#!/bin/bash
# ferros's demo build (owner, 2026-12-18: "Production, development and demo"): the kernel itself for a browser page (kernel/src/demo.rs) and the programs it runs there, into target/web/demo beside the page's scripts (tools/web-kernel/host/os*.js, os.html).
# The kernel is kernel/src built for wasm32 over the page's stand-ins (kernel/src/page/, machine/page.rs). Each program is its payload built for wasm32 as a position independent module, so the kernel puts it wherever its arc is; tools/page-image puts the image header before it, and the bridge signs the capsule as it does a device's.
# One memory holds everything, shared between the workers that are its cores and threads: so the standard library is built with atomics (-Z build-std, nightly).
# The capsules are signed with the demo key (keys/ferros-demo.key.vsf, or FERROS_DEMO_KEY): a development build's gate runs any signer, and the ferros key signs nothing here.
# The page has to be served cross-origin isolated (the two headers shared memory needs); nothing here serves or publishes it.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here"
out="$here/target/web/demo"
key="${FERROS_DEMO_KEY:-/mnt/Harbor/Code/keys/ferros-demo.key.vsf}"
std="-Z build-std=core,alloc,compiler_builtins"
shared="-C target-feature=+atomics,+bulk-memory,+mutable-globals -C link-arg=--shared-memory -C link-arg=--import-memory -C link-arg=--max-memory=4294967296"
# The kernel, linked at 16 MiB (kernel/src/page/cachemap.rs has the memory's map); its stack pointer exported, since each worker stands on its own block of kernel stack.
RUSTFLAGS="$shared -C link-arg=--export=__stack_pointer -C link-arg=--export=__heap_base" cargo +nightly rustc $std -p ferros_kernel --bin ferros_demo --no-default-features --features demo --target wasm32-unknown-unknown --release --target-dir "$here/target/demo" -- -C link-arg=--global-base=$((16 << 20)) -C link-arg=--no-entry
cargo build -q --release --manifest-path "$here/tools/page-image/Cargo.toml"
cargo build -q -p ferros-bridge
mkdir -p "$out/programs" "$here/target/web-demo/images"
cp "$here/target/demo/wasm32-unknown-unknown/release/ferros_demo.wasm" "$out/"
# The programs, each with its heap ceiling's log2: a page's memory is 32 bits wide and every program's window lies in one GiB of it, so "what the device holds" is cut to this (tools/page-image).
declare -A heap=([init]=24 [display]=27 [touch]=24 [map]=25 [wallgen]=28 [kists]=25)
order="init display touch map wallgen kists"
# The display is a production build (FERROS_PRODUCTION, docs/FLASHER.md "Production images"): no orange outside the glass's edge, no development pages or ops.
# The touch server is not: the page's pointers reach it thru its injection op, which a production build does not have, there being no touch controller behind its port to play instead.
declare -A production=([display]=1)
# Where a payload's build writes its GPU kernels' shaders, each under its recording's key (payloads/display build.rs `loaded`): the page's GPU service reads them from there.
mkdir -p "$out/kernels"
export FERROS_WEB_KERNELS="$out/kernels"
pie="$shared -C relocation-model=pic -C link-arg=--experimental-pic -C link-arg=-pie -C link-arg=--unresolved-symbols=import-dynamic"
for p in $order; do
    if [ -n "${production[$p]}" ]; then export FERROS_PRODUCTION=1; else unset FERROS_PRODUCTION; fi
    RUSTFLAGS="$pie" cargo +nightly rustc $std -p "ferros-payload-$p" --bin "$p" --target wasm32-unknown-unknown --release --target-dir "$here/target/web-demo"
    "$here/tools/page-image/target/release/page-image" "$here/target/web-demo/wasm32-unknown-unknown/release/$p.wasm" "$here/target/web-demo/images/$p.bin" "${heap[$p]}"
    FERROS_DEV_KEY="$key" "$here/target/debug/ferros-bridge" capsule "$here/target/web-demo/images/$p.bin" "$out/programs/$p.vsf"
done
# The page's own two programs (tools/web-kernel/gpu, tools/web-kernel/pointer), each stored under the name the kernel starts it by: the GPU service, between the kernel's `gpu` endpoint and the page's own GPU, and the pointers, from the page's fingers and mouse to the touch server.
for p in gpu pointer; do
    RUSTFLAGS="$pie" cargo +nightly rustc $std --manifest-path "$here/tools/web-kernel/$p/Cargo.toml" --bin "$p" --target wasm32-unknown-unknown --release --target-dir "$here/target/web-demo"
    "$here/tools/page-image/target/release/page-image" "$here/target/web-demo/wasm32-unknown-unknown/release/$p.wasm" "$here/target/web-demo/images/$p.bin"
    FERROS_DEV_KEY="$key" "$here/target/debug/ferros-bridge" capsule "$here/target/web-demo/images/$p.bin" "$out/programs/$p.vsf"
done
order="$order gpu pointer"
{
    echo "// The programs this page carries (tools/web-demo.sh writes this file)."
    echo "export const programs = ["
    for p in $order; do echo "    \"$p\","; done
    echo "];"
} > "$out/programs.js"
cp "$here"/tools/web-kernel/host/os*.js "$here/tools/web-kernel/host/diff.js" "$here/tools/web-kernel/host/os.html" "$out/"
ls -l "$out" "$out/programs"
