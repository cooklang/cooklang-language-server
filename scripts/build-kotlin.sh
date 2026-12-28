#!/bin/bash
# Builds the Kotlin bindings into android/, the Gradle module they are published
# from:
#
#   scripts/build-kotlin.sh --generate-only   the Kotlin source
#   scripts/build-kotlin.sh                   the native libraries too; needs
#                                             cargo-ndk and ANDROID_NDK_HOME

set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
MAIN="$PWD/android/src/main"
TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
LIB=libcooklang_language_server
FEATURES=(--no-default-features --features ffi)

# See build-swift.sh.
export CARGO_PROFILE_RELEASE_OPT_LEVEL=s
export CARGO_PROFILE_RELEASE_LTO=false
export CARGO_PROFILE_RELEASE_STRIP=debuginfo

# From a debug build for this machine: bindgen needs the library's metadata.
cargo rustc --lib "${FEATURES[@]}" --crate-type cdylib
extension=so
[[ "$OSTYPE" == darwin* ]] && extension=dylib
cargo run --bin uniffi-bindgen --no-default-features --features cli -- generate \
    --library "$TARGET_DIR/debug/$LIB.$extension" \
    --language kotlin --no-format --out-dir "$MAIN/kotlin"

[[ "${1:-}" == "--generate-only" ]] && exit

# Android 15 devices may have 16 KB memory pages.
export RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
for target in aarch64-linux-android:arm64-v8a armv7-linux-androideabi:armeabi-v7a x86_64-linux-android:x86_64; do
    triple="${target%%:*}"
    cargo ndk --target "$triple" --platform 26 \
        rustc --lib --release "${FEATURES[@]}" --crate-type cdylib
    mkdir -p "$MAIN/jniLibs/${target##*:}"
    cp "$TARGET_DIR/$triple/release/$LIB.so" "$MAIN/jniLibs/${target##*:}/"
done
