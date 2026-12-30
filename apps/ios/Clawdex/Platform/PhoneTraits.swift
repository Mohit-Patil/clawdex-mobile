#if canImport(UIKit)
import UIKit
#endif

/// Two things about the phone that SwiftUI does not offer.
enum PhoneTraits {
    /// The name a computer lists this device under.
    static var deviceName: String {
        #if canImport(UIKit)
        UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"
        #else
        "iPhone"
        #endif
    }

    /// Text fields keep quotes and dashes as they are typed: commands and code break with typographic ones.
    /// Each field is told when typing begins. `appearance()` does not take these settings: the app would end.
    @MainActor static func keepTypedPunctuation() {
        #if canImport(UIKit)
        let center = NotificationCenter.default
        center.addObserver(forName: UITextView.textDidBeginEditingNotification, object: nil, queue: .main) { note in
            nonisolated(unsafe) let sender = note.object // it is called on the main thread
            MainActor.assumeIsolated {
                guard let view = sender as? UITextView, view.smartQuotesType != .no else { return }
                view.smartQuotesType = .no
                view.smartDashesType = .no
                view.reloadInputViews()
            }
        }
        center.addObserver(forName: UITextField.textDidBeginEditingNotification, object: nil, queue: .main) { note in
            nonisolated(unsafe) let sender = note.object // it is called on the main thread
            MainActor.assumeIsolated {
                guard let field = sender as? UITextField, field.smartQuotesType != .no else { return }
                field.smartQuotesType = .no
                field.smartDashesType = .no
                field.reloadInputViews()
            }
        }
        #endif
    }
}
