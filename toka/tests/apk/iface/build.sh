#!/usr/bin/env bash
# Builds the interface fixture (toka/src/dex/tests.rs "interfaces") into build/classes.dex, on the developer's machine only, as the pad's build.sh does without the APK steps: javac against android.jar, d8.
# The DEX is copied beside this script as iface.dex, the fixture the tests read, so they run on a fresh clone without the SDK.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
sdk="${ANDROID_SDK:-/mnt/Harbor/ferros-ref/android-sdk}"
jar="$sdk/platforms/android-34/android.jar"
bt="$sdk/build-tools/$(ls "$sdk/build-tools" | sort -V | tail -n 1)"
out="$here/build"
rm -rf "$out"
mkdir -p "$out/classes" "$out/dex"
javac --release 11 -classpath "$jar" -d "$out/classes" $(find "$here/src" -name '*.java')
"$bt/d8" --release --min-api 26 --lib "$jar" --output "$out/dex" $(find "$out/classes" -name '*.class')
cp "$out/dex/classes.dex" "$here/iface.dex"
ls -l "$here/iface.dex"
# The same classes as a program of two DEX files, for the multidex tests: iface-a.dex the interfaces and the abstract base, iface-b.dex the classes built on them (Circle in b extends Round in a).
mkdir -p "$out/a" "$out/b"
c="$out/classes/org/ferros/iface"
"$bt/d8" --release --min-api 26 --lib "$jar" --output "$out/a" "$c/Shape.class" "$c/Named.class" "$c/Round.class"
(cd "$out/classes" && jar cf "$out/all.jar" .)
"$bt/d8" --release --min-api 26 --lib "$jar" --classpath "$out/all.jar" --output "$out/b" "$c/Square.class" "$c/Circle.class" "$c/Main.class"
cp "$out/a/classes.dex" "$here/iface-a.dex"
cp "$out/b/classes.dex" "$here/iface-b.dex"
ls -l "$here/iface-a.dex" "$here/iface-b.dex"
