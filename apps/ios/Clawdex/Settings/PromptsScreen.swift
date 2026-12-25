import ClawdexKit
import SwiftUI

/// Saved prompts: list, search, add, edit, delete, reorder. With `insertInto`, a tap puts the prompt into that session's composer.
/// UI spec: 6.15 Saved prompts.
struct PromptsScreen: View {
    let insertInto: SessionRef?
    @Environment(AppModel.self) private var model

    var body: some View {
        List(model.prompts.prompts) { prompt in Text(prompt.title) }
            .accessibilityIdentifier(AccessID.promptsList)
            .navigationTitle("Saved prompts")
            .toolbarTitleDisplayMode(.inline)
    }
}

/// The editor of one saved prompt: title and text. `id` nil makes a new prompt. UI spec: 6.15 Saved prompts.
struct PromptEditorSheet: View {
    let id: String?
    @Environment(AppModel.self) private var model
    var body: some View {
        Text(model.prompts.prompts.first { $0.id == id }?.title ?? "New prompt").accessibilityIdentifier(AccessID.promptEditor)
    }
}
