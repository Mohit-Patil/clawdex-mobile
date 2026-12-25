import Foundation
#if canImport(UIKit)
import UIKit
#endif

/// Finishes work after the app left the screen. Why not SwiftUI alone: only UIKit asks the system for that time. The
/// time ends with the work, or earlier when the system wants it back.
enum BackgroundWork {
    static func run(_ work: @escaping @Sendable () async -> Void) async {
        #if canImport(UIKit)
        let grant = Grant()
        grant.id = UIApplication.shared.beginBackgroundTask(withName: "Leaving") { grant.end() }
        await work()
        grant.end()
        #else
        await work()
        #endif
    }

    #if canImport(UIKit)
    private final class Grant {
        var id = UIBackgroundTaskIdentifier.invalid
        func end() {
            guard id != .invalid else { return }
            UIApplication.shared.endBackgroundTask(id)
            id = .invalid
        }
    }
    #endif
}
