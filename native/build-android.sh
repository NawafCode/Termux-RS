#!/usr/bin/env bash
#
# Builds libtermux.so for the Termux Android ABIs.
#
# Requirements:
#   * A Rust toolchain with the Android targets installed. rust-toolchain.toml
#     declares the targets, so rustup installs them on demand.
#   * An Android NDK. NDK r27 or newer is recommended; API 21 is the baseline.
#
# Usage:
#   ./build-android.sh [--ndk <dir>] [--api <level>] [--out <dir>] [--abis <list>]
#
# When --ndk/ANDROID_NDK_HOME is not provided, the newest NDK found under
# ANDROID_HOME/ndk is used.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
NDK_DIR="${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-}}"
API_LEVEL="21"
OUT_DIR="$SCRIPT_DIR/target/jniLibs"
ABIS=(arm64-v8a armeabi-v7a x86 x86_64)

usage() {
    sed -n '2,15p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --ndk)
            NDK_DIR="$2"
            shift 2
            ;;
        --api)
            API_LEVEL="$2"
            shift 2
            ;;
        --out)
            OUT_DIR="$2"
            shift 2
            ;;
        --abis)
            IFS=',' read -r -a ABIS <<< "$2"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "error: unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

# Resolve the NDK from the Android SDK when not provided explicitly.
if [[ -z "${NDK_DIR}" ]]; then
    SDK_DIR="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
    if [[ -n "${SDK_DIR}" && -d "${SDK_DIR}/ndk" ]]; then
        NDK_DIR="$(find "${SDK_DIR}/ndk" -mindepth 1 -maxdepth 1 -type d | sort | tail -n 1)"
    fi
fi

if [[ -z "${NDK_DIR}" || ! -d "${NDK_DIR}" ]]; then
    echo "error: Android NDK not found. Set ANDROID_NDK_HOME or pass --ndk <dir>." >&2
    exit 1
fi
NDK_DIR="${NDK_DIR%/}"

case "$(uname -s)" in
    Linux*) HOST_TAG="linux-x86_64" ;;
    Darwin*) HOST_TAG="darwin-x86_64" ;;
    *)
        echo "error: unsupported host OS: $(uname -s)" >&2
        exit 1
        ;;
esac

TOOLCHAIN_DIR="${NDK_DIR}/toolchains/llvm/prebuilt/${HOST_TAG}"
if [[ ! -d "${TOOLCHAIN_DIR}" ]]; then
    echo "error: NDK toolchain not found at ${TOOLCHAIN_DIR}" >&2
    exit 1
fi

target_for_abi() {
    case "$1" in
        arm64-v8a) echo "aarch64-linux-android" ;;
        armeabi-v7a) echo "armv7-linux-androideabi" ;;
        x86) echo "i686-linux-android" ;;
        x86_64) echo "x86_64-linux-android" ;;
        *) return 1 ;;
    esac
}

clang_prefix_for_abi() {
    case "$1" in
        arm64-v8a) echo "aarch64-linux-android" ;;
        armeabi-v7a) echo "armv7a-linux-androideabi" ;;
        x86) echo "i686-linux-android" ;;
        x86_64) echo "x86_64-linux-android" ;;
        *) return 1 ;;
    esac
}

cd "${SCRIPT_DIR}"

for abi in "${ABIS[@]}"; do
    target="$(target_for_abi "${abi}")" || {
        echo "error: unsupported ABI '${abi}'" >&2
        exit 1
    }
    clang_prefix="$(clang_prefix_for_abi "${abi}")"

    linker="${TOOLCHAIN_DIR}/bin/${clang_prefix}${API_LEVEL}-clang"
    if [[ ! -x "${linker}" ]]; then
        echo "error: NDK linker not found: ${linker}" >&2
        exit 1
    fi

    target_env="$(echo "${target}" | tr 'a-z-' 'A-Z_')"
    cc_env="${target//-/_}"

    echo "==> Building libtermux.so for ${abi} (${target})"
    env \
        "CARGO_TARGET_${target_env}_LINKER=${linker}" \
        "CC_${cc_env}=${linker}" \
        "AR_${cc_env}=${TOOLCHAIN_DIR}/bin/llvm-ar" \
        cargo build --release --target "${target}" -p termux-jni

    mkdir -p "${OUT_DIR}/${abi}"
    cp "${SCRIPT_DIR}/target/${target}/release/libtermux.so" "${OUT_DIR}/${abi}/libtermux.so"
done

echo "==> Android libraries written to ${OUT_DIR}"
