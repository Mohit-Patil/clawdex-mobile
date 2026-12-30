import SwiftUI
#if canImport(Accessibility)
import Accessibility
#endif

/// Speaks a sentence with VoiceOver when something changed that the person did not touch. Silent without VoiceOver.
enum Announce {
    static func say(_ text: String) {
        #if canImport(Accessibility)
        AccessibilityNotification.Announcement(text).post()
        #endif
    }
}
