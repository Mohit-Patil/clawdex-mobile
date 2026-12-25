import ClawdexKit
import SwiftUI

/// Changes: every changed file as a section with its diff. Pushed over the thread on a phone and in two panes, the
/// inspector in three panes.
/// UI spec: 5.12 Diff and 6.4 Changes. Rules: `ChangesRules` in the package.
struct ChangesScreen: View {
    let store: ChangesStore
    /// The file to scroll to when the screen opens.
    let focus: String?
    @Environment(\.cx) private var cx

    var body: some View {
        // A List, because it recycles rows: a diff can have thousands of lines. Headers stick while their file scrolls.
        List {
            ForEach(store.files) { file in
                Section {
                    if !file.isFolded, case .loaded(let hunks) = file.body {
                        ForEach(Array(hunks.enumerated()), id: \.offset) { _, hunk in
                            ForEach(Array(hunk.lines.enumerated()), id: \.offset) { _, line in
                                DiffLineView(kind: line.kind, text: line.text)
                                    .listRowInsets(EdgeInsets())
                                    .listRowSeparator(.hidden)
                                    .listRowBackground(line.kind == .added ? cx.diffAddBg : line.kind == .removed ? cx.diffDelBg : cx.bgScreen)
                            }
                        }
                    }
                } header: {
                    HStack(spacing: Space.x8) {
                        LetterBadge(change: file.file.change)
                        Text(file.file.path).cxMonoSmall(.medium).foregroundStyle(cx.textPrimary).lineLimit(1).truncationMode(.head)
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, Space.page)
                    .frame(minHeight: 46)
                    .background(cx.bgScreen)
                    .listRowInsets(EdgeInsets())
                    .task { await store.loadFile(file.id) }
                }
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .environment(\.defaultMinListRowHeight, 1)
        .accessibilityIdentifier(AccessID.changesList)
        .overlay { if store.files.isEmpty && store.load == .loaded { EmptyState(title: "No changes", message: "The working tree is clean.") {} } }
        .background(cx.bgScreen)
        .navigationTitle("Changes")
        .toolbarTitleDisplayMode(.inline)
        .task { await store.reload() }
    }
}
