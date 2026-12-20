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
# The programs, each with its window's log2, every address it has: a page's memory is 32 bits wide and every program's window is a power of two of the 1.25 GiB they share, so "what the device holds" is cut to this (tools/page-image).
declare -A window=([init]=24 [display]=28 [touch]=24 [ahau]=27 [map]=25 [wallgen]=28 [kists]=25 [vault]=25 [fgtw]=25)
order="init display touch ahau map wallgen kists vault fgtw"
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
    "$here/tools/page-image/target/release/page-image" "$here/target/web-demo/wasm32-unknown-unknown/release/$p.wasm" "$here/target/web-demo/images/$p.bin" "${window[$p]}"
    FERROS_DEV_KEY="$key" "$here/target/debug/ferros-bridge" capsule "$here/target/web-demo/images/$p.bin" "$out/programs/$p.vsf"
done
# The page's own two programs (tools/web-kernel/gpu, tools/web-kernel/pointer), each stored under the name the kernel starts it by: the GPU service, between the kernel's `gpu` endpoint and the page's own GPU, and the pointers, from the page's fingers and mouse to the touch server.
for p in gpu pointer; do
    RUSTFLAGS="$pie" cargo +nightly rustc $std --manifest-path "$here/tools/web-kernel/$p/Cargo.toml" --bin "$p" --target wasm32-unknown-unknown --release --target-dir "$here/target/web-demo"
    "$here/tools/page-image/target/release/page-image" "$here/target/web-demo/wasm32-unknown-unknown/release/$p.wasm" "$here/target/web-demo/images/$p.bin"
    FERROS_DEV_KEY="$key" "$here/target/debug/ferros-bridge" capsule "$here/target/web-demo/images/$p.bin" "$out/programs/$p.vsf"
