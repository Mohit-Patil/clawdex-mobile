import ClawdexKit
import SwiftUI

/// Saved prompts: list, search, add, edit, delete, reorder. With `insertInto`, a tap puts the prompt into that session's composer.
/// UI spec: 6.15 Saved prompts.
struct PromptsScreen: View {
    let insertInto: SessionRef?
    /// New session, whose composer belongs to no session yet, pushes this screen and takes the chosen prompt itself.
    var insert: ((SavedPrompt) -> Void)?
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @State private var search = ""
    @State private var asked: SavedPrompt?

    var body: some View {
        let all = model.prompts.prompts, starters = Set(model.prompts.starters.map(\.id))
        let found = search.isEmpty ? all : all.filter { "\($0.title)\n\($0.text)".localizedStandardContains(search) }
        List {
            ForEach(found) { prompt in
                Button { choose(prompt) } label: { row(prompt, isStarter: starters.contains(prompt.id)) }
                    .buttonStyle(.plain)
                    .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                        Button("Delete", systemImage: "trash") { asked = prompt }.tint(cx.failed)
                        if inserts { Button("Edit", systemImage: "pencil") { model.router.present(.promptEditor(prompt.id)) }.tint(cx.textMuted) }
                    }
                    .listRowBackground(cx.bgCard)
                    .listRowSeparatorTint(cx.separator)
            }
            // The list names the gap a row is dropped into; the store the place it then has.
            .onMove { from, to in if let from = from.first { model.prompts.move(from: from, to: to > from ? to - 1 : to) } }
            .moveDisabled(!search.isEmpty)
        }
        .listStyle(.insetGrouped)
        .accessibilityIdentifier(AccessID.promptsList)
        .overlay {
            if all.isEmpty {
                EmptyState(title: "No saved prompts", message: "Save prompts you reuse often, then insert them with one tap.") {
                    Button("New prompt") { model.router.present(.promptEditor(nil)) }.buttonStyle(CxButtonStyle(small: true))
                }
            } else if found.isEmpty {
                Text("No prompts match.").font(CxFont.label).foregroundStyle(cx.textMuted)
            }
        }
        .cxScreenList()
        .searchable(text: $search, prompt: "Search prompts")
        .navigationTitle(!inserts ? "Saved prompts" : "Insert a prompt")
        .toolbarTitleDisplayMode(.inline)
        .toolbar {
            if isSheet {
                ToolbarItem(placement: .topBarLeading) { Button("Close", systemImage: "xmark") { model.router.dismissSheet() } }
            }
            ToolbarItemGroup(placement: .topBarTrailing) {
                if !inserts, all.count > 1 { EditButton() }
                Button("New prompt", systemImage: "plus") { model.router.present(.promptEditor(nil)) }
            }
        }
        .confirmationDialog("Delete this prompt?", isPresented: Binding(get: { asked != nil }, set: { if !$0 { asked = nil } }), titleVisibility: .visible, presenting: asked) { prompt in
            Button("Delete", role: .destructive) { model.prompts.delete(prompt.id) }
            Button("Cancel", role: .cancel) {}
        }
    }

    private var inserts: Bool { insertInto != nil || insert != nil }
    /// Opened over a composer, and not from Settings.
    private var isSheet: Bool { model.router.sheets.contains { if case .prompts = $0 { true } else { false } } }

    private func choose(_ prompt: SavedPrompt) {
        if let insert { return insert(prompt) }
        guard let insertInto else { return model.router.present(.promptEditor(prompt.id)) }
        if let composer = model.feed(insertInto)?.composer { composer.text = composer.text.isEmpty ? prompt.text : composer.text + "\n" + prompt.text }
        model.router.dismissSheet()
    }

    private func row(_ prompt: SavedPrompt, isStarter: Bool) -> some View {
        VStack(alignment: .leading, spacing: Space.x2) {
            HStack(spacing: Space.x8) {
                Text(verbatim: prompt.title).font(CxFont.row).foregroundStyle(cx.textPrimary).lineLimit(1)
                Spacer(minLength: 0)
                if isStarter { Tag(text: "Start with").fixedSize() }
            }
            Text(verbatim: prompt.text).font(CxFont.label).foregroundStyle(cx.textMuted).lineLimit(2).multilineTextAlignment(.leading)
        }
        .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

/// The editor of one saved prompt: title and text. `id` nil makes a new prompt. UI spec: 6.15 Saved prompts.
struct PromptEditorSheet: View {
    let id: String?
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.cx) private var cx
    @State private var title = ""
    @State private var text = ""
    @State private var asksToDiscard = false
    @FocusState private var isWriting: Bool

    var body: some View {
        let old = model.prompts.prompts.first { $0.id == id }
        let isChanged = title != (old?.title ?? "") || text != (old?.text ?? "")
        let prompt = PromptRules.prompt(id: id ?? model.env.newID(), title: title, text: text)
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.x8) {
                    label("Title")
                    CxTextField(placeholder: "", text: $title).accessibilityLabel("Title")
                    label("Prompt").padding(.top, Space.x12)
                    TextField("", text: $text, axis: .vertical)
                        .lineLimit(5...)
                        .font(CxFont.body)
                        .foregroundStyle(cx.textPrimary)
                        .focused($isWriting)
                        .padding(Space.x14)
                        .background(cx.bgRaised, in: .rect(cornerRadius: Radius.field))
                        .accessibilityLabel("Prompt")
                }
                .padding(Space.page)
            }
            .accessibilityIdentifier(AccessID.promptEditor)
            .background(cx.bgSheet)
            .safeAreaBar(edge: .bottom) {
                Button("Save") {
                    if let prompt { model.prompts.save(prompt) }
                    dismiss()
                }
                .buttonStyle(CxButtonStyle())
                .disabled(prompt == nil)
                .padding(.horizontal, Space.page)
                .padding(.bottom, Space.x8)
            }
            .navigationTitle(old == nil ? "New prompt" : "Edit prompt")
            .toolbarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Close", systemImage: "xmark") { if isChanged { asksToDiscard = true } else { dismiss() } }
                        .confirmationDialog("Discard what you typed?", isPresented: $asksToDiscard, titleVisibility: .visible) {
                            Button("Discard", role: .destructive) { dismiss() }
                            Button("Keep editing", role: .cancel) {}
                        }
                }
            }
        }
        .presentationBackground(cx.bgSheet)
        .interactiveDismissDisabled(isChanged)
        .onAppear {
            title = old?.title ?? ""
            text = old?.text ?? ""
            if old == nil { isWriting = true }
        }
        .onChange(of: title) { if title.count > PromptRules.titleLength { title = String(title.prefix(PromptRules.titleLength)) } }
        .onChange(of: text) { if text.count > PromptRules.textLength { text = String(text.prefix(PromptRules.textLength)) } }
    }

    private func label(_ text: String) -> some View { Text(text).font(CxFont.labelStrong).foregroundStyle(cx.textMuted).padding(.horizontal, Space.x14) }
}
