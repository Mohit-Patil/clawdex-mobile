import ClawdexKit
import SwiftUI

/// The options sheet: the agent's own settings for this session (approvals, model, effort and the rest), drawn from
/// `feed.controls`. UI spec: 6.8 Options sheet.
struct OptionsSheet: View {
    let feed: SessionFeed
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.cx) private var cx
    /// Choices on their way to the agent. They show at once and leave when the agent's own values change.
    @State private var sent: [String: OptionValue] = [:]
    @State private var wasRefused = false

    var body: some View {
        let store = model.computer(feed.ref.computer)
        let agent = store?.agent(feed.summary.agentID), name = agent?.name ?? "The agent", computer = store?.computer.name ?? "the computer"
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.x16) {
                    HStack(spacing: Space.x12) {
                        AgentTile(badge: AgentBadge(iconKey: agent?.iconKey ?? "generic", name: name), side: 40)
                        VStack(alignment: .leading, spacing: Space.x2) {
                            Text(name).font(CxFont.headline).foregroundStyle(cx.textPrimary)
                            Text(Wording.agentLine(agent, computer: computer)).font(CxFont.caption).foregroundStyle(cx.textMuted)
                        }
                    }
                    .padding(.horizontal, Space.page)
                    .accessibilityElement(children: .combine)
                    if wasRefused { Text(Wording.optionRefused(agent: name)).font(CxFont.label).foregroundStyle(cx.failed).padding(.horizontal, 30) }
                    if let usage = feed.head.usage, usage.size > 0 { GroupedCard { ContextRow(usage: usage) } }
                    if feed.controls.options.isEmpty {
                        Text("This agent has no options.").font(CxFont.label).foregroundStyle(cx.textMuted).frame(maxWidth: .infinity).padding(.top, Space.x32)
                    } else {
                        OptionGroups(controls: feed.controls, agentName: name, computerName: computer, values: sent, isEnabled: feed.isOnline && feed.head.can.setOptions, choose: choose)
                    }
                    if !feed.isOnline {
                        footer("Reconnect to change options.")
                    } else if feed.turnRunning, !feed.controls.options.isEmpty {
                        footer("Changes apply to the next message.")
                    }
                }
                .padding(.vertical, Space.x16)
            }
            .accessibilityIdentifier(AccessID.optionsSheet)
            .background(cx.bgSheet)
            .navigationTitle("Options")
            .toolbarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarLeading) { Button("Close", systemImage: "xmark") { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
        .onChange(of: feed.controls) { sent = [:] }
    }

    private func footer(_ text: String) -> some View { Text(text).font(CxFont.label).foregroundStyle(cx.textMuted).padding(.horizontal, 30) }

    private func choose(_ id: String, _ value: OptionValue) {
        wasRefused = false
        sent[id] = value
        Task {
            guard await feed.change(.option(id: id, value: value)) != nil else { return }
            // Back to what the agent has, unless the person chose again in the meantime.
            if sent[id] == value { sent[id] = nil }
            wasRefused = true
        }
    }
}

/// How full the agent's context window is.
private struct ContextRow: View {
    let usage: ContextUsage
    @Environment(\.cx) private var cx

    var body: some View {
        VStack(spacing: Space.x8) {
            HStack {
                Text("Context").font(CxFont.row).foregroundStyle(cx.textPrimary)
                Spacer(minLength: Space.x8)
                Text("\(Wording.tokens(usage.used)) of \(Wording.tokens(usage.size))").cxMonoSmall().foregroundStyle(cx.textMuted)
            }
            Capsule().fill(cx.bgRaised).frame(height: 3)
                .overlay { Capsule().fill(cx.accent).scaleEffect(x: min(1, Double(usage.used) / Double(usage.size)), anchor: .leading) }
                .accessibilityHidden(true)
        }
        .padding(.vertical, Space.x8)
        .padding(.horizontal, Space.x14)
        .frame(minHeight: 52)
        .accessibilityElement(children: .combine)
    }
}

/// The agent's options as groups in their order (mode, model, effort, others), with the question before a full-access
/// choice. The options sheet shows them for a session; New session pushes them for a session that does not exist yet.
/// `values`: what to show as chosen where it differs from the options' own values (New session holds its choices
/// itself). `choose` gets the option's id and the value picked. Stands in a `ScrollView` inside a navigation stack: a long
/// list of choices is pushed.
struct OptionGroups: View {
    let controls: SessionControls
    let agentName: String
    let computerName: String
    var values: [String: OptionValue] = [:]
    var isEnabled = true
    let choose: (String, OptionValue) -> Void
    @Environment(\.cx) private var cx

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x16) {
            ForEach(ThreadRules.ordered(controls.options)) { option in
                OptionGroup(option: option, value: values[option.id] ?? option.value, question: Wording.fullAccess(agent: agentName, computer: computerName)) { choose(option.id, $0) }
            }
        }
        .disabled(!isEnabled)
        .opacity(isEnabled ? 1 : 0.5)
    }
}

private struct OptionGroup: View {
    let option: SessionOption
    let value: OptionValue
    /// Asked before a choice with full access.
    let question: (title: String, text: String)
    let choose: (OptionValue) -> Void
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText
    @State private var asked: OptionChoice?

    var body: some View {
        content
            .confirmationDialog(question.title, isPresented: Binding(get: { asked != nil }, set: { if !$0 { asked = nil } }), titleVisibility: .visible, presenting: asked) { choice in
                Button("Turn on") { choose(.text(choice.value)) }
                Button("Cancel", role: .cancel) {}
            } message: { _ in
                Text(question.text)
            }
            .sensoryFeedback(.selection, trigger: value)
    }

