import SwiftUI
#if canImport(StoreKit)
import StoreKit
#endif

extension View {
    /// Asks for an App Store rating when `due` turns true (`AppModel.reviewDue`, rule in `ReviewRules.isDue`).
    /// `asked` is called when the system was asked (`AppModel.reviewAsked()`), so it is never asked again.
    /// Why its own file: the review action comes from StoreKit.
    func reviewPrompt(due: Bool, asked: @escaping () -> Void) -> some View {
        #if canImport(StoreKit)
        modifier(ReviewPrompt(due: due, asked: asked))
        #else
        self
        #endif
    }
}

#if canImport(StoreKit)
private struct ReviewPrompt: ViewModifier {
    let due: Bool
    let asked: () -> Void
    @Environment(\.requestReview) private var requestReview

    func body(content: Content) -> some View {
        content.onChange(of: due, initial: true) { _, isDue in
            guard isDue else { return }
            requestReview()
            asked()
        }
    }
}
#endif
