// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "ReverieNano",
    platforms: [.macOS(.v14), .iOS(.v17)],
    products: [.library(name: "ReverieNano", type: .static, targets: ["ReverieNano"])],
    dependencies: [
        .package(url: "https://github.com/FluidInference/FluidAudio.git", exact: "0.18.8", traits: [])
    ],
    targets: [
        .target(name: "ReverieNano", dependencies: [.product(name: "FluidAudio", package: "FluidAudio")])
    ]
)