done
order="$order gpu pointer"
# ferros's own pucks as kists (tools/pucks-kist.sh makes a device's, masked and signed by the project key): here native, as a development build's stower takes them, signed with the demo key, each with its identity across versions (that script's options) and its icon. The kernel carries each into the vault process and offers it to the stower (kernel/src/service.rs `demo_kists`).
cargo build -q --release --manifest-path "$here/std/icondec/Cargo.toml"
pucks=(
    "Tide|puck_tide|7b261f33bc9346c951bdf8e82562629e0a213becee2e0a40fca416690a14fbb3|gps|the tide at the station nearest you"
    "Sun|puck_sun|8f495fd0e63cc61f67fc28a178ce6003d2ca223ac736546d1b70be2956c15b94|gps|sunrise and sunset where you are"
    "Moon|puck_moon|b43570d83571f88f8c64e5195453f3c6b8dca61aac4c8bcb717e46115ced459b|gps|moonrise and moonset where you are"
    "Compass|puck_compass|82b4ac98cf81bc82246b00ebb7198f48afce4555b71c878bb7ed71828b05da74|gps|true north where you are"
    "GPS|puck_gps|a90c8ba8a5bb470f6c9f08495f31d0faf88f63a9ab997d83fbfad020576d8b5b|gps|the satellites and how well they place you, while you look"
    "Weather|puck_weather|889a46078ac08d6a7905ee1bbf41866c1ed248cb5b769cf77e4aa718c86ded8c|gps|the weather where you are, to 10 km|udp|to ask fgtw.org for the forecast"
    "Thermometer|puck_thermo|9103301d7ac9e379a867c3cf413e5a3ed016848712a6fb30993632b6b0518278"
    "Battery|puck_battery|bc974417c04be4f3ee7a8ca423a2492529cea089c2860ad2d4de7be4fbecfa9e"
    "Timer|puck_timer|8332ee5dc9f6cd5c529e4d73d3f10bc5770a49cd5b6b9969a2aebc5543fc0f65"
    "Depth|puck_depth|43b4900c2a3df4159958a84925c4bdb03b26480904408671a0abd7f35e60dee3|camera|the distances its laser ranger measures, while you look"
    "Calendar|puck_calendar|dc0b6618960a1828c6161e37e25242eaa610cefda02770f82467f897b6e8c318"
)
for p in "${pucks[@]}"; do
    IFS='|' read -r name bin option rest <<< "$p"
    RUSTFLAGS="$pie" cargo +nightly rustc $std -p ferros-payload-pucks --bin "$bin" --target wasm32-unknown-unknown --release --target-dir "$here/target/web-demo"
    # A puck's window is 32 MiB: the scratch its largest square is drawn in (1448 a side on a page, 16 MiB) and its image.
    "$here/tools/page-image/target/release/page-image" "$here/target/web-demo/wasm32-unknown-unknown/release/$bin.wasm" "$here/target/web-demo/images/$bin.bin" 25
    wants=(--want puck "its circle on the deck")
    IFS='|' read -r -a extra <<< "$rest"
    for ((i = 0; i < ${#extra[@]}; i += 2)); do
        wants+=(--want "${extra[i]}" "${extra[i+1]}")
    done
    icon="$here/assets/pucks/$(echo "$name" | tr '[:upper:]' '[:lower:]').vsf"
    icon_arg=()
    if [ -f "$icon" ]; then icon_arg=(--icon "$icon"); fi
    FERROS_DEV_KEY="$key" "$here/target/debug/ferros-bridge" capsule "$here/target/web-demo/images/$bin.bin" "$out/programs/$bin.vsf" --kist "$name" --option "$option" --version 0 "${wants[@]}" "${icon_arg[@]}"
    order="$order $bin"
    # Its icon as the device's decoder would hand it to the stower, decoded here by the same program built for this machine (docs/KISTS.md "The host's seed"): a page has no icon decoder, a std process, so its kernel stores this in `kists.` before the kist is offered.
    if [ -f "$icon" ]; then
        "$here/std/icondec/target/release/icondec" "$out/programs/$bin.vsf" "$out/programs/${bin}_icon.vsf"
        order="$order ${bin}_icon"
    fi
done
{
    echo "// The programs this page carries (tools/web-demo.sh writes this file)."
    echo "export const programs = ["
    for p in $order; do echo "    \"$p\","; done
    echo "];"
    # What the page fetches before any power on, in bytes, for its loading circle: the kernel and every capsule.
    echo "export const bytes = $(cat "$out/ferros_demo.wasm" "$out"/programs/*.vsf | wc -c);"
} > "$out/programs.js"
# The device's body round the glass (tools/web-kernel/body): a module the page calls itself, with its own memory, so built plainly.
cargo build -q --release --target wasm32-unknown-unknown --manifest-path "$here/tools/web-kernel/body/Cargo.toml"
cp "$here/tools/web-kernel/body/target/wasm32-unknown-unknown/release/page_body.wasm" "$out/body.wasm"
cp "$here"/tools/web-kernel/host/os*.js "$here/tools/web-kernel/host/diff.js" "$here/tools/web-kernel/host/os.html" "$out/"
ls -l "$out" "$out/programs"
# The site's page, ferros.org/alumina/ (web/alumina/index.html, kept): everything built here beside it, less the test page, in place of what was there. None of it is kept (.gitignore), so a deploy of web/ runs this first.
# It all goes in one folder named by what is in it, and `build` beside the page says the name: the site hands a .js file out with a four hour lifetime in a browser whatever its headers ask, so a script's address has to change when the script does, or a visitor's browser runs the new page over the scripts it kept.
site="$here/web/alumina"
find "$site" -mindepth 1 -maxdepth 1 ! -name index.html ! -name preview.jpeg -exec rm -rf {} +
stamp=$(cd "$out" && find . -type f ! -name os.html -print0 | sort -z | xargs -0 cat | sha256sum | cut -c1-16)
mkdir "$site/$stamp"
cp -r "$out/programs" "$out/kernels" "$site/$stamp/"
cp "$out/ferros_demo.wasm" "$out/body.wasm" "$out/programs.js" "$out"/os*.js "$out/diff.js" "$site/$stamp/"
printf '%s' "$stamp" > "$site/build"
