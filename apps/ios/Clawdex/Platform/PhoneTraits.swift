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
    static func keepTypedPunctuation() {
        #if canImport(UIKit)
        UITextView.appearance().smartQuotesType = .no
        UITextView.appearance().smartDashesType = .no
        UITextField.appearance().smartQuotesType = .no
        UITextField.appearance().smartDashesType = .no
        #endif
    }
}
