#!/usr/bin/env bash
# Stage a ferros-flash release (docs/FLASHER.md "Distribution"): the executables (the CLI and the GUI, tools/flash-gui, for Windows x86_64, Linux x86_64 and macOS arm64), the board manifests, the mark (logo.vsf, role `logo`: the GUI draws it from the release) and the boot images, each under its BLAKE3, a release document signed with the ferros key naming them all, and the two one-line installers with the executables' SHA-256 written in.
# macOS is cross-built with osxcross (/mnt/Harbor/Code/osxcross, as Photon's deploy.sh does); the binaries are unsigned and unnotarized, so Gatekeeper warns, and install.sh clears the quarantine flag it can.
# The host (owner, 2026-11-24: "R2"): the R2 bucket `ferros`, served at https://get.ferros.org (its custom domain), as Photon's bucket is at brobdingnagian.holdmyoscilloscope.com. FERROS_FLASH_BASE is the URL the installers and the tool fetch from (default that one); `--upload` puts the staged folder in the bucket (FERROS_FLASH_BUCKET, default `ferros`) with wrangler, under the R2 token in keys/cloudflare-r2-token.
# Files named by their BLAKE3 never change, so they are cached for good; the installers and the fixed-name executables change with every publish, so they go up with `no-cache` (an edge holding an old executable beside a new installer would fail every install's hash check).
# Boot images: FERROS_FLASH_BOOT_<BOARD>=<whole signed boot partition image> adds one; the owner's rule (2026-11-24) is that only production builds are hosted, with every Android path compiled out, so the channel is `production` only when every image given is one, else `development`.
# FERROS_FLASH_COMMIT names the commit when building outside a checkout (a scratch export).
# Each boot image's own commit goes into the release as its artefact's `built` (the window's "up to date" compares the device's running commit with it, never with the release's commit, which is the tools'; the owner's run, 2026-12-06: a release at f06ae541 offered its own 10ecf136 image to a device running it): FERROS_FLASH_BOOT_<BOARD>_COMMIT when it is named, else the image's directory, keys/<board>/images/production-<commit>/, read for it; either resolved to the full 40 hex digits with git (a full commit taken as it is outside a checkout).
# `release make` checks the image carries that commit's stamp and stops when it does not.
# The installer's files (docs/FLASHER.md "The installer"): each board's base (the Google build ferros is validated against: Google's URL, the SHA-256 Google's page lists, the size, checked here against what Google serves); the ferros AVB key's public blob for avb_custom_key, made from keys/avb.vsf by path (FERROS_AVB_KEY), never copied; FERROS_FLASH_VBMETA_<BOARD>=<vbmeta signed with the ferros key for the base build> (tools/mkimg avb-sign) when one is made; FERROS_FLASH_CAPSULES_<BOARD>=<a directory of system process images, <name>.bin (tools/production-capsules.sh)>, each signed here into a capsule with the ferros key by path (the key FERROS_KEY names, the release's own; owner, 2026-12-04: a production kernel runs native code only when the ferros key signed it), and any <name>.capsule.vsf made already (a masked build, sealed thru the door) taken as it is; each stored under its name by the installer, `init` last. `release make` refuses any capsule a production kernel would refuse.
# Board values (docs/FLASHER.md "Board values"): each board's directory of them, /mnt/Harbor/Code/keys/<board>/board-values/ unless FERROS_FLASH_VALUES_<BOARD> names another, one file a value, the file's name its full vault name (`cam.tof.fw`); outside the repository, and read only here. `release make --values` hashes each, stages it under its BLAKE3 and names it in the signed release; a directory that is absent or empty gives that board none, which is said below, and anything in it that is not a value stops the publish.
# Usage: [FERROS_FLASH_ORDINAL=n] [FERROS_FLASH_CHANNEL=development] [FERROS_FLASH_BOOT_AKITA=img [FERROS_FLASH_BOOT_AKITA_COMMIT=commit]] [FERROS_FLASH_VBMETA_AKITA=img] [FERROS_FLASH_CAPSULES_AKITA=dir] tools/flash/publish.sh [--upload]
set -euo pipefail
cd "$(dirname "$0")/../.."
BASE=${FERROS_FLASH_BASE:-https://get.ferros.org}
BUCKET=${FERROS_FLASH_BUCKET:-ferros}
UPLOAD=0
for a in "$@"; do case $a in --upload) UPLOAD=1 ;; *) echo "unknown argument $a"; exit 2 ;; esac; done
CHANNEL=${FERROS_FLASH_CHANNEL:-development}
KEY=${FERROS_KEY:-/mnt/Harbor/Code/keys/ferros.key.vsf}
OUT=${OUT:-target/flash-publish}
T=${CARGO_TARGET_DIR:-target}
rm -rf "$OUT" && mkdir -p "$OUT"

