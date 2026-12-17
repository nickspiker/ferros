#!/bin/bash
# The ferros.org demo built for a browser: tools/web-deck (the pucks' own faces on a deck, composed on WebGPU) as WebAssembly, and the glue wasm-bindgen writes for it, into web/alumina beside the demo's page.
# The two files it writes (ferros_web_deck.js, ferros_web_deck_bg.wasm) are built, not kept: .gitignore names them, and a deploy of web/ runs this first.
# The page is ferros.org/alumina and nothing on the site says so (owner, 2026-12-16: "make sure there's no entries in robots.txt or anything else that might give away the hidden demo page"): no link on the front page, no line in robots.txt, no word in web/README.md, which the site serves like any other file.
# It asks crawlers not to index it in its own head, which names no path; this repository is public and does name it.
# wasm-bindgen's command must be the version the crate's lock names; it is looked for in target/tools (cargo install --root target/tools --version <that> wasm-bindgen-cli), then on the path.
# Pass extra cargo arguments after the script name.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
pkg="$here/tools/web-deck"
out="$here/web/alumina"
want=$(grep -A1 '^name = "wasm-bindgen"$' "$pkg/Cargo.lock" | sed -n 's/^version = "\(.*\)"$/\1/p')
bindgen="$here/target/tools/bin/wasm-bindgen"
[ -x "$bindgen" ] || bindgen=$(command -v wasm-bindgen)
have=$("$bindgen" --version | cut -d' ' -f2)
if [ "$have" != "$want" ]; then
    echo "wasm-bindgen is $have and the crate's lock names $want: cargo install --root $here/target/tools --version $want wasm-bindgen-cli" >&2
    exit 1
fi
cargo build --manifest-path "$pkg/Cargo.toml" --target wasm32-unknown-unknown --release "$@"
"$bindgen" --target web --no-typescript --out-dir "$out" "$pkg/target/wasm32-unknown-unknown/release/ferros_web_deck.wasm"
ls -l "$out"
