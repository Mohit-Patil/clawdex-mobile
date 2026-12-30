import ClawdexKit
import SwiftUI

/// Settings: appearance, approvals, notifications, conversation, about. UI spec: 6.14 Settings.
///
/// Each group is a view of its own, not a property of this one. A property is built inside the closures of the scroll
/// view and the stack, and all the groups together need more than the 1 MB of stack that the main thread of a phone has.
struct SettingsScreen: View {
    @Environment(\.cx) private var cx

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                AppearanceGroup()
                ApprovalsGroup()
                NotificationsGroup()
                SessionListGroup()
                ConversationGroup()
                StorageGroup()
                AboutGroup()
            }
            .padding(.vertical, Space.x12)
            .frame(maxWidth: 720)
            .frame(maxWidth: .infinity)
        }
        .background(cx.bgScreen)
        .accessibilityIdentifier(AccessID.settingsList)
        .rootHeader("Settings")
        .dockBar()
    }
}

// MARK: - Groups

private struct AppearanceGroup: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var settings = model.settings
        GroupedCard {
            MenuRow(symbol: "circle.lefthalf.filled", title: "Appearance", selection: $settings.value.appearance, choices: [(.system, "System"), (.dark, "Dark"), (.light, "Light")])
            RowLine()
            MenuRow(symbol: "textformat.size", title: "Code size", selection: $settings.value.codeSize,
                    choices: [(.followsSystem, "Follows iOS"), (.small, "Small"), (.medium, "Medium"), (.large, "Large")])
        }
    }
}

private struct ApprovalsGroup: View {
    @Environment(AppModel.self) private var model
    @State private var asksForFullAccess = false
    @State private var hasFaceID = true

    var body: some View {
        @Bindable var settings = model.settings
        // Full access is asked about before it is set.
        let access = Binding<AccessTier?>(get: { model.settings.value.newSessionAccess },
                                          set: { if $0 == .full, model.settings.value.newSessionAccess != .full { asksForFullAccess = true } else { model.settings.value.newSessionAccess = $0 } })
        VStack(spacing: 0) {
            GroupTitle("Approvals")
            GroupedCard {
                MenuRow(symbol: "hand.raised", title: "New sessions start with", selection: access,
                        choices: [(nil, "Agent's default")] + [AccessTier.ask, .auto, .full].map { ($0, NewSessionRules.name(of: $0)) })
                RowLine()
                SwitchRow(symbol: hasFaceID ? "faceid" : "lock", title: "\(hasFaceID ? "Face ID" : "Passcode") for \u{201C}always allow\u{201D}", isOn: $settings.value.confirmAlwaysWithDeviceAuth)
            }
            GroupFooter("Agent's default starts each agent the way it is set up on your computer. The other choices pick the agent's mode of that kind, or its next more careful one. New session shows the mode before you send.")
        }
        .alert("Start new sessions with full access?", isPresented: $asksForFullAccess) {
            Button("Use full access", role: .destructive) { model.settings.value.newSessionAccess = .full }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Agents will run commands and change files without asking, where they have such a mode.")
        }
        .task { hasFaceID = DeviceAuthenticator.hasFaceID }
    }
}

