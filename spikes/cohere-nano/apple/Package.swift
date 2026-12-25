// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "NanoProbe",
    platforms: [.macOS(.v14), .iOS(.v17)],
    products: [
        .library(name: "NanoProbe", type: .static, targets: ["NanoProbe"]),
        .executable(name: "NanoBenchmark", targets: ["NanoBenchmark"])
    ],
    dependencies: [
        .package(url: "https://github.com/FluidInference/FluidAudio.git", exact: "0.18.8", traits: [])
    ],
    targets: [
        .target(name: "NanoProbe", dependencies: [.product(name: "FluidAudio", package: "FluidAudio")]),
        .executableTarget(name: "NanoBenchmark", dependencies: ["NanoProbe"])
    ]
)
