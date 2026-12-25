import ClawdexKit
import SwiftUI

/// Home: the session list grouped by what needs the person. The root of the Sessions tab on a phone, the sidebar in panes.
/// UI spec: 6.1 Home, 5.7 Session row.
struct HomeScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.shellLayout) private var layout

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(model.home.sections) { section in
                    SectionHeader(title: section.title, count: section.rows.count)
                    ForEach(section.rows) { row in
                        Button { model.router.open(row.ref) } label: { SessionRowView(row: row) }
                            .buttonStyle(.plain)
                            .accessibilityIdentifier(AccessID.session(row.ref.session.rawValue))
                    }
                }
            }
        }
        .accessibilityIdentifier(AccessID.homeList)
        .overlay {
            if model.home.sections.isEmpty {
                EmptyState(title: "No sessions yet", message: "Start one here, or pick up one that you started in a terminal.") {
                    Button("New session") { model.router.present(.newSession(computer: nil, cwd: nil, text: nil)) }.buttonStyle(CxButtonStyle(small: true))
                }
            }
        }
        .background(layout == .phone ? cx.bgScreen : cx.bgSheet)
        .toolbar { RootTitle(title: "Sessions", sample: model.isSample) }
        .dockBar()
    }
}

/// One session row. One VoiceOver element: title, status, agent, project, context, computer.
struct SessionRowView: View {
    let row: HomeRow
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText

    var body: some View {
        HStack(alignment: .top, spacing: Space.x12) {
            AgentTile(agentID: row.agentID, monogram: row.monogram, stale: row.isStale)
            VStack(alignment: .leading, spacing: Space.x2) {
                HStack(alignment: .firstTextBaseline, spacing: Space.x10) {
                    Text(row.title).font(row.isEmphasised ? CxFont.rowStrong : CxFont.row).foregroundStyle(cx.textPrimary).lineLimit(largeText ? 2 : 1)
                    Spacer(minLength: 0)
                    if !largeText { StatusLabel(slot: row.slot) }
                }
                HStack(spacing: Space.x6) {
                    if largeText { StatusLabel(slot: row.slot) }
                    Text(row.project).cxMonoSmall().foregroundStyle(cx.textSecondary).lineLimit(1)
                    if !largeText { Text(row.context).font(CxFont.label).foregroundStyle(cx.textMuted).lineLimit(1) }
                }
                if largeText { Text(row.context).font(CxFont.label).foregroundStyle(cx.textMuted).lineLimit(1) }
            }
        }
        .padding(.vertical, Space.x10)
        .padding(.horizontal, Space.page)
        .frame(minHeight: 62)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

/// The archived sessions of every computer, with Unarchive and Delete. UI spec: 6.20 Archived sessions.
struct ArchivedScreen: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        List(model.archived ?? []) { row in Text(row.summary.displayTitle) }
            .accessibilityIdentifier(AccessID.archivedList)
            .navigationTitle("Archived")
            .toolbarTitleDisplayMode(.inline)
            .task { await model.loadArchived() }
    }
}
