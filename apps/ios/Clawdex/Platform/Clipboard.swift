import Foundation
#if canImport(UIKit) && !LINUX_TYPECHECK
import UIKit
#endif

/// Writes to the system pasteboard. Why not SwiftUI alone: SwiftUI can read the pasteboard (`PasteButton`) but not write it.
enum Clipboard {
    /// Copies plain text. Every Copy action in the app goes through here.
    static func copy(_ text: String) {
        #if canImport(UIKit) && !LINUX_TYPECHECK
        UIPasteboard.general.string = text
        #endif
    }
}