private struct NotificationsGroup: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openURL) private var openURL

    var body: some View {
        @Bindable var settings = model.settings
        GroupTitle("Notifications")
        GroupedCard {
            if model.pushAuthorization == .denied {
                ControlRow(symbol: "bell.slash", title: "Notifications are off for Clawdex") {
                    Button("Open Settings") { if let page = AppLink.notificationSettings { openURL(page) } }.buttonStyle(CxButtonStyle(kind: .secondary, small: true)).fixedSize()
                }
            } else {
                SwitchRow(symbol: "bell.badge", title: "Approvals and questions", isOn: asking($settings.value.notifyRequests))
                RowLine()
                SwitchRow(symbol: "checkmark.circle", title: "Finished and failed runs", isOn: asking($settings.value.notifyResults))
                RowLine()
                SwitchRow(symbol: "text.quote", title: "Include commands and replies", isOn: $settings.value.notifyShowsText)
            }
        }
        GroupFooter("Notifications are sent by your computer through Expo's push service and Apple. Turn the last switch off to keep commands and reply text out of them.")
    }

    /// A switch that is off as long as iOS has not been asked, and asks when it is turned on.
    private func asking(_ value: Binding<Bool>) -> Binding<Bool> {
        Binding(get: { value.wrappedValue && model.pushAuthorization == .allowed }, set: { isOn in
            value.wrappedValue = isOn
            if isOn, model.pushAuthorization == .notDetermined { Task { await model.enableNotifications() } }
        })
    }
}

private struct SessionListGroup: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var settings = model.settings
        GroupTitle("Session list")
        GroupedCard {
            SwitchRow(symbol: "iphone", title: "Only sessions from Clawdex", isOn: $settings.value.onlyStartedHere)
            RowLine()
            RouteRow(symbol: "archivebox", title: "Archived sessions", route: .archived)
        }
        GroupFooter("Hides sessions you started in a terminal or another program. They still show while they wait for your answer.")
    }
}

private struct ConversationGroup: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var settings = model.settings
        GroupTitle("Conversation")
        GroupedCard {
            MenuRow(symbol: "list.bullet", title: "Steps", selection: $settings.value.steps, choices: [(.folded, "Folded"), (.open, "Open")])
            RowLine()
            SwitchRow(symbol: "sparkle", title: "Show reasoning", isOn: $settings.value.showReasoning)
            RowLine()
            RouteRow(symbol: "bookmark", title: "Saved prompts", route: .prompts)
        }
    }
}

