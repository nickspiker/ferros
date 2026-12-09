#!/usr/bin/env bash
# Build a std program as a masked image (SANDBOX.md "Masked std apps", step 0): the program, std, core, alloc and panic_abort from the ferros-rust fork compiled to assembly (nightly -Z build-std, fat LTO, so one module holds them all), compiler_builtins beside it, each assembled by ferros-as, which rewrites every instruction into the checker's forms, linked with ferros_rt's linker script (ld.lld), and the sandbox checker run over the text.
# The no_std twin is tools/ferros-masked-build.sh; the native std build is tools/std-build.sh, which this leaves as it is.
# Usage: tools/ferros-masked-std-build.sh <crate dir> [bin name] [--keep-going] [-- cargo args]   → target/masked-std/<bin>/<bin>.bin, .elf, .text, scan.txt, as.log
#        --keep-going: a measuring run. ferros-as's refusals and the checker's are written out (as.log, scan.txt, refused.txt) and the script ends 0 with whatever it reached; without it the first refusal ends the build, as the no_std script does.
# FERROS_REPO, FERROS_AS as in ferros-masked-build.sh; FERROS_MASKED_STD_OUT: where the images and every build directory go (default target/masked-std of the checkout, never the shared target/); FERROS_STD_SRC as in std-build.sh.
# Not handled yet: C objects from the cc crate (step 1 of "Masked std apps": they never pass thru ferros-as, so a crate with C in its graph links here only by its Rust).
set -euo pipefail
REPO=${FERROS_REPO:-/mnt/Harbor/Code/ferros}
KEEP=""
ARGS=()
CARGO_ARGS=()
while [ $# -gt 0 ]; do case $1 in --keep-going) KEEP=1; shift;; --) shift; CARGO_ARGS=("$@"); break;; *) ARGS+=("$1"); shift;; esac; done
set -- "${ARGS[@]}"
DIR=$(cd "$1" && pwd)
BIN=${2:-$(grep -m1 '^name' "$DIR/Cargo.toml" | sed 's/.*"\(.*\)"/\1/')}
ROOT=${FERROS_MASKED_STD_OUT:-$REPO/target/masked-std}
OUT=$ROOT/$BIN
TD=$OUT/build
mkdir -p "$OUT/s"
export __CARGO_TESTS_ONLY_SRC_ROOT=${FERROS_STD_SRC:-$REPO/forks/rust/library}
# The std target (targets/aarch64-unknown-ferros.json) reserves x24 to x28 only; the masked forms also own x21 to x23, the handle pair and its offset (SANDBOX.md "Handles"), and the checker refuses any other write of them.
# They are reserved here by flag, for every crate of the graph (build-std compiles std, core, alloc and compiler_builtins with the same flags), so the native std target is unchanged for its current callers.
# Given as the target's rustflags and not as RUSTFLAGS: several std crates carry their own `[target.aarch64-unknown-ferros] rustflags` (getrandom's backend cfg), which RUSTFLAGS would replace and a --config array joins.
# The branch reach and the jump tables as in ferros-masked-build.sh (the reasons are there).
FLAGS='"-Ctarget-feature=+reserve-x21,+reserve-x22,+reserve-x23","-Cllvm-args=-aarch64-enable-compress-jump-tables=false","-Cllvm-args=-aarch64-tbz-offset-bits=13","-Cllvm-args=-aarch64-cbz-offset-bits=18","-Cllvm-args=-aarch64-bcc-offset-bits=18","--emit=asm,link"'
# BTI=1: landing pads from rustc in every crate, and ferros-as's returns and call sites (SANDBOX.md "BTI"), as in ferros-masked-build.sh.
[ -z "${BTI:-}" ] || FLAGS="$FLAGS,\"-Zbranch-protection=bti\""
"$REPO/tools/std-fresh.sh" "$TD"
( cd "$DIR" && cargo +nightly build --release -Zjson-target-spec --target-dir "$TD" --bin "$BIN" --config "target.aarch64-unknown-ferros.rustflags=[$FLAGS]" --config 'profile.release.lto=true' --config 'profile.release.codegen-units=1' --config 'profile.release.debug="line-tables-only"' "${CARGO_ARGS[@]}" )
"$REPO/tools/std-fresh.sh" "$TD" built
REL=$TD/aarch64-unknown-ferros/release
DEPS=$REL/deps
# The native link rustc made of the same modules (the same flags, x21 to x23 reserved too): kept for the size comparison.
aarch64-linux-gnu-objcopy -O binary "$REL/$BIN" "$OUT/$BIN.native.bin"
aarch64-linux-gnu-objcopy -O binary -j .text "$REL/$BIN" "$OUT/$BIN.native.text"
# The program's post-LTO module holds the program, std, core, alloc, panic_abort and ferros_rt; compiler_builtins is never part of LTO.
SRCS=$(ls -t "$DEPS"/${BIN//-/_}-*.s | head -1; ls -t "$DEPS"/compiler_builtins-*.s | head -1)
# LLVM's spellings of the target's feature set, as in ferros-masked-build.sh (targets/README.md "Three copies").
ATTR="+neon,+aes,+sha2,+sha3,+sm4,+crc,+lse,+rdm,+dotprod,+fullfp16,+fp16fml,+i8mm,+bf16,+rcpc,+jsconv,+complxnum,+flagm,+sb,+ssbs,+fptoint,+dit"
AS=${FERROS_AS:-$REPO/target/ferros-as/ferros-as}
[ -n "${FERROS_AS:-}" ] || [ "$AS" -nt "$REPO/tools/ferros-as/ferros-as.cpp" ] || "$REPO/tools/ferros-as/build.sh" >/dev/null
OBJS=()
: > "$OUT/as.log"
BAD=""
for s in $SRCS; do
    b=$(basename "$s" .s)
    if "$AS" "$s" -o "$OUT/s/$b.o" -mattr=$ATTR ${BTI:+--bti} 2>> "$OUT/as.log"; then OBJS+=("$OUT/s/$b.o"); else BAD=1; fi
done
grep 'instructions rewritten' "$OUT/as.log" || true
if [ -n "$BAD" ]; then
    echo "REFUSED by ferros-as: $(grep -c 'error:' "$OUT/as.log") errors, $OUT/as.log"
    grep 'error:' "$OUT/as.log" | sed 's/^[^ ]* error: //; s/:.*//' | sort | uniq -c | sort -rn
    [ -n "$KEEP" ] && exit 0
    exit 1
fi
# ferros_rt's linker script, the data on its own pages (the text pages are read-only and executable, ferros-masked-build.sh has the reason), linked position-independent as the target links the native image.
sed 's/^\( *\)\.rodata : /\1. = ALIGN(4096);\n\1.rodata : /' "$REPO/crates/rt/ferros.ld" > "$OUT/ferros.ld"
ld.lld -T "$OUT/ferros.ld" --gc-sections -e _entry -pie --no-dynamic-linker -z norelro -z notext -o "$OUT/$BIN.elf" "${OBJS[@]}"
aarch64-linux-gnu-objcopy -O binary "$OUT/$BIN.elf" "$OUT/$BIN.bin"
aarch64-linux-gnu-objcopy -O binary -j .text "$OUT/$BIN.elf" "$OUT/$BIN.text"
stat -c %s "$OUT/$BIN.text" > "$OUT/$BIN.textlen"
# The checker is built in this script's own directory too, never in the shared target/.
( cd "$REPO" && cargo run -q --manifest-path "$REPO/Cargo.toml" -p ferros_sandbox --example scan --target-dir "$ROOT/host" -- "$OUT/$BIN.text" ${BTI:+--bti} ) | tee "$OUT/scan.txt"
echo "$BIN: native $(stat -c %s "$OUT/$BIN.native.bin") bytes ($(stat -c %s "$OUT/$BIN.native.text") of text), masked $(stat -c %s "$OUT/$BIN.bin") bytes ($(stat -c %s "$OUT/$BIN.text") of text)"
if ! grep -q " 0 refused" "$OUT/scan.txt"; then
    echo "REFUSED: $BIN does not pass the sandbox checker"
    [ -n "$KEEP" ] && exit 0
    exit 1
fi
echo "$BIN: sandboxed image $(stat -c %s "$OUT/$BIN.bin") bytes → $OUT/$BIN.bin"
