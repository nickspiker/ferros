#!/usr/bin/env bash
# Builds Toddler draw (docs/APK.md "The second app") into build/toddler.apk and build/classes.dex, on the developer's machine only.
# The Android SDK is a host build tool, never shipped and never in the repo: ANDROID_SDK names it (default /mnt/Harbor/ferros-ref/android-sdk).
# Needs the SDK's build-tools (aapt2, d8, zipalign, apksigner) and platforms/android-34 (android.jar, the compile-time stubs), and a JDK 17 or later.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
sdk="${ANDROID_SDK:-/mnt/Harbor/ferros-ref/android-sdk}"
api=34
min_api=26
jar="$sdk/platforms/android-$api/android.jar"

# The newest build-tools installed, by version order.
tools_version="$(ls "$sdk/build-tools" | sort -V | tail -n 1)"
if [ -z "$tools_version" ]; then
    echo "no build-tools under $sdk/build-tools" >&2
    exit 1
fi
bt="$sdk/build-tools/$tools_version"
if [ ! -f "$jar" ]; then
    echo "no android.jar at $jar (sdkmanager \"platforms;android-$api\")" >&2
    exit 1
fi
echo "build-tools $tools_version, android-$api"

out="$here/build"
rm -rf "$out/classes" "$out/dex" "$out/unsigned.apk" "$out/aligned.apk" "$out/toddler.apk" "$out/classes.dex"
mkdir -p "$out/classes" "$out/dex"

# Java 11 bytecode: d8 takes it at any min API, and java.* resolves from the JDK's own release stubs while android.* comes from android.jar.
javac --release 11 -classpath "$jar" -d "$out/classes" $(find "$here/src" -name '*.java')

# The class files to one classes.dex, debug info stripped.
"$bt/d8" --release --min-api "$min_api" --lib "$jar" --output "$out/dex" $(find "$out/classes" -name '*.class')
cp "$out/dex/classes.dex" "$out/classes.dex"

# The manifest alone compiled to binary XML in an APK shell (there are no resources to compile, so no aapt2 compile step).
"$bt/aapt2" link -o "$out/unsigned.apk" --manifest "$here/AndroidManifest.xml" -I "$jar" --min-sdk-version "$min_api" --target-sdk-version "$api"

# classes.dex in at the APK's root, then 4-byte alignment (zipalign before signing, as signature scheme v2 and later require).
(cd "$out" && zip -q -j unsigned.apk classes.dex)
"$bt/zipalign" -f -p 4 "$out/unsigned.apk" "$out/aligned.apk"

# A throwaway debug key, made once in the build directory and never committed.
ks="$out/debug.keystore"
if [ ! -f "$ks" ]; then
    keytool -genkeypair -keystore "$ks" -storepass android -keypass android -alias toddler -keyalg EC -groupname secp256r1 -validity $((1 << 13)) -dname "CN=ferros toddler debug" >/dev/null 2>&1
fi
"$bt/apksigner" sign --ks "$ks" --ks-pass pass:android --ks-key-alias toddler --out "$out/toddler.apk" "$out/aligned.apk"
"$bt/apksigner" verify "$out/toddler.apk"
rm -f "$out/unsigned.apk" "$out/aligned.apk" "$out/toddler.apk.idsig"

ls -l "$out/toddler.apk" "$out/classes.dex"
