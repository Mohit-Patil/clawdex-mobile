import ClawdexKit
import SwiftUI

/// Sign in to an agent: a page and a code when the phone can finish it (`store.signIn(for:)`), else the command to run
/// on the computer. UI spec: 6.12 Sign in.
struct SignInSheet: View {
    let store: ComputerStore
    let agent: AgentID
    var body: some View { Text(store.signIn(for: agent)?.title ?? "Sign in").accessibilityIdentifier(AccessID.signInSheet) }
}
