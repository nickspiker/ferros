#!/bin/sh
# ferros-flash installer for Linux and macOS, the same shape as Photon's install-release.sh.
# It downloads the installer window (ferros-flash-gui) into a private directory, checks its SHA-256 against the one written into this script at publish time, installs it to ~/.local/bin and opens it.
# The window fetches the command line tool (ferros-flash) beside itself from the signed release, checked by BLAKE3, as it fetches everything else; SHA-256 here only because every system has a SHA-256 tool and few have b3sum.
# On macOS the executables are not signed or notarized, so Gatekeeper warns; the quarantine flag is cleared here, and the rest is the person's to allow (docs/FLASHER.md "The GUI").
# Run: curl -sSfL __BASE__/install.sh | sh
set -e

BASE="__BASE__"
SHA256_GUI_linux_x86_64="__SHA256_GUI_LINUX_X86_64__"
SHA256_GUI_macos_arm64="__SHA256_GUI_MACOS_ARM64__"

OS=$(uname -s)
ARCH=$(uname -m)
case "$OS-$ARCH" in
    Linux-x86_64) PLATFORM=linux_x86_64 ;;
    Darwin-arm64 | Darwin-aarch64) PLATFORM=macos_arm64 ;;
    *) echo "ferros-flash is not built for $OS on $ARCH yet."; exit 1 ;;
esac
# A published hash is 64 hex digits; anything else means this copy was never published for that platform.
EXPECTED=$(eval "printf '%s' \"\$SHA256_GUI_$PLATFORM\"")
case "$EXPECTED" in
    [0-9a-f]*) [ ${#EXPECTED} -eq 64 ] || EXPECTED= ;;
    *) EXPECTED= ;;
esac
[ -n "$EXPECTED" ] || { echo "This copy of the installer carries no hash for $PLATFORM: nothing was installed."; exit 1; }

TMP=$(mktemp -d "${TMPDIR:-/tmp}/ferros-flash.XXXXXXXX")
chmod 700 "$TMP"
trap 'rm -rf "$TMP"' EXIT
# The file is named <os>-<arch> with the arch as uname gives it: only the first underscore becomes a hyphen (`tr` turned x86_64 into x86-64 and every Linux install got a 404, the owner's first run, 2026-12-05).
NAME=$(printf '%s' "$PLATFORM" | sed 's/_/-/')
echo "Downloading..."
if command -v curl >/dev/null 2>&1; then curl -sSfL "$BASE/ferros-flash-gui-$NAME" -o "$TMP/ferros-flash-gui"
else wget -q "$BASE/ferros-flash-gui-$NAME" -O "$TMP/ferros-flash-gui"; fi
if command -v sha256sum >/dev/null 2>&1; then ACTUAL=$(sha256sum "$TMP/ferros-flash-gui" | cut -d' ' -f1)
else ACTUAL=$(shasum -a 256 "$TMP/ferros-flash-gui" | cut -d' ' -f1); fi
if [ "$ACTUAL" != "$EXPECTED" ]; then
    echo "The download is not the published installer."
    echo "  expected $EXPECTED"
    echo "  got      $ACTUAL"
    exit 1
fi
echo "Checked: the published installer."
chmod +x "$TMP/ferros-flash-gui"
[ "$OS" = Darwin ] && xattr -c "$TMP/ferros-flash-gui" 2>/dev/null || true

mkdir -p "$HOME/.local/bin"
mv "$TMP/ferros-flash-gui" "$HOME/.local/bin/ferros-flash-gui"
echo "Installed to $HOME/.local/bin."
if [ "$OS" = Darwin ]; then
    echo "macOS may warn: it is not signed or notarized yet; allow it in System Settings, Privacy & Security."
fi
echo "Opening the installer window."
"$HOME/.local/bin/ferros-flash-gui" &