    @ViewBuilder private var content: some View {
        if option.isSwitch {
            GroupedCard {
                Toggle(isOn: Binding(get: { value == .flag(true) }, set: { choose(.flag($0)) })) { title(option.name, detail: option.detail) }
                    .modifier(RowSpace())
            }
        } else if option.choices.isEmpty {
            // Of a kind this app does not know: it can be read, not changed.
            GroupedCard { GroupedRow(title: option.name, subtitle: option.detail, value: { if case .text(let text) = value { text } else { nil } }()) }
        } else if (2...4).contains(option.choices.count), option.choices.allSatisfy({ $0.detail == nil }), !largeText {
            GroupedCard {
                VStack(alignment: .leading, spacing: Space.x8) {
                    HStack(spacing: Space.x6) {
                        title(option.name, detail: option.detail)
                        if current?.access == .full { FullAccessMark() }
                    }
                    Picker(option.name, selection: Binding(get: { current?.value ?? "" }, set: { new in if let choice = option.choices.first(where: { $0.value == new }) { pick(choice) } })) {
                        ForEach(option.choices) { Text($0.name).tag($0.value) }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                }
                .modifier(RowSpace())
            }
        } else if option.choices.count > 8 {
            GroupedCard {
                NavigationLink {
                    ChoiceList(title: option.name, choices: option.choices, current: current?.value, pick: pick)
                } label: {
                    GroupedRow(title: option.name, subtitle: option.detail, value: current?.name, chevron: true)
                }
                .buttonStyle(.plain)
            }
        } else {
            VStack(alignment: .leading, spacing: Space.x8) {
                Text(option.name).font(CxFont.labelStrong).foregroundStyle(cx.textMuted).padding(.horizontal, 30).accessibilityAddTraits(.isHeader)
                GroupedCard { ChoiceRows(choices: option.choices, current: current?.value, pick: pick) }
            }
        }
    }

    private var current: OptionChoice? { if case .text(let text) = value { option.choices.first { $0.value == text } } else { nil } }

    private func pick(_ choice: OptionChoice) {
        guard choice.value != current?.value else { return }
        if choice.access == .full { asked = choice } else { choose(.text(choice.value)) }
    }

    private func title(_ name: String, detail: String?) -> some View {
        VStack(alignment: .leading, spacing: Space.x2) {
            Text(name).font(CxFont.row).foregroundStyle(cx.textPrimary)
            if let detail, !detail.isEmpty { Text(detail).font(CxFont.label).foregroundStyle(cx.textMuted) }
        }
    }
}

private struct RowSpace: ViewModifier {
    func body(content: Content) -> some View { content.padding(.vertical, Space.x8).padding(.horizontal, Space.x14).frame(maxWidth: .infinity, minHeight: 52, alignment: .leading) }
}

private struct FullAccessMark: View {
    @Environment(\.cx) private var cx
    var body: some View { Image(systemName: "exclamationmark.triangle.fill").font(CxFont.label).foregroundStyle(cx.attention).accessibilityLabel("Full access") }
}

/// One row per choice, with a small header where a new group begins.
private struct ChoiceRows: View {
    let choices: [OptionChoice]
    let current: String?
    let pick: (OptionChoice) -> Void
    @Environment(\.cx) private var cx

    var body: some View {
        ForEach(Array(choices.enumerated()), id: \.element.id) { index, choice in
            if let group = choice.group, index == 0 || choices[index - 1].group != group {
                Text(group).font(CxFont.labelStrong).foregroundStyle(cx.textMuted).frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, Space.x14).padding(.top, Space.x12).accessibilityAddTraits(.isHeader)
            } else if index > 0 {
                Rectangle().fill(cx.separator).frame(height: 0.5).padding(.leading, Space.x14)
            }
            Button { pick(choice) } label: { row(choice) }
                .buttonStyle(.plain)
                .accessibilityAddTraits(choice.value == current ? .isSelected : [])
        }
    }

    private func row(_ choice: OptionChoice) -> some View {
        HStack(spacing: Space.x8) {
            VStack(alignment: .leading, spacing: Space.x2) {
                HStack(spacing: Space.x6) {
                    Text(choice.name).font(choice.value == current ? CxFont.rowStrong : CxFont.row).foregroundStyle(cx.textPrimary)
                    if choice.access == .full { FullAccessMark() }
                }
                if let detail = choice.detail, !detail.isEmpty { Text(detail).font(CxFont.label).foregroundStyle(cx.textMuted) }
            }
            .multilineTextAlignment(.leading)
            Spacer(minLength: Space.x8)
            if choice.value == current { Image(systemName: "checkmark").font(CxFont.rowStrong).foregroundStyle(cx.accent).accessibilityHidden(true) }
        }
        .modifier(RowSpace())
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

/// A long list of choices on a screen of its own, with search.
private struct ChoiceList: View {
    let title: String
    let choices: [OptionChoice]
    let current: String?
    let pick: (OptionChoice) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.cx) private var cx
    @State private var search = ""

    var body: some View {
        let found = search.isEmpty ? choices : choices.filter { "\($0.name) \($0.group ?? "")".localizedStandardContains(search) }
        ScrollView {
            GroupedCard {
                ChoiceRows(choices: found, current: current) { choice in
                    pick(choice)
                    dismiss()
                }
            }
            .padding(.vertical, Space.x16)
        }
        .background(cx.bgSheet)
        .searchable(text: $search)
        .navigationTitle(title)
        .toolbarTitleDisplayMode(.inline)
    }
}