# Google's USB driver package (tools/flash/src/driver.rs) must still be the file the tool pins: the tool fetches it from Google, never from us, so a changed file at Google's URL stops the publish here rather than every Windows install later.
DRV_URL=$(sed -n 's/^pub const URL: &str = "\(.*\)";/\1/p' tools/flash/src/driver.rs)
DRV_SHA=$(sed -n 's/^pub const SHA256: &str = "\(.*\)";/\1/p' tools/flash/src/driver.rs)
[ "$(curl -sSfL "$DRV_URL" | sha256sum | cut -c1-64)" = "$DRV_SHA" ] || { echo "Google's USB driver at $DRV_URL is no longer the pinned file (driver.rs): check Google's repository manifest (addon2-*.xml) and pin the new one"; exit 1; }
# The macOS cross environment (Photon's scripts/release/deploy.sh recipe): osxcross's clang wrapper as the compiler and linker, the SDK named outright since there is no xcrun here.
OSX=/mnt/Harbor/Code/osxcross/target
MACOS_SDK="$(ls -d $OSX/SDK/MacOSX*.sdk | sort -V | tail -1)"
[ -d "$MACOS_SDK" ] || { echo "no macOS SDK under $OSX/SDK"; exit 1; }
mac() {
    SDKROOT="$MACOS_SDK" CC_aarch64_apple_darwin=$OSX/bin/aarch64-apple-darwin-clang-wrapper CXX_aarch64_apple_darwin=$OSX/bin/aarch64-apple-darwin-clang-wrapper \
        CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER=$OSX/bin/aarch64-apple-darwin-clang-wrapper OSXCROSS_TRIPLE=aarch64-apple-darwin "$@"
}
cargo build -q --release -p ferros-flash --target x86_64-pc-windows-gnu
cargo build -q --release -p ferros-flash --target x86_64-unknown-linux-gnu
mac cargo build -q --release -p ferros-flash --target aarch64-apple-darwin
cargo build -q -p ferros-flash --features publish
# The system capsules' signer (FERROS_FLASH_CAPSULES_<BOARD>).
cargo build -q -p ferros-bridge
# The GUI is its own crate (fluor's host build stays out of the workspace lock), built into the same target directory: named outright, since a crate with its own [workspace] otherwise builds into its own target/ (2026-11-28: the publish copied from the workspace's and found nothing).
GUI=tools/flash-gui/Cargo.toml
cargo build -q --release --manifest-path $GUI --target-dir "$T" --target x86_64-pc-windows-gnu
cargo build -q --release --manifest-path $GUI --target-dir "$T" --target x86_64-unknown-linux-gnu
mac cargo build -q --release --manifest-path $GUI --target-dir "$T" --target aarch64-apple-darwin
FF=$T/debug/ferros-flash
cp "$T/x86_64-pc-windows-gnu/release/ferros-flash.exe" "$OUT/ferros-flash-windows-x86_64.exe"
cp "$T/x86_64-unknown-linux-gnu/release/ferros-flash" "$OUT/ferros-flash-linux-x86_64"
cp "$T/aarch64-apple-darwin/release/ferros-flash" "$OUT/ferros-flash-macos-arm64"
cp "$T/x86_64-pc-windows-gnu/release/ferros-flash-gui.exe" "$OUT/ferros-flash-gui-windows-x86_64.exe"
cp "$T/x86_64-unknown-linux-gnu/release/ferros-flash-gui" "$OUT/ferros-flash-gui-linux-x86_64"
cp "$T/aarch64-apple-darwin/release/ferros-flash-gui" "$OUT/ferros-flash-gui-macos-arm64"
$FF board akita "$OUT/akita.board.vsf"
$FF board husky "$OUT/husky.board.vsf"

