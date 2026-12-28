// swift-tools-version:5.9
// Written by the release workflow from scripts/Package.swift.template.

import PackageDescription

let package = Package(
    name: "CooklangEditorSupport",
    platforms: [.iOS(.v16)],
    products: [
        .library(name: "CooklangEditorSupport", targets: ["CooklangEditorSupport"]),
    ],
    targets: [
        .target(name: "CooklangEditorSupport", dependencies: ["CooklangEditorSupportFFI"]),
        .binaryTarget(
            name: "CooklangEditorSupportFFI",
            url: "https://github.com/cooklang/cooklang-language-server/releases/download/v0.8.0/CooklangEditorSupportFFI.xcframework.zip",
            checksum: "d0ce16141341d738d640775718f3c3beaff91402124bc5b141709ee823a587bd"
        ),
    ]
)
