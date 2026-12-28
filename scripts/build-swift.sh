#!/bin/bash
# Builds the Swift bindings into bindings/swift:
#
#   scripts/build-swift.sh          CooklangEditorSupportFFI.xcframework (iOS
#                                   device and simulator), the Swift source and
#                                   a Package.swift to use them as a local package
#   scripts/build-swift.sh --test   builds for this Mac and runs tests/swift

set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
OUT="$PWD/bindings/swift"
TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
LIB=libcooklang_language_server
MODULE=CooklangEditorSupport
FEATURES=(--no-default-features --features ffi)

# The crate's release profile is the command-line server's: smaller code here,
# and no whole-program object, which clashes with the other Rust libraries an
# app links.
export CARGO_PROFILE_RELEASE_OPT_LEVEL=s
export CARGO_PROFILE_RELEASE_LTO=false
export CARGO_PROFILE_RELEASE_STRIP=debuginfo
export IPHONEOS_DEPLOYMENT_TARGET=16.0

generate() {
    # From a debug build for this machine: bindgen needs the library's metadata.
    cargo rustc --lib "${FEATURES[@]}" --crate-type cdylib
    local extension=so
    [[ "$OSTYPE" == darwin* ]] && extension=dylib
    rm -rf "$OUT/Sources"
    mkdir -p "$OUT/Sources/$MODULE" "$OUT/headers"
    cargo run --bin uniffi-bindgen --no-default-features --features cli -- generate \
        --library "$TARGET_DIR/debug/$LIB.$extension" \
        --language swift --no-format --out-dir "$OUT/generated"
    mv "$OUT/generated/$MODULE.swift" "$OUT/Sources/$MODULE/"
    rm -rf "$OUT/headers" && mkdir -p "$OUT/headers/${MODULE}FFI"
    mv "$OUT/generated/${MODULE}FFI.h" "$OUT/headers/${MODULE}FFI/"
    mv "$OUT/generated/${MODULE}FFI.modulemap" "$OUT/headers/${MODULE}FFI/module.modulemap"
    rm -rf "$OUT/generated"
}

if [[ "${1:-}" == "--test" ]]; then
    generate
    cargo rustc --lib "${FEATURES[@]}" --crate-type staticlib
    swiftc -o "$OUT/smoke" -I "$OUT/headers/${MODULE}FFI" \
        "$OUT/Sources/$MODULE/$MODULE.swift" tests/swift/main.swift \
        "$TARGET_DIR/debug/$LIB.a"
    "$OUT/smoke"
    exit
fi

generate
for target in aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios; do
    rustup target add "$target" >/dev/null 2>&1
    cargo rustc --lib --release "${FEATURES[@]}" --crate-type staticlib --target "$target"
done
mkdir -p "$OUT/simulator"
lipo -create -output "$OUT/simulator/$LIB.a" \
    "$TARGET_DIR/aarch64-apple-ios-sim/release/$LIB.a" \
    "$TARGET_DIR/x86_64-apple-ios/release/$LIB.a"
rm -rf "$OUT/${MODULE}FFI.xcframework"
xcodebuild -create-xcframework \
    -library "$TARGET_DIR/aarch64-apple-ios/release/$LIB.a" -headers "$OUT/headers" \
    -library "$OUT/simulator/$LIB.a" -headers "$OUT/headers" \
    -output "$OUT/${MODULE}FFI.xcframework"
rm -rf "$OUT/simulator"

cat > "$OUT/Package.swift" <<EOF
// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "$MODULE",
    platforms: [.iOS(.v16)],
    products: [.library(name: "$MODULE", targets: ["$MODULE"])],
    targets: [
        .target(name: "$MODULE", dependencies: ["${MODULE}FFI"]),
        .binaryTarget(name: "${MODULE}FFI", path: "${MODULE}FFI.xcframework"),
    ]
)
EOF
