import ClawdexKit
import SwiftUI

/// The options sheet: the agent's own settings for this session (approvals, model, effort and the rest), drawn from
/// `feed.controls`. UI spec: 6.8 Options sheet.
struct OptionsSheet: View {
    let feed: SessionFeed
    @Environment(AppModel.self) private var model

    var body: some View {
        let computer = model.computer(feed.ref.computer)
        List {
            OptionGroups(controls: feed.controls, agentName: computer?.agent(feed.summary.agentID)?.name ?? "The agent",
                         computerName: computer?.computer.name ?? "the computer", isEnabled: feed.isOnline) { id, value in
                Task { await feed.change(.option(id: id, value: value)) }
            }
        }
        .accessibilityIdentifier(AccessID.optionsSheet)
    }
}

/// The agent's options as groups in their order (mode, model, effort, others), with the question before a full-access
/// choice. The options sheet shows them for a session; New session pushes them for a session that does not exist yet.
/// `values`: what to show as chosen where it differs from the options' own values (New session holds its choices
/// itself). `choose` gets the option's id and the value picked.
struct OptionGroups: View {
    let controls: SessionControls
    let agentName: String
    let computerName: String
    var values: [String: OptionValue] = [:]
    var isEnabled = true
    let choose: (String, OptionValue) -> Void

    var body: some View {
        // Seam body. The options piece draws each option as UI spec 6.8 says.
        ForEach(controls.options) { option in Text(option.name) }
    }
}
