import ClawdexKit
import SwiftUI

/// The Computers tab: one card per computer and "Add a computer". With one computer it opens that computer.
/// UI spec: 6.9 Computers.
struct ComputersScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        List(model.computers) { store in
            Button(store.computer.name) { model.router.computersPath = [.computer(store.id)] }
        }
        .accessibilityIdentifier(AccessID.computersList)
        .overlay {
            if model.computers.isEmpty {
                EmptyState(title: "No computer paired", message: "Clawdex runs agents on your own computer.") {
                    Button("Scan QR code", systemImage: "qrcode.viewfinder") { model.router.present(.pairing(.scan)) }.buttonStyle(CxButtonStyle())
                    Button("Enter the address by hand") { model.router.present(.pairing(.manual)) }.buttonStyle(CxButtonStyle(kind: .secondary))
                }
            }
        }
        .toolbar { RootTitle(title: "Computers") }
        .dockBar()
    }
}

/// One computer: connection, address, bridge, agents with their state and one control each, projects.
/// UI spec: 6.10 Computer.
struct ComputerDetailScreen: View {
    let store: ComputerStore

    var body: some View {
        List(store.agents) { agent in Text(agent.name) }
            .accessibilityIdentifier(AccessID.computerDetail)
            .dockBar()
            .navigationTitle(store.computer.name)
            .toolbarTitleDisplayMode(.inline)
    }
}

/// Pairing: the scanner or the by-hand form, then the card that names the computer, then the result.
/// UI spec: 6.11 Pairing. Machine: `PairingFlow` in the package.
struct PairingScreen: View {
    let entry: PairingEntry
    @Environment(AppModel.self) private var model
    @State private var flow: PairingFlow?

    var body: some View {
        Text("Pair a computer")
            .accessibilityIdentifier(AccessID.pairingCard)
            .task {
                let flow = model.pairing()
                if case .offer(let offer) = entry { flow.received(offer) }
                self.flow = flow
            }
    }
}

/// Sign in to an agent: a page and a code when the phone can finish it (`store.signIn(for:)`), else the command to run
/// on the computer. UI spec: 6.12 Sign in.
struct SignInSheet: View {
    let store: ComputerStore
    let agent: AgentID
    var body: some View { Text(store.signIn(for: agent)?.title ?? "Sign in").accessibilityIdentifier(AccessID.signInSheet) }
}

/// Why an agent cannot be used: the bridge's sentence, its last output, and the fix (a command to copy, Restart, Sign in).
/// UI spec: 6.10 Computer, "Agent problem".
struct AgentProblemSheet: View {
    let store: ComputerStore
    let agent: AgentID
    var body: some View { Text(store.agent(agent)?.problem?.message ?? "This agent is ready.") }
}

/// Update or restart the bridge: the steps and their progress. UI spec: 6.13 Bridge update.
struct BridgeUpdateSheet: View {
    let store: ComputerStore
    var body: some View { Text("Update the bridge").accessibilityIdentifier(AccessID.bridgeUpdateSheet) }
}

/// Web servers on the computer that can be opened in Safari, and a field for another local address.
/// UI spec: 6.21 Web preview.
struct PreviewSheet: View {
    let store: ComputerStore
    var body: some View {
        List(store.previews) { preview in Text(preview.name) }
            .accessibilityIdentifier(AccessID.previewSheet)
            .task { await store.findPreviews() }
    }
}
