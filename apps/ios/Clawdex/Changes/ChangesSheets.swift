import ClawdexKit
import SwiftUI

/// The commit sheet: message, the files with check circles, Commit and Commit and push. UI spec: 6.5 Commit sheet.
struct CommitSheet: View {
    let store: ChangesStore
    @State private var message = ""
    /// The checked files. Nil until the list was read.
    @State private var checked: Set<String>?
    /// The commit on its way, and whether it pushes.
    @State private var isPushing: Bool?
    @State private var wasRefused = false
    @State private var asksToPush = false
    @State private var asksToClose = false
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.isLargeText) private var isLargeText
    @Environment(\.cx) private var cx

    var body: some View {
        let git = model.feed(store.ref)?.git, isOnline = model.computer(store.ref.computer)?.isOnline ?? false
        let paths = store.files.map(\.id).filter { checked?.contains($0) ?? false }
        let isWhole = paths.count == store.files.count
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.x16) {
                    GroupedCard { branchRow(git) }
                    TextField("Describe the change", text: $message, axis: .vertical).lineLimit(3...8).font(CxFont.body)
                        .padding(.vertical, Space.x12).padding(.horizontal, Space.x14)
                        .background(cx.bgRaised, in: .rect(cornerRadius: Radius.field)).padding(.horizontal, Space.page)
                    if store.files.isEmpty {
                        empty
                    } else {
                        GroupedCard {
                            LazyVStack(spacing: 0) {
                                ForEach(store.files) { file in
                                    if file.id != store.files.first?.id { Rectangle().fill(cx.separator).frame(height: 0.5).padding(.leading, 46) }
                                    row(file.file)
                                }
                            }
                        }
                    }
                    if let git, let line = Wording.cutFiles(git) { Text(line).font(CxFont.label).foregroundStyle(cx.textMuted).padding(.horizontal, 30) }
                }
                .padding(.vertical, Space.x16)
                .disabled(isPushing != nil)
            }
            .scrollDismissesKeyboard(.interactively)
            .accessibilityIdentifier(AccessID.commitSheet)
            .safeAreaBar(edge: .bottom) {
                VStack(alignment: .leading, spacing: Space.x10) {
                    if wasRefused, let words = store.lastFailure { GitWords(words: words) }
                    if !isOnline { Text("Reconnect to commit.").font(CxFont.label).foregroundStyle(cx.textSecondary) }
                    let layout = isLargeText ? AnyLayout(VStackLayout(spacing: Space.x8)) : AnyLayout(HStackLayout(spacing: Space.x8))
                    layout {
                        if let git, git.hasRemote, !git.isDetached {
                            Button { asksToPush = true } label: { label("Commit and push", isWorking: isPushing == true) }.buttonStyle(CxButtonStyle(kind: .secondary))
                        }
                        Button { commit(paths, push: false) } label: { label("Commit", isWorking: isPushing == false) }.buttonStyle(CxButtonStyle())
                    }
                    .disabled(paths.isEmpty || message.allSatisfy(\.isWhitespace) || !isOnline || isPushing != nil || !store.canCommit)
                }
                .padding(.horizontal, Space.page)
                .padding(.vertical, Space.x8)
            }
            .background(cx.bgSheet)
            .navigationTitle("Commit \(Wording.count(isWhole ? max(git?.total ?? 0, paths.count) : paths.count, "file"))")
            .toolbarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { Button("Close", systemImage: "xmark") { if message.isEmpty { dismiss() } else { asksToClose = true } }.disabled(isPushing != nil) }
            }
        }
        .presentationDetents([.medium, .large])
        .interactiveDismissDisabled(!message.isEmpty || isPushing != nil)
        .confirmationDialog("Discard what you typed?", isPresented: $asksToClose, titleVisibility: .visible) {
            Button("Discard", role: .destructive) { dismiss() }
            Button("Keep editing", role: .cancel) {}
        }
        .alert("Commit and push to the remote?", isPresented: $asksToPush) {
            Button("Commit and push") { commit(paths, push: true) }
            Button("Cancel", role: .cancel) {}
        }
        .task {
            // Opened from a thread, the list may never have been read, or long ago.
            if store.load == .loaded { await store.follow(model.feed(store.ref)?.git) } else { await store.reload() }
            guard checked == nil else { return }
            let staged = store.files.filter(\.file.isStaged)
            checked = Set((staged.isEmpty ? store.files : staged).map(\.id))
        }
    }

    private func commit(_ paths: [String], push: Bool) {
        isPushing = push
        Task {
            await store.commit(message: message.trimmingCharacters(in: .whitespacesAndNewlines), paths: paths, push: push)
            isPushing = nil
            // A commit that worked is done, also when Git then refused to push: Changes says both.
            if store.lastFailure == nil || store.lastResult != nil { dismiss() } else { wasRefused = true }
        }
    }

    private func label(_ words: String, isWorking: Bool) -> some View {
        Text(verbatim: words).lineLimit(1).minimumScaleFactor(0.8).opacity(isWorking ? 0 : 1).overlay { if isWorking { CxRing().frame(width: 18, height: 18) } }
            .accessibilityLabel(Text(verbatim: isWorking ? "\(words), working" : words))
    }

    private func branchRow(_ git: ChangeSet?) -> some View {
        Button { model.router.present(.branches(store.ref)) } label: {
            HStack(spacing: Space.x10) {
                Image(systemName: "arrow.triangle.branch").font(CxFont.body).foregroundStyle(cx.textMuted).accessibilityLabel("Branch")
                Text(verbatim: git?.branch ?? store.branch ?? "No branch").cxMonoSmall(.medium).foregroundStyle(cx.textPrimary).lineLimit(isLargeText ? nil : 1).truncationMode(.middle)
                Spacer(minLength: Space.x8)
                Image(systemName: "chevron.right").font(CxFont.label.weight(.semibold)).foregroundStyle(cx.textFaint).accessibilityHidden(true)
            }
            .padding(.horizontal, Space.x14)
            .frame(minHeight: 52)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens the branches")
    }

    private func row(_ file: ChangedFile) -> some View {
        let isOn = checked?.contains(file.id) ?? false
        return Button {
            if isOn { checked?.remove(file.id) } else { checked?.insert(file.id) }
        } label: {
            HStack(spacing: Space.x8) {
                CheckCircle(isOn: isOn)
                LetterBadge(change: file.change)
                VStack(alignment: .leading, spacing: Space.x2) {
                    PathText(path: file.path, weight: .regular)
                    if isLargeText { CountPair(additions: file.additions, deletions: file.deletions) }
                }
                Spacer(minLength: Space.x4)
                if !isLargeText { CountPair(additions: file.additions, deletions: file.deletions).fixedSize() }
            }
            .padding(.horizontal, Space.x14)
            .frame(minHeight: 44)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }

    @ViewBuilder private var empty: some View {
        switch store.load {
        case .idle, .loading: CxRing().frame(width: 22, height: 22).frame(maxWidth: .infinity, minHeight: 88)
        case .loaded: Text("No changes").font(CxFont.label).foregroundStyle(cx.textMuted).frame(maxWidth: .infinity, minHeight: 88)
        case .failed(let sentence): Text(verbatim: sentence).font(CxFont.label).foregroundStyle(cx.failed).padding(.horizontal, 30)
        }
    }
}

/// The branch list with search. UI spec: 6.6 Branch sheet.
struct BranchSheet: View {
    let feed: SessionFeed
    @State private var search = ""
    /// The computer answered, or did not.
    @State private var hasAsked = false
    /// The branch on its way.
    @State private var chosen: String?
    @State private var wasRefused = false
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.cx) private var cx

    var body: some View {
        let changes = model.changes(feed.ref, scope: .uncommitted)
        let query = search.trimmingCharacters(in: .whitespaces)
        let found = (feed.branches?.branches ?? []).filter { query.isEmpty || $0.localizedCaseInsensitiveContains(query) }
        NavigationStack {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if wasRefused, let words = changes.lastFailure { GitWords(words: words).padding(.horizontal, Space.page).padding(.bottom, Space.x12) }
                    CxTextField(placeholder: "Search branches", text: $search).autocorrectionDisabled().textInputAutocapitalization(.never)
                        .padding(.horizontal, Space.page).padding(.bottom, Space.x8)
                    if !feed.isOnline { note("Reconnect to switch branches.") }
                    if feed.branches == nil {
                        if hasAsked {
                            note("The branches could not be read.")
                            Button("Try again") { Task { await load() } }.buttonStyle(.plain).font(CxFont.label).foregroundStyle(cx.accent).frame(minHeight: 44).padding(.horizontal, Space.page)
                        } else {
                            CxRing().frame(width: 22, height: 22).frame(maxWidth: .infinity, minHeight: 88)
                        }
                    } else if found.isEmpty {
                        note("No branch matches.")
                    }
                    ForEach(found, id: \.self) { row($0, in: changes) }
                    if feed.branches?.isTruncated == true { note("Not every branch is in this list.") }
                }
                .padding(.vertical, Space.x12)
            }
            .scrollDismissesKeyboard(.interactively)
            .accessibilityIdentifier(AccessID.branchesSheet)
            .background(cx.bgSheet)
            .navigationTitle("Branches")
            .toolbarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarLeading) { Button("Close", systemImage: "xmark") { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
        .task { await load() }
    }

    private func load() async {
        hasAsked = false
        await feed.loadBranches()
        hasAsked = true
    }

    private func note(_ words: String) -> some View {
        Text(verbatim: words).font(CxFont.label).foregroundStyle(cx.textMuted).padding(.horizontal, Space.page).padding(.vertical, Space.x8)
    }

    private func row(_ name: String, in changes: ChangesStore) -> some View {
        let isCurrent = name == feed.branches?.current
        return Button {
            if isCurrent { return dismiss() }
            chosen = name
            Task {
                await changes.switchBranch(name)
                chosen = nil
                if changes.lastFailure == nil { dismiss() } else { wasRefused = true }
            }
        } label: {
            HStack(spacing: Space.x8) {
                Text(verbatim: name).cxMonoSmall().foregroundStyle(cx.textPrimary).lineLimit(2).truncationMode(.middle).multilineTextAlignment(.leading)
                if ChangesRules.isRemote(name, upstream: feed.git?.upstream) { Tag(text: "remote").fixedSize() }
                Spacer(minLength: Space.x8)
                if chosen == name {
                    CxRing().frame(width: 18, height: 18)
                } else if isCurrent {
                    Image(systemName: "checkmark").font(CxFont.choiceStrong).foregroundStyle(cx.accent).accessibilityHidden(true)
                }
            }
            .padding(.horizontal, Space.page)
            .frame(minHeight: 44)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .disabled(!feed.isOnline || chosen != nil)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isCurrent ? .isSelected : [])
    }
}
