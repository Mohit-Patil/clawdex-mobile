import SwiftUI

extension View {
    /// Asks for an App Store rating when `due` turns true (`AppModel.reviewDue`, rule in `ReviewRules.isDue`).
    /// `asked` is called when the system was asked (`AppModel.reviewAsked()`), so it is never asked again.
    /// Why its own file: the review action comes from StoreKit, which the Linux stub does not have. The platform piece adds
    /// that branch behind `#if canImport(StoreKit) && !LINUX_TYPECHECK`; this body does nothing.
    func reviewPrompt(due: Bool, asked: @escaping () -> Void) -> some View {
        self
    }
}