private struct StorageGroup: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    /// Nil until it was counted.
    @State private var bytes: Int?
    @State private var asks = false

    var body: some View {
        GroupTitle("Storage")
        GroupedCard {
            ControlRow(symbol: "internaldrive", title: "Saved on this \(model.env.deviceName)") {
                HStack(spacing: Space.x10) {
                    Text(verbatim: bytes.map { $0.formatted(.byteCount(style: .file, spellsOutZero: false)) } ?? "").font(CxFont.row).foregroundStyle(cx.textMuted).monospacedDigit()
                    Button("Clear") { asks = true }.buttonStyle(CxButtonStyle(kind: .secondary, small: true)).disabled((bytes ?? 0) == 0)
                        .accessibilityIdentifier(AccessID.clearStorage)
                }
                .fixedSize()
            }
        }
        .task { bytes = await model.savedBytes() }
        .confirmationDialog("Clear saved chats and files?", isPresented: $asks, titleVisibility: .visible) {
            Button("Clear", role: .destructive) {
                Task {
                    await model.clearSaved()
                    bytes = await model.savedBytes()
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Nothing is deleted on your computers. What you open again is loaded again.")
        }
        GroupFooter("Copies of recent chats, pictures and files, so they open at once and are not sent twice. Pictures and files take at most 100 MB; the oldest go first.")
    }
}

private struct AboutGroup: View {
    @Environment(AppModel.self) private var model
    @State private var hasCopied = false

    var body: some View {
        GroupTitle("About")
        GroupedCard {
            GroupedRow(symbol: "number", title: "Version", value: version, valueIsCode: true)
            RowLine()
            Button {
                Clipboard.copy(model.diagnostics())
                hasCopied = true
                Announce.say("Copied")
            } label: {
                GroupedRow(symbol: hasCopied ? "checkmark" : "waveform.path.ecg", title: "Copy diagnostics")
            }
            .buttonStyle(.plain)
            .sensoryFeedback(.impact(weight: .light), trigger: hasCopied)
            .task(id: hasCopied) {
                guard hasCopied else { return }
                try? await Task.sleep(for: .seconds(Motion.copiedMark))
                hasCopied = false
            }
            RowLine()
            LinkRow(symbol: "heart", title: "Rate Clawdex", page: URL(string: Wording.appStorePage + "?action=write-review"))
            if !model.tips.isEmpty {
                RowLine()
                RouteRow(symbol: "heart", title: "Tip jar", route: .tipJar)
            }
            RowLine()
            LinkRow(symbol: "lock.shield", title: "Privacy policy", page: AppLink.privacy)
            RowLine()
            LinkRow(symbol: "doc.text", title: "Terms of service", page: AppLink.terms)
            RowLine()
            LinkRow(symbol: "questionmark.circle", title: "Support", page: AppLink.support)
            RowLine()
            RouteRow(symbol: "info.circle", title: "Licences", route: .licences)
        }
        .task { if model.tips.isEmpty { await model.loadTips() } }
    }

    private var version: String {
        let build = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String
        return model.env.appVersion + (build.map { " (\($0))" } ?? "")
    }
}

// MARK: - Rows

/// Opens a screen of this tab.
private struct RouteRow: View {
    let symbol: String
    let title: String
    let route: Route
    @Environment(AppModel.self) private var model

    var body: some View {
        Button { model.router.settingsPath = [route] } label: { GroupedRow(symbol: symbol, title: title, chevron: true) }.buttonStyle(.plain)
    }
}

/// Opens a page in the browser.
private struct LinkRow: View {
    let symbol: String
    let title: String
    let page: URL?
    @Environment(\.openURL) private var openURL

    var body: some View {
        Button { if let page { openURL(page) } } label: { GroupedRow(symbol: symbol, title: title) }.buttonStyle(.plain).accessibilityAddTraits(.isLink)
    }
}

/// A row whose value is a menu of choices.
private struct MenuRow<Value: Hashable>: View {
    let symbol: String
    let title: String
    @Binding var selection: Value
    let choices: [(value: Value, name: String)]
    @Environment(\.cx) private var cx

    var body: some View {
        Menu {
            Picker(title, selection: $selection) { ForEach(choices, id: \.value) { Text($0.name).tag($0.value) } }
        } label: {
            ControlRow(symbol: symbol, title: title) {
                HStack(spacing: Space.x6) {
                    Text(choices.first { $0.value == selection }?.name ?? "").font(CxFont.row).foregroundStyle(cx.textMuted)
                    Image(systemName: "chevron.up.chevron.down").font(.system(size: 12, weight: .semibold)).foregroundStyle(cx.textFaint).accessibilityHidden(true)
                }
                .fixedSize()
            }
            .accessibilityElement(children: .combine)
        }
        .buttonStyle(.plain)
        .sensoryFeedback(.selection, trigger: selection)
    }
}

private struct SwitchRow: View {
    let symbol: String
    let title: String
    @Binding var isOn: Bool

    var body: some View {
        ControlRow(symbol: symbol, title: title) { Toggle(title, isOn: $isOn).labelsHidden() }
            .accessibilityElement(children: .combine)
    }
}

/// Asks once whether to turn notifications on, after the first message was sent. UI spec: 6.27 Notifications question.
struct AllowNotificationsSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.dismiss) private var dismiss
    @State private var isAsking = false

    var body: some View {
        ScrollView {
            VStack(spacing: Space.x12) {
                Image(systemName: "bell.badge").font(.system(size: 34)).foregroundStyle(cx.accent).accessibilityHidden(true)
                Text("Get a notification when an agent needs you or finishes?").font(CxFont.headline).foregroundStyle(cx.textPrimary).accessibilityAddTraits(.isHeader)
                Text("Approvals and questions reach you on the lock screen. You can change this in Settings.").font(CxFont.label).foregroundStyle(cx.textMuted)
                VStack(spacing: Space.x4) {
                    Button("Allow notifications") {
                        isAsking = true
                        Task {
                            await model.enableNotifications()
                            dismiss()
                        }
                    }
                    .buttonStyle(CxButtonStyle()).disabled(isAsking)
                    Button("Not now") { dismiss() }.buttonStyle(TextButtonStyle())
                }
                .padding(.top, Space.x8)
            }
            .multilineTextAlignment(.center)
            .padding(.horizontal, Space.x24)
            .padding(.top, Space.x32)
            .frame(maxWidth: 520)
            .frame(maxWidth: .infinity)
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(cx.bgSheet)
        .presentationDetents([.medium, .large])
    }
}

