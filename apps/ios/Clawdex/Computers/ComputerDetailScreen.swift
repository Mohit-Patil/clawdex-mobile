import ClawdexKit
import SwiftUI

/// One computer: connection, address, bridge, agents with their state and one control each, projects.
/// UI spec: 6.10 Computer.
struct ComputerDetailScreen: View {
    let store: ComputerStore

    var body: some View {
        List(store.agents) { agent in Text(agent.name) }
            .cxScreenList()
            .accessibilityIdentifier(AccessID.computerDetail)
            .navigationTitle(store.computer.name)
            .toolbarTitleDisplayMode(.inline)
    }
}

/// Why an agent cannot be used: the bridge's sentence, its last output, and the fix (a command to copy, Restart, Sign in).
/// UI spec: 6.10 Computer, "Agent problem".
struct AgentProblemSheet: View {
    let store: ComputerStore
    let agent: AgentID
    var body: some View { Text(store.agent(agent)?.problem?.message ?? "This agent is ready.") }
}
