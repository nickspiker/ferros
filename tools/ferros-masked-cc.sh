#!/usr/bin/env bash
# The C compiler of a masked std build (SANDBOX.md "Masked std apps", step 1): what the cc crate calls in place of gcc.
# A compile (`-c`) is clang to assembly (`-S`), then ferros-as, which rewrites every instruction into the checker's forms and writes the object the cc crate asked for; no object leaves here that ferros-as did not assemble.
# A hand-written `.S` is preprocessed by clang (`-E`) and a `.s` taken as it is, then both go thru ferros-as the same way.
# Any other call (the cc crate's `-E` family probe, `--version`) is clang's own, with the same flags.
# tools/ferros-masked-std-build.sh points CC_aarch64_unknown_ferros at this and sets the variables below; it is not meant to be run by hand.
# FERROS_REPO: the checkout. FERROS_AS: the assembler. FERROS_MASKED_ATTR: ferros-as's -mattr. FERROS_MASKED_CC_LOG: a directory, one log per object (the assembly kept beside it).
# FERROS_MASKED_CC_KEEP=1: a measuring run. An object ferros-as refuses is logged and then assembled unmasked, so the build goes on and the checker counts what is in it; the build script reports the image as refused. Without it a refusal fails the compile.
# FERROS_MASKED_CLANG: the clang to run (default clang). BTI=1: landing pads from clang and ferros-as's returns and call sites.
set -euo pipefail
REPO=${FERROS_REPO:-/mnt/Harbor/Code/ferros}
CLANG=${FERROS_MASKED_CLANG:-clang}
AS=${FERROS_AS:-$REPO/target/ferros-as/ferros-as}
ATTR=${FERROS_MASKED_ATTR:-+neon}
# The flags every C file takes, after the caller's own so these win.
# The target: plain ELF AArch64, whatever triple the cc crate derived from "ferros".
# Freestanding against tools/std-sysroot/include (declarations only; the mem routines are compiler_builtins'), as tools/std-build.sh builds the same C natively.
# x21 to x28 are the masked forms' own (SANDBOX.md "Handles" and "Modes");
# No outlined atomics (nothing here provides them), no stack protector, no unwind tables (panic is abort, and no unwinder reads them).
# The branch reach and the jump tables as the Rust side has them (ferros-masked-build.sh has the reasons): ferros-as adds instructions LLVM never counted.
FLAGS=(--target=aarch64-unknown-none-elf -ffreestanding -fno-builtin -fno-stack-protector -isystem "$REPO/tools/std-sysroot/include"
    -ffixed-x21 -ffixed-x22 -ffixed-x23 -ffixed-x24 -ffixed-x25 -ffixed-x26 -ffixed-x27 -ffixed-x28
    -mno-outline-atomics -fno-unwind-tables -fno-asynchronous-unwind-tables -g0
    -mllvm -aarch64-enable-compress-jump-tables=false -mllvm -aarch64-tbz-offset-bits=13 -mllvm -aarch64-cbz-offset-bits=18 -mllvm -aarch64-bcc-offset-bits=18)
if [ -n "${BTI:-}" ]; then FLAGS+=(-mbranch-protection=bti); else FLAGS+=(-mbranch-protection=none); fi
COMPILE=""
OUT=""
SRC=""
REST=()
while [ $# -gt 0 ]; do
    case $1 in
        -c) COMPILE=1;;
        -o) OUT=$2; shift;;
        *.c|*.S|*.s) SRC=$1;;
        *) REST+=("$1");;
    esac
    shift
done
if [ -z "$COMPILE" ]; then
    # Not a compile to an object: clang's own answer.
    exec "$CLANG" "${REST[@]}" ${SRC:+"$SRC"} ${OUT:+-o "$OUT"} "${FLAGS[@]}"
fi
[ -n "$SRC" ] && [ -n "$OUT" ] || { echo "ferros-masked-cc: a compile needs one source (.c, .S or .s) and -o" >&2; exit 1; }
LOG=${FERROS_MASKED_CC_LOG:-$(dirname "$OUT")}
mkdir -p "$LOG"
NAME=$(basename "$OUT" .o)
ASM=$LOG/$NAME.s
case $SRC in
    *.c) "$CLANG" "${REST[@]}" "${FLAGS[@]}" -S "$SRC" -o "$ASM";;
    *.S) "$CLANG" "${REST[@]}" "${FLAGS[@]}" -E -P -x assembler-with-cpp "$SRC" -o "$ASM";;
    *.s) cp "$SRC" "$ASM";;
esac
if "$AS" "$ASM" -o "$OUT" -mattr="$ATTR" ${BTI:+--bti} 2> "$LOG/$NAME.log"; then rm -f "$LOG/$NAME.refused"; exit 0; fi
echo "$SRC" > "$LOG/$NAME.refused"
if [ -n "${FERROS_MASKED_CC_KEEP:-}" ]; then
    # The measuring run only: the unmasked object, so the link and the checker reach the rest.
    exec "$CLANG" -c "$ASM" -o "$OUT" --target=aarch64-unknown-none-elf -march=armv8.5-a+crypto+sha3+sm4+fp16+dotprod+i8mm+bf16
fi
echo "ferros-masked-cc: ferros-as refused $SRC ($(grep -c 'error:' "$LOG/$NAME.log") errors, $LOG/$NAME.log)" >&2
grep 'error:' "$LOG/$NAME.log" | head -8 >&2
exit 1
