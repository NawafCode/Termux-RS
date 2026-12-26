#!/usr/bin/env bash
# Builds build/prototype.apk without Gradle, signed with the debug key of Android.
#
# Usage: ./build-apk.sh [abi] [api level]
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
ABI="${1:-x86_64}"
API="${2:-26}"
SDK="${ANDROID_HOME:-$HOME/Android/Sdk}"
newest() { find "$1" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -n 1; }
TOOLS="$(newest "$SDK/build-tools")"
export ANDROID_HOME="$SDK" ANDROID_NDK_ROOT="${ANDROID_NDK_ROOT:-$(newest "$SDK/ndk")}"
PLATFORM="${PLATFORM:-android-36}"
export ANDROID_PLATFORM="$PLATFORM"
case "$ABI" in
    arm64-v8a) TARGET=aarch64-linux-android; CLANG=$TARGET ;;
    armeabi-v7a) TARGET=armv7-linux-androideabi; CLANG=armv7a-linux-androideabi ;;
    x86) TARGET=i686-linux-android; CLANG=$TARGET ;;
    x86_64) TARGET=x86_64-linux-android; CLANG=$TARGET ;;
    *) echo "unknown ABI $ABI" >&2; exit 2 ;;
esac
# The prebuilt Skia needs the C++ library of NDK r30. Missing symbols must fail here, not on the device.
export RUSTFLAGS="-C link-arg=-Wl,--no-undefined"
BIN="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin"
NAME="$(tr 'a-z-' 'A-Z_' <<< "$TARGET")"
env "CARGO_TARGET_${NAME}_LINKER=$BIN/$CLANG$API-clang" \
    "CC_${TARGET//-/_}=$BIN/$CLANG$API-clang" \
    "CXX_${TARGET//-/_}=$BIN/$CLANG$API-clang++" \
    "AR_${TARGET//-/_}=$BIN/llvm-ar" \
    cargo build --release --target "$TARGET"

OUT="build/$ABI"
rm -rf "$OUT"
mkdir -p "$OUT/lib/$ABI"
cp "target/$TARGET/release/libtermux_slint_prototype.so" "$OUT/lib/$ABI/"
"$TOOLS/aapt2" link -o "$OUT/base.apk" -I "$SDK/platforms/$PLATFORM/android.jar" \
    --manifest AndroidManifest.xml --min-sdk-version "$API" --target-sdk-version 36
(cd "$OUT" && zip -q -0 -r base.apk lib)
"$TOOLS/zipalign" -f -P 16 4 "$OUT/base.apk" "$OUT/aligned.apk"
"$TOOLS/apksigner" sign --ks "$HOME/.android/debug.keystore" --ks-pass pass:android \
    --ks-key-alias androiddebugkey --out build/prototype.apk "$OUT/aligned.apk"
echo "build/prototype.apk"
