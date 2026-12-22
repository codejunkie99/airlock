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
    dependencies: [
        .package(url: "https://github.com/sparkle-project/Sparkle", exact: "2.10.0")
    ],
    targets: [
        .executableTarget(
            name: "AirlockApp",
            dependencies: [.product(name: "Sparkle", package: "Sparkle")],
            path: "Sources/AirlockApp",
            linkerSettings: [
                .linkedFramework("AppKit"),
                .linkedFramework("SwiftUI"),
                .linkedFramework("Charts"),
                .linkedFramework("LocalAuthentication"),
                .linkedFramework("ServiceManagement"),
                .linkedFramework("Security"),
                .linkedFramework("CryptoKit"),
                .linkedFramework("IOKit")
            ]
        ),
        .testTarget(name: "AirlockAppTests", dependencies: ["AirlockApp"])
    ]
)