/// The tip jar. Its row in Settings is shown only when the store has products. UI spec: 6.16 Tip jar.
struct TipJarScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    /// The product that is being bought. One purchase at a time.
    @State private var buying: String?
    @State private var outcomes: [String: TipOutcome] = [:]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x16) {
                Text("Clawdex is free. A tip helps to keep it going.").font(CxFont.body).foregroundStyle(cx.textPrimary).padding(.horizontal, 30)
                GroupedCard {
                    ForEach(model.tips) { tip in
                        if tip.id != model.tips.first?.id { RowLine(inset: Space.x14) }
                        row(tip)
                    }
                }
            }
            .padding(.vertical, Space.x16)
            .frame(maxWidth: 720)
            .frame(maxWidth: .infinity)
        }
        .background(cx.bgScreen)
        .accessibilityIdentifier(AccessID.tipJarList)
        .navigationTitle("Tip jar")
        .toolbarTitleDisplayMode(.inline)
        .sensoryFeedback(.success, trigger: outcomes.values.count { $0 == .thanked }) { old, new in new > old }
        .task { if model.tips.isEmpty { await model.loadTips() } }
    }

    private func row(_ tip: TipProduct) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ControlRow(title: tip.name) {
                switch outcomes[tip.id] {
                case .thanked?:
                    HStack(spacing: Space.x6) {
                        Image(systemName: "checkmark.circle.fill").foregroundStyle(cx.done).accessibilityHidden(true)
                        Text("Thank you.").font(CxFont.label).foregroundStyle(cx.textMuted)
                    }
                case .pending?: Text("Waiting for approval.").font(CxFont.label).foregroundStyle(cx.textMuted)
                case .cancelled?, .failed?, nil:
                    Button { buy(tip.id) } label: { if buying == tip.id { CxRing().frame(width: 16, height: 16) } else { Text(tip.price) } }
                        .buttonStyle(CxButtonStyle(kind: .secondary, small: true)).fixedSize().disabled(buying != nil)
                        .accessibilityLabel("\(tip.name), \(tip.price)")
                }
            }
            if case .failed(let sentence)? = outcomes[tip.id] {
                Text(sentence).font(CxFont.label).foregroundStyle(cx.failed).padding(.horizontal, Space.x14).padding(.bottom, Space.x10)
            }
        }
    }

    private func buy(_ id: String) {
        guard buying == nil else { return }
        buying = id
        outcomes[id] = nil
        Task {
            outcomes[id] = await model.buyTip(id)
            buying = nil
        }
    }
}

/// Open-source licences, from a bundled text file. UI spec: 6.17 Licences.
struct LicencesScreen: View {
    @Environment(\.cx) private var cx
    @State private var text = ""

    var body: some View {
        ScrollView {
            Text(text).font(CxFont.label).foregroundStyle(cx.textSecondary).textSelection(.enabled)
                .frame(maxWidth: 720, alignment: .leading)
                .padding(Space.page)
                .frame(maxWidth: .infinity)
        }
        .background(cx.bgScreen)
        .navigationTitle("Licences")
        .toolbarTitleDisplayMode(.inline)
        .task {
            guard let file = Bundle.main.url(forResource: "Licences", withExtension: "txt") else { return }
            text = (try? String(contentsOf: file, encoding: .utf8)) ?? ""
        }
    }
}