FILES=(--file tool - windows-x86_64 ferros-flash.exe "$OUT/ferros-flash-windows-x86_64.exe"
       --file tool - linux-x86_64 ferros-flash "$OUT/ferros-flash-linux-x86_64"
       --file tool - macos-arm64 ferros-flash "$OUT/ferros-flash-macos-arm64"
       --file tool - windows-x86_64 ferros-flash-gui.exe "$OUT/ferros-flash-gui-windows-x86_64.exe"
       --file tool - linux-x86_64 ferros-flash-gui "$OUT/ferros-flash-gui-linux-x86_64"
       --file tool - macos-arm64 ferros-flash-gui "$OUT/ferros-flash-gui-macos-arm64"
       --file board akita - akita "$OUT/akita.board.vsf"
       --file board husky - husky "$OUT/husky.board.vsf"
       --file logo - - logo assets/logo.vsf)
for b in akita husky; do
    v=FERROS_FLASH_BOOT_${b^^}
    if [ -n "${!v:-}" ]; then
        FILES+=(--file boot "$b" - boot "${!v}")
        cv=FERROS_FLASH_BOOT_${b^^}_COMMIT
        built=${!cv:-}
        how="named by $cv"
        if [ -z "$built" ]; then
            dir=$(basename "$(dirname "$(readlink -f "${!v}")")")
            case $dir in
                production-*) built=${dir#production-}; how="read from its directory $dir" ;;
                *) echo "the $b boot image ${!v} is not in a production-<commit> directory: name the commit it was built at with $cv"; exit 1 ;;
            esac
        fi
        full=$(git rev-parse --verify -q "$built^{commit}" 2>/dev/null || true)
        if [ -z "$full" ]; then
            [[ $built =~ ^[0-9a-fA-F]{40}$ ]] || { echo "the $b boot image's commit $built ($how) is not a commit of this checkout: name the full 40 hex digits with $cv"; exit 1; }
            full=${built,,}
        fi
        FILES+=(--built "$b" "$full")
        echo "== $b: boot image built at $full ($how)"
    fi
    v=FERROS_FLASH_VBMETA_${b^^}
    [ -n "${!v:-}" ] && FILES+=(--file vbmeta "$b" - vbmeta "${!v}")
    v=FERROS_FLASH_CAPSULES_${b^^}
    if [ -n "${!v:-}" ]; then
        # The system capsules signed here with the ferros key by path (ferros-bridge `capsule`, the one builder of a system capsule: one Ed25519 signature over the whole file, the key in its header).
        C=$OUT/capsules-$b
        mkdir -p "$C"
        for c in "${!v}"/*.bin; do
            [ -e "$c" ] || continue
            FERROS_DEV_KEY="$KEY" "$T/debug/ferros-bridge" capsule "$c" "$C/$(basename "$c" .bin).capsule.vsf" >/dev/null
        done
        for c in "${!v}"/*.capsule.vsf; do
            [ -e "$c" ] && cp "$c" "$C/"
        done
        for c in "$C"/*.capsule.vsf; do
            [ -e "$c" ] || { echo "FERROS_FLASH_CAPSULES_${b^^}=${!v} holds no <name>.bin or <name>.capsule.vsf"; exit 1; }
            FILES+=(--file capsule "$b" - "$(basename "$c" .capsule.vsf)" "$c")
        done
        echo "== $b: $(ls "$C" | wc -l) capsules, the system's signed with the ferros key"
    fi
    v=FERROS_FLASH_VALUES_${b^^}
    VALUES=${!v:-/mnt/Harbor/Code/keys/$b/board-values}
    FILES+=(--values "$b" "$VALUES")
    if [ -d "$VALUES" ] && [ -n "$(ls -A "$VALUES")" ]; then
        echo "== $b: board values from $VALUES: $(ls -A "$VALUES" | tr '\n' ' ')"
    else
        echo "== $b: no board values ($VALUES is absent or empty): this release carries none for $b, so a driver that reads them from the vault finds none on a production device"
    fi
done
# The kernel's own values, the same for every board (ferros_kist::system `VALUE_NAMES`; owner, 2026-12-17: no device comes up from an install without them): the time zones, made here from this computer's tz database (tools/tzvsf) and named `zones`, the vault name the kernel reads.
mkdir -p "$OUT/values-every-board"
cargo run -q --manifest-path tools/tzvsf/Cargo.toml --target-dir "$T" -- "$OUT/values-every-board/zones"
FILES+=(--values - "$OUT/values-every-board")
echo "== every board: the time zones, $(stat -c %s "$OUT/values-every-board/zones") bytes"
# The ferros AVB key's public blob (avb_custom_key), from the owner's key by path; the key itself never leaves keys/.
AVB_KEY=${FERROS_AVB_KEY:-/mnt/Harbor/Code/keys/avb.vsf}
if [ -r "$AVB_KEY" ]; then
    cargo run -q -p ferros-mkimg -- avb-pubkey --key "$AVB_KEY" -o "$OUT/avb_custom_key.bin"
    FILES+=(--file avbkey - - avb_custom_key "$OUT/avb_custom_key.bin")
fi
# Each board's base, as Google publishes it (developers.google.com/android/images): board, build, URL, SHA-256, size. akita's is the build the bench validated (BOARDS.md, tools/akita-aoc.sh: cp2a.260805.005).
# husky's is not here: Google's images page lists nothing without its script, so its line is the owner's file below. The release carries only the bases known, and the installer stops on a board with none ("no base for this board in this release", install.rs `base_of`) before anything is written.
BASES=("akita cp2a.260805.005 https://dl.google.com/dl/android/aosp/akita-cp2a.260805.005-factory-b143bf41.zip b143bf4128968df345dfb8ae51d09598084249606ae222a7bfd7c2c54f8c1a0c 3960523466")
# husky's, when the owner names it by hand: /mnt/Harbor/Android/husky/images/husky-base.txt, one line "url sha256 size build" (Google's factory zip for the Pro's validated build).
# Read once, before the board loop: inside it the line was added once a board and the 2026-12-05 release would have named husky's base twice.
HUSKY_BASE=/mnt/Harbor/Android/husky/images/husky-base.txt
if [ -r "$HUSKY_BASE" ]; then
    read -r url sha size build < "$HUSKY_BASE"
    BASES+=("husky ${build,,} $url $sha $size")
fi
for b in akita husky; do
    known=
    for base in "${BASES[@]}"; do
        read -r board build url sha size <<< "$base"
        [ "$board" = "$b" ] || continue
        known=$build
        served=$(curl -sSIL "$url" | tr -d '\r' | awk 'tolower($1) == "content-length:" {n = $2} END {print n}')
        [ "$served" = "$size" ] || { echo "Google serves $url at $served bytes, not $size: check developers.google.com/android/images and pin the base again"; exit 1; }
        FILES+=(--base "$board" "$build" "$url" "$sha" "$size")
    done
    if [ -n "$known" ]; then
        echo "== $b: base $known (Google's size checked)"
    else
        echo "== $b: no base known; the release carries none, and the installer stops on a $b with \"no base for this board in this release\""
    fi
done
# The release's number (the owner, 2026-12-06: "a number, no release names"), counted from zero, in the release section's `ordinal`: FERROS_FLASH_ORDINAL when it is named, else one past the release published at $BASE (`release next-ordinal`); a host that cannot be reached, or a published release with no number (2026-12-05's, from before the field), needs it named.
if [ -n "${FERROS_FLASH_ORDINAL:-}" ]; then
    ORDINAL=$FERROS_FLASH_ORDINAL
    echo "== ordinal $ORDINAL, named by FERROS_FLASH_ORDINAL"
else
    ORDINAL=$($FF release next-ordinal "$BASE") || { echo "name this release's number: FERROS_FLASH_ORDINAL=<n>"; exit 1; }
    echo "== ordinal $ORDINAL, one past the release published at $BASE"
fi
$FF release make --channel "$CHANNEL" --commit "${FERROS_FLASH_COMMIT:-$(git rev-parse HEAD)}" --ordinal "$ORDINAL" --key "$KEY" --out "$OUT/release.vsf" "${FILES[@]}"
$FF release verify "$OUT/release.vsf"

sha() { sha256sum "$1" | cut -c1-64; }
W=$(sha "$OUT/ferros-flash-windows-x86_64.exe" | tr a-f A-F)
WG=$(sha "$OUT/ferros-flash-gui-windows-x86_64.exe" | tr a-f A-F)
sed -e "s|__BASE__|$BASE|g" -e "s|__SHA256_WINDOWS_X86_64__|$W|" -e "s|__SHA256_GUI_WINDOWS_X86_64__|$WG|" tools/flash/install/install.ps1 > "$OUT/install.ps1"
sed -e "s|__BASE__|$BASE|g" -e "s|__SHA256_LINUX_X86_64__|$(sha "$OUT/ferros-flash-linux-x86_64")|" -e "s|__SHA256_MACOS_ARM64__|$(sha "$OUT/ferros-flash-macos-arm64")|" \
    -e "s|__SHA256_GUI_LINUX_X86_64__|$(sha "$OUT/ferros-flash-gui-linux-x86_64")|" -e "s|__SHA256_GUI_MACOS_ARM64__|$(sha "$OUT/ferros-flash-gui-macos-arm64")|" tools/flash/install/install.sh > "$OUT/install.sh"

echo "== staged in $OUT ($CHANNEL)"
echo "   Windows, in PowerShell (run as a file, never thru iex: docs/FLASHER.md \"The first Windows test\"):"
echo "     irm $BASE/install.ps1 -OutFile \$env:TEMP\\ferros-install.ps1"
echo "     powershell -ExecutionPolicy Bypass -File \$env:TEMP\\ferros-install.ps1"
echo "   Linux and macOS:   curl -sSfL $BASE/install.sh | sh"
if [ $UPLOAD = 0 ]; then
    echo "   not uploaded (--upload puts it in the R2 bucket $BUCKET)"
    exit 0
fi
export WRANGLER_SEND_METRICS=false
if [ -z "${CLOUDFLARE_API_TOKEN:-}" ] && [ -r /mnt/Harbor/Code/keys/cloudflare-r2-token ]; then
    CLOUDFLARE_API_TOKEN=$(tr -d ' \n' < /mnt/Harbor/Code/keys/cloudflare-r2-token)
    export CLOUDFLARE_API_TOKEN
    export CLOUDFLARE_ACCOUNT_ID=${CLOUDFLARE_ACCOUNT_ID:-6be7ec6dc3bb3f60fabb62ff944cc2c2}
fi
put() {
    local name=$1 file=$2 ctype=$3 cache=$4 attempt
    for attempt in 0 1 2; do
        wrangler r2 object put "$BUCKET/$name" --file "$file" --content-type "$ctype" --cache-control "$cache" --remote >/dev/null && return 0
        echo "   upload of $name failed (attempt $attempt), again"
    done
    echo "   upload of $name failed three times: stopped"
    exit 1
}
# The hash-named files first, the release next, the installers last: an installer never names an executable that is not yet there.
for f in "$OUT"/*; do
    n=$(basename "$f")
    case $n in
        [0-9a-f][0-9a-f][0-9a-f][0-9a-f]*) [ ${#n} = 64 ] && put "$n" "$f" application/octet-stream "public, max-age=31536000, immutable" ;;
    esac
done
for n in ferros-flash-windows-x86_64.exe ferros-flash-linux-x86_64 ferros-flash-macos-arm64 ferros-flash-gui-windows-x86_64.exe ferros-flash-gui-linux-x86_64 ferros-flash-gui-macos-arm64; do
    put "$n" "$OUT/$n" application/octet-stream no-cache
done
put release.vsf "$OUT/release.vsf" application/octet-stream no-cache
# The installers as Photon's are served (text/plain, no charset). The Windows one is run as a file, never thru Invoke-Expression (docs/FLASHER.md "The first Windows test": two failures that way on 2026-11-24).
put install.ps1 "$OUT/install.ps1" text/plain no-cache
put install.sh "$OUT/install.sh" text/plain no-cache
# The page at the root (the owner, 2026-12-06: "a nice dedicated pointed stupid simple easy copy/paste https://get.ferros.org/"): tools/flash/install/index.html as is; the zone's redirect rule "get.ferros.org root to the install page" (made 2026-12-06 with the cache-rules token, phase http_request_dynamic_redirect) sends / to it, since an R2 custom domain serves no index on its own.
put index.html "$(dirname "$0")/install/index.html" "text/html; charset=utf-8" no-cache
# The notices of others' work a release carries (ST's BSD-3-Clause notice for the ranger's board values; docs/FLASHER.md "Third-party notices").
put notices.html "$(dirname "$0")/install/notices.html" "text/html; charset=utf-8" no-cache
echo "== uploaded to $BUCKET ($BASE)"
