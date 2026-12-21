// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "BeebeebAccountKit",
    platforms: [.iOS("26.2")],
    products: [.library(name: "BeebeebAccountKit", targets: ["BeebeebAccountKit"])],
    targets: [
        .target(name: "BeebeebAccountKit"),
        .testTarget(name: "BeebeebAccountKitTests", dependencies: ["BeebeebAccountKit"]),
        .testTarget(name: "BeebeebAccountKitSnapshots", dependencies: ["BeebeebAccountKit"]),
    ],
    swiftLanguageModes: [.v5]
)
