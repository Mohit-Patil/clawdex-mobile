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
                            .sessionActions(for: row)
                            .accessibilityIdentifier(AccessID.session(row.ref.session.rawValue))
                    }
                }
            }
        }
        .accessibilityIdentifier(AccessID.homeList)
        .overlay { if let empty = model.home.empty { HomeEmptyView(empty: empty) } }
        .background(layout == .phone ? cx.bgScreen : cx.bgSheet)
        .rootHeader("Sessions", sample: model.isSample) {
            Menu("Filter", systemImage: "line.3.horizontal.decrease") {
                Button("Mark all as seen", systemImage: "checkmark.circle") { Task { await model.markAllSeen() } }
            }
            .labelStyle(.iconOnly)
            .frame(minWidth: 44, minHeight: 44)
            .accessibilityIdentifier(AccessID.homeFilter)
            if layout != .phone {
                Button("New session", systemImage: "plus") { model.router.present(.newSession(computer: nil, cwd: nil, text: nil)) }
                    .labelStyle(.iconOnly)
                    .frame(minWidth: 44, minHeight: 44)
                    .accessibilityIdentifier(AccessID.dockNew)
            }
        }
        .safeAreaBar(edge: .bottom) { if layout != .phone { SidebarFoot() } }
        .dockBar()
    }
}

/// What home shows in place of an empty list (`HomeEmpty`). A computer that cannot be reached says so in its own
/// words and offers its own button; "New session" is offered only when a computer answered.
struct HomeEmptyView: View {
    let empty: HomeEmpty
    @Environment(AppModel.self) private var model

    var body: some View {
        switch empty {
        case .noResults:
            EmptyState(title: "No sessions match", message: "Nothing fits the search or the filter.") {
                Button("Clear") {
                    model.home.search = ""
                    model.home.filter = HomeFilter()
                }
                .buttonStyle(CxButtonStyle(kind: .secondary, small: true))
            }
        case .unreachable(let notice):
            let copy = Wording.link(notice.failure, computer: notice.computerName, retryIn: nil)
            EmptyState(title: copy.text, message: copy.detail ?? "Your sessions show here when \(notice.computerName) answers.") {
                if let label = copy.action.label {
                    Button(label) { model.act(on: notice) }.buttonStyle(CxButtonStyle(small: true))
                }
            }
        case .connecting:
            VStack(spacing: Space.x16) { ForEach(0..<6, id: \.self) { _ in Skeleton() } }
                .padding(Space.page)
                .frame(maxHeight: .infinity, alignment: .top)
        case .noSessions:
            EmptyState(title: "No sessions yet", message: "Start one here, or pick up one that you started in a terminal.") {
                Button("New session") { model.router.present(.newSession(computer: nil, cwd: nil, text: nil)) }.buttonStyle(CxButtonStyle(small: true))
            }
        }
    }
}
