#!/usr/bin/env bash
#
# Build and sign the Android APK without Gradle.
#
# The player itself is Rust behind a NativeActivity. The only Java is three
# small classes (the activity, and the service that carries the MediaSession
# and Android Auto's browse tree), so the whole package is assembled with the
# SDK's own command-line tools: javac and d8 for those classes, aapt2 for the
# manifest and resources, then zipalign and apksigner.
#
# Usage:  scripts/build-android-spike.sh [abi ...]      (default: both)
#
# Needs ANDROID_HOME (or a standard SDK location) and the NDK installed.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$LOCALAPPDATA/Android/Sdk}}"
SDK="${SDK//\\//}"
BUILD_TOOLS_VERSION="${BUILD_TOOLS_VERSION:-35.0.0}"
PLATFORM="${PLATFORM:-android-35}"
NDK_VERSION="${NDK_VERSION:-28.2.13676358}"
# 26, not lower: cpal's Android backend links AAudio (-laaudio), which the NDK
# only ships from API 26 (Android 8.0). Building against 24 fails at link time
# with "unable to find library -laaudio".
MIN_SDK=26
TARGET_SDK=35

BT="$SDK/build-tools/$BUILD_TOOLS_VERSION"
ANDROID_JAR="$SDK/platforms/$PLATFORM/android.jar"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$SDK/ndk/$NDK_VERSION}"
export ANDROID_HOME="$SDK"

OUT="packaging/android/build"
JNI="packaging/android/jniLibs"
JAVA_SRC="packaging/android/java"
RES="packaging/android/res"
CLASSES="$OUT/classes"
DEX="$OUT/dex"
STAGE="$OUT/stage"
APK_UNSIGNED="$OUT/rustamp-spike-unsigned.apk"
APK_ALIGNED="$OUT/rustamp-spike-aligned.apk"
APK="$OUT/rustamp-spike.apk"

# A throwaway debug key. It lives outside the repository so a signing key is
# never committed; it is regenerated on any machine that does not have it.
KEYSTORE="${KEYSTORE:-$HOME/.rustamp-android-debug.keystore}"
KS_PASS="android"

for tool in "$BT/aapt2.exe" "$BT/zipalign.exe" "$BT/d8.bat" "$ANDROID_JAR"; do
    [ -e "$tool" ] || { echo "missing: $tool" >&2; exit 1; }
done
command -v javac >/dev/null || { echo "javac not on PATH (needs a JDK)" >&2; exit 1; }
[ -d "$ANDROID_NDK_HOME" ] || { echo "missing NDK: $ANDROID_NDK_HOME" >&2; exit 1; }

# --- which ABIs
if [ "$#" -gt 0 ]; then
    ABIS=("$@")
else
    ABIS=(arm64-v8a x86_64)
fi
TARGET_ARGS=()
for abi in "${ABIS[@]}"; do TARGET_ARGS+=(-t "$abi"); done

echo "==> cross-compiling (${ABIS[*]}) against NDK ${ANDROID_NDK_HOME##*/}"
cargo ndk "${TARGET_ARGS[@]}" -P "$MIN_SDK" -o "$JNI" build --release -p rustamp-android

# The foreground service is the only Java in the project, and it still needs
# no Gradle: javac against android.jar, then d8 into a classes.dex that goes
# in beside the native libraries.
echo "==> javac"
rm -rf "$CLASSES" "$DEX"
mkdir -p "$CLASSES" "$DEX"
find "$JAVA_SRC" -name '*.java' -print0 | xargs -0 javac \
    -source 11 -target 11 -nowarn \
    -classpath "$ANDROID_JAR" \
    -d "$CLASSES"

echo "==> d8"
find "$CLASSES" -name '*.class' -print0 | xargs -0 "$BT/d8.bat" \
    --release --min-api "$MIN_SDK" \
    --lib "$ANDROID_JAR" \
    --output "$DEX"

echo "==> staging"
rm -rf "$STAGE"
mkdir -p "$STAGE/lib" "$OUT"
for abi in "${ABIS[@]}"; do
    [ -f "$JNI/$abi/libmain.so" ] || { echo "no library for $abi" >&2; exit 1; }
    mkdir -p "$STAGE/lib/$abi"
    cp "$JNI/$abi/libmain.so" "$STAGE/lib/$abi/libmain.so"
done
cp "$DEX/classes.dex" "$STAGE/classes.dex"

# Android Auto needs a real XML resource (automotive_app_desc) to advertise
# itself to the car, so resources now have to be compiled before linking.
echo "==> aapt2 compile"
rm -f "$OUT/resources.zip"
"$BT/aapt2.exe" compile --dir "$RES" -o "$OUT/resources.zip"

echo "==> aapt2 link"
"$BT/aapt2.exe" link \
    -o "$APK_UNSIGNED" \
    -I "$ANDROID_JAR" \
    --manifest packaging/android/AndroidManifest.xml \
    --min-sdk-version "$MIN_SDK" \
    --target-sdk-version "$TARGET_SDK" \
    "$OUT/resources.zip"

echo "==> adding native libraries and classes.dex"
# -M so jar does not insert a manifest of its own into the APK.
( cd "$STAGE" && jar ufM "$ROOT/$APK_UNSIGNED" lib classes.dex )

echo "==> zipalign"
"$BT/zipalign.exe" -f -p 4 "$APK_UNSIGNED" "$APK_ALIGNED"

if [ ! -f "$KEYSTORE" ]; then
    echo "==> generating a throwaway debug key at $KEYSTORE"
    keytool -genkeypair -v \
        -keystore "$KEYSTORE" \
        -alias rustamp-debug \
        -keyalg RSA -keysize 2048 -validity 10000 \
        -storepass "$KS_PASS" -keypass "$KS_PASS" \
        -dname "CN=RustAmp Debug, OU=Spike, O=RustAmp, L=, ST=, C=" >/dev/null
fi

echo "==> signing"
"$BT/apksigner.bat" sign \
    --ks "$KEYSTORE" \
    --ks-key-alias rustamp-debug \
    --ks-pass "pass:$KS_PASS" \
    --key-pass "pass:$KS_PASS" \
    --out "$APK" \
    "$APK_ALIGNED"

rm -f "$APK_UNSIGNED" "$APK_ALIGNED" "$APK.idsig"
echo
echo "built $APK ($(stat -c%s "$APK") bytes)"
"$BT/apksigner.bat" verify --print-certs "$APK" | head -4
