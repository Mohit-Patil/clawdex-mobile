import ClawdexKit
import SwiftUI

extension View {
    /// What a person can do to a session from its row (UI spec 5.7): the leading and the trailing swipe, the
    /// long-press menu, the alert that renames and the question before Delete. For the row's button in a list.
    /// `archived`: a row of the Archived list, which offers Unarchive and Delete. `changed`: the computer did it.
    func sessionActions(for row: HomeRow, archived: Bool = false, changed: @escaping () -> Void = {}) -> some View {
        modifier(SessionRowActions(row: row, isArchived: archived, changed: changed))
    }

    /// For a list of session rows: what a computer refused shows at its top for 4 s (UI spec 5.9).
    func showsRefusedActions() -> some View { modifier(RefusedActions()) }
}

private struct RefusedKey: EnvironmentKey {
    static let defaultValue: @MainActor (String) -> Void = { _ in }
}

private extension EnvironmentValues {
    /// Takes the sentence of a refused action. Set by `showsRefusedActions`.
    var sessionActionRefused: @MainActor (String) -> Void {
        get { self[RefusedKey.self] }
        set { self[RefusedKey.self] = newValue }
    }
}

private struct RefusedActions: ViewModifier {
    @State private var sentence: String?

    func body(content: Content) -> some View {
        content
            .environment(\.sessionActionRefused) { text in
                sentence = text
                Announce.say(text)
            }
            .overlay(alignment: .top) {
                if let sentence {
                    BannerBar(symbol: "exclamationmark.triangle.fill", tone: .failed, title: sentence).padding(.horizontal, Space.floating).padding(.top, Space.x4)
                }
            }
            .task(id: sentence) {
                guard sentence != nil else { return }
                try? await Task.sleep(for: .seconds(4))
                if !Task.isCancelled { sentence = nil }
            }
    }
}

struct SessionRowActions: ViewModifier {
    let row: HomeRow
    let isArchived: Bool
    let changed: () -> Void
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.sessionActionRefused) private var refused
    @State private var isRenaming = false
    @State private var title = ""
    @State private var asksToDelete = false

    func body(content: Content) -> some View {
        // A session that waits to be created is not on the computer yet: its message has the actions, in the thread.
        if let store = model.computer(row.ref.computer), !store.pending.contains(where: { $0.id == row.ref.session }) {
            actions(on: content, store)
        } else {
            content
        }
    }

    private func actions(on content: Content, _ store: ComputerStore) -> some View {
        content
            .swipeActions(edge: .leading, allowsFullSwipe: true) {
                if !isArchived { pin.tint(cx.textMuted) }
            }
            .swipeActions(edge: .trailing, allowsFullSwipe: !isBusy) {
                archive(store).tint(cx.textMuted)
                // No destructive role: the list would take the row away before the question is answered.
                if row.canDelete { Button("Delete", systemImage: "trash") { asksToDelete = true }.tint(cx.failed) }
            }
            .contextMenu {
                if !isArchived {
                    Button("Rename", systemImage: "pencil") {
                        title = row.title
                        isRenaming = true
                    }
                    pin
                    if row.slot == .done || row.slot == .failed {
                        Button("Mark as seen", systemImage: "checkmark.circle") { Task { await store.markSeen([row.ref.session]) } }
                    }
                }
                archive(store)
                if row.canDelete { Button("Delete", systemImage: "trash", role: .destructive) { asksToDelete = true } }
            }
            .alert("Rename session", isPresented: $isRenaming) {
                TextField("Title", text: $title)
                Button("Rename") {
                    let name = title.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !name.isEmpty, name != row.title { finish { await store.changeSession(row.ref.session, .rename(name)) } }
                }
                Button("Cancel", role: .cancel) {}
            }
            .confirmationDialog("Delete this session?", isPresented: $asksToDelete, titleVisibility: .visible) {
                Button("Delete", role: .destructive) { finish { await store.deleteSession(row.ref.session) } }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text(HomeRules.deletes(on: store.computer.name, unsent: model.outbox.waiting(for: row.ref).count))
            }
    }

    /// Needs the person, or is running: a full swipe must not put it away.
    private var isBusy: Bool {
        switch row.slot {
        case .approve, .answer, .running: true
        default: false
        }
    }

    private var pin: some View {
        Button(row.isPinned ? "Unpin" : "Pin", systemImage: row.isPinned ? "pin.slash" : "pin") { model.pins.toggle(row.ref) }
    }

    private func archive(_ store: ComputerStore) -> some View {
        Button(isArchived ? "Unarchive" : "Archive", systemImage: "archivebox") { finish { await store.changeSession(row.ref.session, .archive(!isArchived)) } }
    }

    private func finish(_ action: @escaping () async -> String?) {
        Task { if let refusal = await action() { refused(refusal) } else { changed() } }
    }
}

/// One session row. One VoiceOver element: title, status, agent, project, context, computer.
struct SessionRowView: View {
    let row: HomeRow
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText
    @Environment(\.shellLayout) private var layout

    var body: some View {
        HStack(alignment: .top, spacing: Space.x12) {
            AgentTile(badge: row.badge, stale: row.isStale)
            VStack(alignment: .leading, spacing: Space.x2) {
                if largeText {
                    // At the accessibility sizes every part has its own line.
                    title.lineLimit(2)
                    StatusLabel(slot: row.slot)
                    project
                    if !row.context.isEmpty { context.lineLimit(2) }
                    computer
                } else {
                    HStack(alignment: .firstTextBaseline, spacing: Space.x10) {
                        title.lineLimit(1)
                        Spacer(minLength: 0)
                        StatusLabel(slot: row.slot)
                    }
                    HStack(spacing: Space.x6) {
                        project
                        if !row.context.isEmpty {
                            Circle().fill(cx.textFaint).frame(width: 2.5, height: 2.5)
                            context.lineLimit(1)
                        }
                        Spacer(minLength: 0)
                        computer.fixedSize()
                    }
                }
            }
        }
        .padding(.vertical, layout == .phone ? Space.x10 : Space.x8)
        .padding(.horizontal, Space.page)
        .frame(maxWidth: .infinity, minHeight: layout == .phone ? 62 : 58, alignment: .leading)
        .contentShape(.rect)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: HomeRules.spoken(row, now: model.env.now(), calendar: model.env.calendar)))
    }

    private var title: some View {
        Text(verbatim: row.title).font(row.isEmphasised ? CxFont.rowStrong : CxFont.row).foregroundStyle(cx.textPrimary)
    }

    // The folder gives way after the context: it is what tells two sessions apart.
    private var project: some View {
        Text(verbatim: row.project).cxMonoSmall().foregroundStyle(cx.textSecondary).lineLimit(1).layoutPriority(1)
    }

    @ViewBuilder private var context: some View {
        if row.contextIsCode {
            Text(verbatim: row.context).cxMonoSmall().foregroundStyle(cx.textMuted)
        } else {
            Text(verbatim: row.context).font(CxFont.label).foregroundStyle(cx.textMuted)
        }
    }

    @ViewBuilder private var computer: some View {
        if let name = row.computerName {
            HStack(spacing: Space.x4) {
                Image(systemName: row.isStale ? "wifi.slash" : "desktopcomputer").imageScale(.small)
                Text(verbatim: name).lineLimit(1)
            }
            .font(CxFont.caption)
            .foregroundStyle(cx.textMuted)
        }
    }
}
