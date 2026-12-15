// swift-tools-version: 5.10
import PackageDescription

let package = Package(
    name: "tokenmaxx",
    platforms: [
        .macOS(.v14)
    ],
    products: [
        .executable(name: "tokenmaxx", targets: ["AirlockApp"])
    ],
    targets: [
        .executableTarget(
            name: "AirlockApp",
            path: "Sources/AirlockApp",
            linkerSettings: [
                .linkedFramework("AppKit"),
                .linkedFramework("SwiftUI"),
                .linkedFramework("Charts"),
                .linkedFramework("LocalAuthentication"),
                .linkedFramework("ServiceManagement")
            ]
        ),
        .testTarget(name: "AirlockAppTests", dependencies: ["AirlockApp"])
    ]
)
