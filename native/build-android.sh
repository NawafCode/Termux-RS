#!/usr/bin/env bash
#
# Builds libtermux.so, or libtermux-bootstrap.so, for the Termux Android ABIs.
#
# Requirements:
#   * A Rust toolchain with the Android targets installed. rust-toolchain.toml
#     declares the targets, so rustup installs them on demand.
#   * An Android NDK. NDK r27 or newer is recommended; API 21 is the baseline.
#
# Usage:
#   ./build-android.sh [--ndk <dir>] [--api <level>] [--out <dir>] [--abis <list>]
#                      [--bootstrap-zips <dir>]
#
# With --bootstrap-zips, builds libtermux-bootstrap.so from the
# bootstrap-<arch>.zip files in that directory instead of libtermux.so.
#
# When --ndk/ANDROID_NDK_HOME is not provided, the newest NDK found under
# ANDROID_HOME/ndk is used.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
NDK_DIR="${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-}}"
API_LEVEL="21"
OUT_DIR="$SCRIPT_DIR/target/jniLibs"
ABIS=(arm64-v8a armeabi-v7a x86 x86_64)
BOOTSTRAP_ZIPS=""

usage() {
    sed -n '2,19p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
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
        --bootstrap-zips)
            BOOTSTRAP_ZIPS="$(cd "$2" && pwd)"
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

bootstrap_arch_for_abi() {
    case "$1" in
        arm64-v8a) echo "aarch64" ;;
        armeabi-v7a) echo "arm" ;;
        x86) echo "i686" ;;
        x86_64) echo "x86_64" ;;
        *) return 1 ;;
    esac
}

# Cargo library names cannot contain a hyphen, so the file is renamed on copy.
if [[ -n "${BOOTSTRAP_ZIPS}" ]]; then
    PACKAGE="termux-bootstrap"
    BUILT_LIB="libtermux_bootstrap.so"
    LIB="libtermux-bootstrap.so"
else
    PACKAGE="termux-jni"
    BUILT_LIB="libtermux.so"
    LIB="libtermux.so"
fi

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

    echo "==> Building ${LIB} for ${abi} (${target})"
    extra_env=()
    if [[ -n "${BOOTSTRAP_ZIPS}" ]]; then
        extra_env+=("TERMUX_BOOTSTRAP_ZIP=${BOOTSTRAP_ZIPS}/bootstrap-$(bootstrap_arch_for_abi "${abi}").zip")
    fi
    env "${extra_env[@]}" \
        "CARGO_TARGET_${target_env}_LINKER=${linker}" \
        "CC_${cc_env}=${linker}" \
        "AR_${cc_env}=${TOOLCHAIN_DIR}/bin/llvm-ar" \
        cargo build --release --target "${target}" -p "${PACKAGE}"

    mkdir -p "${OUT_DIR}/${abi}"
    cp "${SCRIPT_DIR}/target/${target}/release/${BUILT_LIB}" "${OUT_DIR}/${abi}/${LIB}"
done

echo "==> Android libraries written to ${OUT_DIR}"
