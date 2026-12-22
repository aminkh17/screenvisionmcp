// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "EagleEye",
    platforms: [
        .macOS(.v14)
    ],
    products: [
        .library(name: "EagleEyeCore", targets: ["EagleEyeCore"]),
        .executable(name: "EagleEyeApp", targets: ["EagleEyeApp"]),
        .executable(name: "eagleeye-mcp", targets: ["EagleEyeMCPBridge"])
    ],
    targets: [
        .target(
            name: "EagleEyeCore",
            path: "Sources/EagleEyeCore",
            linkerSettings: [
                .linkedFramework("AppKit"),
                .linkedFramework("ApplicationServices"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("ImageIO"),
                .linkedFramework("Network"),
                .linkedFramework("ScreenCaptureKit"),
                .linkedFramework("UniformTypeIdentifiers"),
                .linkedFramework("Vision")
            ]
        ),
        .executableTarget(
            name: "EagleEyeApp",
            dependencies: ["EagleEyeCore"],
            path: "Sources/EagleEyeApp",
            linkerSettings: [
                .linkedFramework("AppKit"),
                .linkedFramework("SwiftUI")
            ]
        ),
        .executableTarget(
            name: "EagleEyeMCPBridge",
            dependencies: ["EagleEyeCore"],
            path: "Sources/EagleEyeMCPBridge"
        ),
        .testTarget(
            name: "EagleEyeCoreTests",
            dependencies: ["EagleEyeCore"],
            path: "Tests/EagleEyeCoreTests"
        )
    ]
)
