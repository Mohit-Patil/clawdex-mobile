import ClawdexKit
import SwiftUI

/// Update or restart the bridge: the steps and their progress. For a bridge that cannot update itself: the command,
/// and "Check again" (`ComputerStore.retryNow`). UI spec: 6.13 Bridge update.
struct BridgeUpdateSheet: View {
    let store: ComputerStore
    var body: some View { Text("Update the bridge").accessibilityIdentifier(AccessID.bridgeUpdateSheet) }
}
