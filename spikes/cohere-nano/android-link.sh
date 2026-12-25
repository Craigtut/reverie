#!/usr/bin/env bash
# transcribe-cpp-sys 0.6 emits the Linux system library list on Android.
# Bionic includes pthreads. Use the NDK's static libc++ instead of libstdc++.
set -eu
args=()
for arg in "$@"; do
    case "$arg" in
        -lpthread) ;;
        -lstdc++) args+=(-lc++_static -lc++abi) ;;
        *) args+=("$arg") ;;
    esac
done
exec "${CC_aarch64_linux_android:?}" "${args[@]}"
