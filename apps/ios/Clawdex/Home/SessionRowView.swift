import ClawdexKit
import SwiftUI

extension View {
    /// What a person can do to a session from its row (UI spec 5.7): the leading and the trailing swipe, the
    /// long-press menu, the alert that renames and the question before Delete. For the row's button in a list.
    func sessionActions(for row: HomeRow) -> some View { modifier(SessionRowActions(row: row)) }
}

struct SessionRowActions: ViewModifier {
    let row: HomeRow
    @Environment(AppModel.self) private var model

    func body(content: Content) -> some View {
        // Seam body. The session row piece adds the swipes, the menu and the two questions.
        content
    }
}

/// One session row. One VoiceOver element: title, status, agent, project, context, computer.
struct SessionRowView: View {
    let row: HomeRow
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText

    var body: some View {
        HStack(alignment: .top, spacing: Space.x12) {
            AgentTile(badge: row.badge, stale: row.isStale)
            VStack(alignment: .leading, spacing: Space.x2) {
                if largeText {
                    // At the accessibility sizes every part has its own line: title, status, project, context.
                    Text(row.title).font(row.isEmphasised ? CxFont.rowStrong : CxFont.row).foregroundStyle(cx.textPrimary).lineLimit(2)
                    StatusLabel(slot: row.slot)
                    Text(row.project).cxMonoSmall().foregroundStyle(cx.textSecondary).lineLimit(1)
                    Text(row.context).font(CxFont.label).foregroundStyle(cx.textMuted).lineLimit(2)
                } else {
                    HStack(alignment: .firstTextBaseline, spacing: Space.x10) {
                        Text(row.title).font(row.isEmphasised ? CxFont.rowStrong : CxFont.row).foregroundStyle(cx.textPrimary).lineLimit(1)
                        Spacer(minLength: 0)
                        StatusLabel(slot: row.slot)
                    }
                    HStack(spacing: Space.x6) {
                        Text(row.project).cxMonoSmall().foregroundStyle(cx.textSecondary).lineLimit(1)
                        Text(row.context).font(CxFont.label).foregroundStyle(cx.textMuted).lineLimit(1)
                    }
                }
            }
        }
        .padding(.vertical, Space.x10)
        .padding(.horizontal, Space.page)
        .frame(minHeight: 62)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}
