import ClawdexKit
import SwiftUI

/// The archived sessions of every computer, with Unarchive and Delete. UI spec: 6.20 Archived sessions.
struct ArchivedScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        let rows = HomeRules.archived(model.archived ?? []) { model.computer($0.ref.computer)?.agent($0.summary.agentID) }
        let offline = model.computers.filter { !$0.isOnline }
        List {
            ForEach(rows) { row in
                Button { model.router.open(row.ref) } label: { SessionRowView(row: row) }
                    .buttonStyle(ListRowButtonStyle())
                    .overlay(alignment: .bottom) { if row.id != rows.last?.id { cx.separator.frame(height: 0.5).padding(.leading, 60) } }
                    .sessionActions(for: row, archived: true) { Task { await model.loadArchived() } }
                    .listRowInsets(EdgeInsets())
                    .listRowSeparator(.hidden)
                    .listRowBackground(Color.clear)
            }
            if !rows.isEmpty { notes(offline).listRowSeparator(.hidden).listRowBackground(Color.clear) }
        }
        .listStyle(.plain)
        .environment(\.defaultMinListRowHeight, 0)
        .accessibilityIdentifier(AccessID.archivedList)
        .overlay {
            if model.archived == nil {
                CxRing().frame(width: 20, height: 20)
            } else if rows.isEmpty {
                EmptyState(title: "Nothing archived", message: "Archived sessions are kept here.") { notes(offline) }
            }
        }
        .showsRefusedActions()
        .cxScreenList()
        .navigationTitle("Archived")
        .toolbarTitleDisplayMode(.inline)
        .task { await model.loadArchived() }
        .refreshable { await model.loadArchived() }
    }

    private func notes(_ offline: [ComputerStore]) -> some View {
        ForEach(offline) { Text(verbatim: HomeRules.notListed($0.computer.name)).font(CxFont.label).foregroundStyle(cx.textMuted) }
    }
}
