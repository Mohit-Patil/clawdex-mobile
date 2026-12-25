// swift-tools-version: 6.2
import PackageDescription

// Platform-neutral core: no SwiftUI, no UIKit. Builds and tests on Linux with `swift test`.
let package = Package(
    name: "ClawdexKit",
    platforms: [.iOS(.v26), .macOS(.v26)],
    products: [.library(name: "ClawdexKit", targets: ["ClawdexKit"])],
    targets: [
        .target(name: "ClawdexKit"),
        .testTarget(name: "ClawdexKitTests", dependencies: ["ClawdexKit"]),
    ],
    swiftLanguageModes: [.v6]
)

for target in package.targets {
    target.swiftSettings = [
        // Same set as SWIFT_APPROACHABLE_CONCURRENCY and MEMBER_IMPORT_VISIBILITY in the app target.
        .enableUpcomingFeature("NonisolatedNonsendingByDefault"),
        .enableUpcomingFeature("InferIsolatedConformances"),
        .enableUpcomingFeature("MemberImportVisibility"),
    ]
}
