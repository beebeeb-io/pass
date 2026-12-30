// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "BeebeebAccountKit",
    platforms: [.iOS("26.2")],
    products: [
        .library(name: "BeebeebAccountKit", targets: ["BeebeebAccountKit"]),
        // The card of "Continue as": the files of apple-kit, unchanged.
        .library(name: "BeebeebContinue", targets: ["BeebeebContinue"]),
        // The parts for a wide window (iPad, iPhone Duo): the files of apple-kit, unchanged.
        .library(name: "BeebeebWide", targets: ["BeebeebWide"]),
    ],
    targets: [
        .target(name: "BeebeebWide"),
        .target(name: "BeebeebAccountKit", dependencies: ["BeebeebWide"]),
        .target(name: "BeebeebContinue"),
        .testTarget(name: "BeebeebAccountKitTests", dependencies: ["BeebeebAccountKit"]),
        .testTarget(name: "BeebeebAccountKitSnapshots", dependencies: ["BeebeebAccountKit"]),
    ],
    swiftLanguageModes: [.v5]
)
