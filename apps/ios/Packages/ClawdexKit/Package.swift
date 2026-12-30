// swift-tools-version: 6.2
import PackageDescription

// Platform-neutral core: no SwiftUI, no UIKit. Builds and tests on Linux with `swift test`.
// One product. The app links ClawdexKit only, so adding or renaming a target never touches project.pbxproj.
//
// Import rules (enforced by the dependency lists below; do not widen them):
//   ClawdexDomain  imports nothing of ours.           The app's own model, the link protocol, platform protocols, design tokens.
//   ClawdexText    imports swift-markdown only.       Markdown blocks, streaming Markdown, lexer, diffs, ANSI, command labels.
//   ClawdexWire    imports ClawdexDomain, CZlib.      The ONLY module that knows a wire name. Codec, socket, pairing payload, legacy update.
//   ClawdexEngine  imports ClawdexDomain, ClawdexText. State machines, reducers, stores, persistence, import. Never imports ClawdexWire.
//   CZlib          is the system's zlib, for frames that the bridge packed.
//   ClawdexDemo    imports ClawdexDomain, ClawdexText, ClawdexEngine. Scenes for screenshots and UI work; the scripted link for samples and tests.
//   ClawdexKit     re-exports all five and holds the one type that needs both Wire and Demo (LiveLinks). The app imports only this.
let package = Package(
    name: "ClawdexKit",
    platforms: [.iOS(.v26), .macOS(.v26)],
    products: [.library(name: "ClawdexKit", targets: ["ClawdexKit"])],
    dependencies: [.package(url: "https://github.com/swiftlang/swift-markdown.git", exact: "0.9.0")],
    targets: [
        .target(name: "ClawdexDomain"),
        .target(name: "ClawdexText", dependencies: [.product(name: "Markdown", package: "swift-markdown")]),
        .systemLibrary(name: "CZlib"),
        .target(name: "ClawdexWire", dependencies: ["ClawdexDomain", "CZlib"]),
        .target(name: "ClawdexEngine", dependencies: ["ClawdexDomain", "ClawdexText"]),
        .target(name: "ClawdexDemo", dependencies: ["ClawdexDomain", "ClawdexText", "ClawdexEngine"]),
        .target(name: "ClawdexKit", dependencies: ["ClawdexDomain", "ClawdexText", "ClawdexWire", "ClawdexEngine", "ClawdexDemo"]),
        .testTarget(name: "ClawdexDomainTests", dependencies: ["ClawdexDomain"]),
        .testTarget(name: "ClawdexTextTests", dependencies: ["ClawdexText"]),
        // The wire tests read the contract's fixture files from `contracts/v2` at the repository root (`Fixtures.frame`).
        .testTarget(name: "ClawdexWireTests", dependencies: ["ClawdexWire", "ClawdexDomain"]),
        .testTarget(name: "ClawdexEngineTests", dependencies: ["ClawdexEngine", "ClawdexDomain", "ClawdexText", "ClawdexDemo"]),
        .testTarget(name: "ClawdexDemoTests", dependencies: ["ClawdexDemo", "ClawdexDomain", "ClawdexEngine"]),
        // Named in the Xcode scheme. Keep the name. Tests that need every module: the engine against the wire module.
        .testTarget(name: "ClawdexKitTests", dependencies: ["ClawdexKit"]),
    ],
    swiftLanguageModes: [.v6]
)

for target in package.targets where target.type != .system {
    target.swiftSettings = [
        // Same set as SWIFT_APPROACHABLE_CONCURRENCY and MEMBER_IMPORT_VISIBILITY in the app target.
        .enableUpcomingFeature("NonisolatedNonsendingByDefault"),
        .enableUpcomingFeature("InferIsolatedConformances"),
        .enableUpcomingFeature("MemberImportVisibility"),
    ]
}
