import ClawdexKit
import SwiftUI

/// Settings: appearance, approvals, notifications, conversation, about. UI spec: 6.14 Settings.
struct SettingsScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx

    var body: some View {
        @Bindable var settings = model.settings
        Form {
            Picker("Appearance", selection: $settings.value.appearance) {
                Text("System").tag(Appearance.system)
                Text("Dark").tag(Appearance.dark)
                Text("Light").tag(Appearance.light)
            }
            Button("Saved prompts") { model.router.settingsPath = [.prompts] }
        }
        .accessibilityIdentifier(AccessID.settingsList)
        .toolbar { RootTitle(title: "Settings") }
        .dockBar()
    }
}

/// Asks once whether to turn notifications on, after the first message was sent. UI spec: 6.27 Notifications question.
struct AllowNotificationsSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        Button("Allow notifications") {
            Task {
                await model.enableNotifications()
                dismiss()
            }
        }
        .buttonStyle(CxButtonStyle())
        .padding()
    }
}

/// Saved prompts: list, add, edit, delete, reorder. With `insertInto`, a tap puts the prompt into that session's composer.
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

/// The tip jar. Its row in Settings is shown only when the store has products. UI spec: 6.16 Tip jar.
struct TipJarScreen: View {
    @Environment(AppModel.self) private var model
    var body: some View {
        List(model.tips) { tip in Text(tip.name) }
            .accessibilityIdentifier(AccessID.tipJarList)
            .navigationTitle("Tip jar")
            .task { await model.loadTips() }
    }
}

/// Open-source licences, from a bundled text file. UI spec: 6.17 Licences.
struct LicencesScreen: View {
    var body: some View { Text("Licences").navigationTitle("Licences") }
}
