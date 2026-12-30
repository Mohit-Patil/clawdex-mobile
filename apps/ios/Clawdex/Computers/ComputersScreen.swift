import ClawdexKit
import SwiftUI

/// The Computers tab: one card per computer and "Add a computer". With one computer it opens that computer.
/// UI spec: 6.9 Computers.
struct ComputersScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        ScrollView {
            if !model.computers.isEmpty {
                VStack(spacing: Space.x12) {
                    ForEach(model.computers) { store in
                        Button { model.router.computersPath = [.computer(store.id)] } label: { ComputerCard(store: store) }.buttonStyle(.plain)
                    }
                    Button("Add a computer") { model.router.present(.pairing(.scan)) }.buttonStyle(CxButtonStyle(kind: .secondary)).padding(.top, Space.x4)
                }
                .padding(.horizontal, Space.page)
                .padding(.vertical, Space.x12)
                .frame(maxWidth: 720)
                .frame(maxWidth: .infinity)
            }
        }
        .background(cx.bgScreen)
        .accessibilityIdentifier(AccessID.computersList)
        .overlay {
            if model.computers.isEmpty {
                EmptyState(title: "No computer paired", message: "Clawdex runs agents on your own computer.") {
                    Button("Scan QR code", systemImage: "qrcode.viewfinder") { model.router.present(.pairing(.scan)) }.buttonStyle(CxButtonStyle())
                    Button("Enter the address by hand") { model.router.present(.pairing(.manual)) }.buttonStyle(CxButtonStyle(kind: .secondary))
                }
            }
        }
        .rootHeader("Computers")
        .dockBar()
    }
}

/// A computer's name, its connection and its agents.
private struct ComputerCard: View {
    let store: ComputerStore
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: Space.x12) {
            VStack(alignment: .leading, spacing: Space.x8) {
                VStack(alignment: .leading, spacing: Space.x4) {
                    Text(store.computer.name).font(CxFont.headline).foregroundStyle(cx.textPrimary)
                    StateLine(state: model.state(of: store))
                }
                if !store.agents.isEmpty {
                    FlowLayout(spacing: Space.x6) {
                        ForEach(store.agents) { agent in
                            AgentTile(badge: agent.badge, side: 24, stale: !store.isOnline).overlay(alignment: .topTrailing) {
                                if !agent.isUsable { Circle().fill(cx.attention).frame(width: 8, height: 8).overlay(Circle().stroke(cx.bgCard, lineWidth: 1.5)).offset(x: 2, y: -2) }
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Chevron()
        }
        .padding(Space.x14)
        .background(cx.bgCard, in: .rect(cornerRadius: Radius.group))
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

/// A dot and the words for a computer's connection.
struct StateLine: View {
    let state: (text: String, tone: StateTone)
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: Space.x6) {
            Circle().fill(state.tone == .off ? Color.clear : cx.colour(state.tone)).stroke(cx.colour(state.tone), lineWidth: 1.5).frame(width: 7, height: 7).accessibilityHidden(true)
            Text(state.text).font(CxFont.label).foregroundStyle(state.tone == .attention || state.tone == .failed ? cx.colour(state.tone) : cx.textMuted).lineLimit(1)
        }
    }
}

extension Cx {
    func colour(_ tone: StateTone) -> Color {
        switch tone {
        case .good: self.done
        case .attention: self.attention
        case .failed: self.failed
        case .off: self.textMuted
        }
    }
}

extension AppModel {
    /// The state line of a computer.
    func state(of store: ComputerStore) -> (text: String, tone: StateTone) {
        ComputerRules.state(store.link, network: ComputerRules.current(store.computer)?.network, lastSeen: store.savedAt.map(clock))
    }
}
