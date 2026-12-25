#!/usr/bin/env bash
# Run from the repository root through scripts/mobile-env.mjs.
set -eu
root="$(cd "$(dirname "$0")" && pwd)"
tools="${NDK_HOME:?}/toolchains/llvm/prebuilt/darwin-x86_64/bin"
export CC_aarch64_linux_android="$tools/aarch64-linux-android26-clang"
export CXX_aarch64_linux_android="$tools/aarch64-linux-android26-clang++"
export AR_aarch64_linux_android="$tools/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$root/android-link.sh"
export CMAKE_TOOLCHAIN_FILE_aarch64_linux_android="$NDK_HOME/build/cmake/android.toolchain.cmake"
export TRANSCRIBE_CMAKE_ARGS="-DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-26 -DGGML_NATIVE=OFF -DANDROID_STL=c++_static"
# Keep the portable executable and the device-specific experiment separate.
if [[ "${NANO_ARM_DOTPROD:-0}" == 1 ]]; then
    export CARGO_TARGET_DIR="$root/target/dotprod"
    export TRANSCRIBE_CMAKE_ARGS="$TRANSCRIBE_CMAKE_ARGS -DGGML_CPU_ARM_ARCH=armv8.2-a+dotprod+fp16"
fi
cargo build --manifest-path "$root/Cargo.toml" --locked --release --target aarch64-linux-android "$@"
