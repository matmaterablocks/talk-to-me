// swift-tools-version: 5.10
// Talk To Me for Mac. Build the app with mac/scripts/build.sh (GitHub Actions does this on every push).
import PackageDescription

let package = Package(
    name: "TalkToMe",
    platforms: [.macOS(.v14)],
    dependencies: [
        // WhisperKit: Whisper on Apple's Neural Engine / GPU through Core ML (MIT licence, Argmax).
        .package(url: "https://github.com/argmaxinc/argmax-oss-swift.git", from: "1.1.0"),
    ],
    targets: [
        // Text rules, word list and settings: plain Swift, tested against the Windows app's output.
        .target(name: "TalkToMeCore", path: "Sources/TalkToMeCore"),
        .executableTarget(
            name: "TalkToMe",
            dependencies: ["TalkToMeCore", .product(name: "WhisperKit", package: "argmax-oss-swift")],
            path: "Sources/TalkToMe"
        ),
        .testTarget(
            name: "TalkToMeCoreTests",
            dependencies: ["TalkToMeCore"],
            path: "Tests/TalkToMeCoreTests",
            resources: [.copy("golden.json")]
        ),
    ]
)
