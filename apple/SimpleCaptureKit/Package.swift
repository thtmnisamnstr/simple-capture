// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "SimpleCaptureKit",
    platforms: [.macOS(.v14), .iOS(.v26)],
    products: [
        .library(name: "SCLinkProtocol", targets: ["SCLinkProtocol"]),
        .library(name: "SCLink", targets: ["SCLink"]),
        .library(name: "SCSpeech", targets: ["SCSpeech"]),
        .executable(name: "sc-companion", targets: ["sc-companion"]),
        .executable(name: "sc-link-fixture", targets: ["sc-link-fixture"]),
    ],
    targets: [
        .target(name: "SCLinkProtocol"),
        .target(name: "SCLink", dependencies: ["SCLinkProtocol"]),
        .target(name: "SCSpeech"),
        .target(name: "SCCompanion", dependencies: ["SCLinkProtocol", "SCLink", "SCSpeech"]),
        .executableTarget(name: "sc-companion", dependencies: ["SCLinkProtocol", "SCLink", "SCSpeech", "SCCompanion"]),
        .executableTarget(name: "sc-link-fixture", dependencies: ["SCLinkProtocol", "SCLink"]),
        .testTarget(name: "SCLinkProtocolTests", dependencies: ["SCLinkProtocol"]),
        .testTarget(name: "SCLinkTests", dependencies: ["SCLink", "SCLinkProtocol", "sc-link-fixture"]),
        .testTarget(name: "SCSpeechTests", dependencies: ["SCSpeech"]),
        .testTarget(name: "SCCompanionTests", dependencies: ["SCCompanion", "SCLink", "SCLinkProtocol", "SCSpeech", "sc-companion"]),
    ],
    swiftLanguageModes: [.v6]
)
