import ClawdexKit
import SwiftUI

/// One computer: connection, address, bridge, agents with their state and one control each, projects.
/// UI spec: 6.10 Computer.
struct ComputerDetailScreen: View {
    let store: ComputerStore
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.openURL) private var openURL
    @State private var isRenaming = false
    @State private var asksToForget = false
    @State private var name = ""
    @State private var asked: AgentQuestion?

    /// A restart or a sign-out that waits for the person's word.
    private struct AgentQuestion { var agent: Agent; var action: AgentAction }

    var body: some View {
        let isLive = store.isOnline, forget = ComputerRules.forget(store.computer.name)
        ScrollView {
            VStack(spacing: 0) {
                GroupedCard { connection(isLive) }
                trouble
                if store.link != .blocked(.bridgeTooOld) {
                    if !store.agents.isEmpty {
                        GroupTitle("Agents")
                        GroupedCard {
                            ForEach(store.agents) { agent in
                                if agent.id != store.agents.first?.id { RowLine() }
                                AgentRow(store: store, agent: agent) { asked = AgentQuestion(agent: agent, action: $0) }
                            }
                        }
                        GroupFooter(ComputerRules.agentsFooter(store.computer.name))
                    }
                    if !store.projects.isEmpty {
                        GroupTitle("Projects")
                        GroupedCard { projects(isLive) }
                    }
                }
            }
            .padding(.vertical, Space.x12)
            .frame(maxWidth: 720)
            .frame(maxWidth: .infinity)
        }
        .background(cx.bgScreen)
        .accessibilityIdentifier(AccessID.computerDetail)
        .navigationTitle(store.computer.name)
        .navigationSubtitle(model.state(of: store).text)
        .toolbarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu("More", systemImage: "ellipsis") {
                    Button("Rename", systemImage: "pencil") {
                        name = store.computer.name
                        isRenaming = true
                    }
                    Button("Check connection", systemImage: "arrow.clockwise") { store.retryNow() }
                    Button("Forget this computer", systemImage: "trash", role: .destructive) { asksToForget = true }
                }
            }
        }
        .alert("Rename computer", isPresented: $isRenaming) {
            TextField("Name", text: $name)
            Button("Rename") { model.rename(store.id, to: name) }
            Button("Cancel", role: .cancel) {}
        }
        .alert(forget.title, isPresented: $asksToForget) {
            Button("Forget", role: .destructive) { Task { await model.forget(store.id) } }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(forget.text)
        }
        .alert(asked.map { ComputerRules.ask($0.action, agent: $0.agent.name) } ?? "", isPresented: Binding(get: { asked != nil }, set: { if !$0 { asked = nil } }), presenting: asked) { question in
            Button(question.action == .signOut ? "Sign out" : "Restart \(question.agent.name)", role: .destructive) { change(question) }
            Button("Cancel", role: .cancel) {}
        } message: { question in
            let work = store.activeWork(agent: question.agent.id)
            Text(Wording.stops(runs: work.runs, requests: work.requests, queued: work.queued, computer: store.computer.name) ?? "")
        }
    }

    private func change(_ question: AgentQuestion) {
        Task { if let refusal = await store.changeAgent(question.agent.id, question.action) { model.showRefusal(refusal) } }
    }

    // MARK: - Connection

    @ViewBuilder private func connection(_ isLive: Bool) -> some View {
        let endpoints = store.computer.endpoints
        if endpoints.count > 1 {
            Menu {
                ForEach(endpoints) { endpoint in
                    Button(ComputerRules.address(endpoint.url), systemImage: "doc.on.doc") { Clipboard.copy(ComputerRules.address(endpoint.url)) }
                }
            } label: {
                GroupedRow(symbol: "network", title: "Address", value: "\(endpoints.count) addresses", chevron: true)
            }
            .buttonStyle(.plain)
        } else if let endpoint = endpoints.first {
            GroupedRow(symbol: "network", title: "Address", value: ComputerRules.address(endpoint.url), valueIsCode: true)
                .contextMenu { Button("Copy address", systemImage: "doc.on.doc") { Clipboard.copy(ComputerRules.address(endpoint.url)) } }
        }
        if !store.computer.isSample { RowLine() }
        if store.computer.isSample {
            EmptyView()
        } else if store.link == .blocked(.bridgeTooOld) {
            HStack(spacing: Space.x12) {
                SymbolTile(symbol: "arrow.trianglehead.2.clockwise")
                VStack(alignment: .leading, spacing: Space.x2) {
                    Text("Bridge").font(CxFont.row).foregroundStyle(cx.textPrimary)
                    Text("Older than this app needs").font(CxFont.label).foregroundStyle(cx.attention)
                }
                Spacer(minLength: Space.x8)
                Button("Update") { model.router.present(.bridgeUpdate(store.id)) }.buttonStyle(CxButtonStyle(small: true)).fixedSize()
            }
            .padding(.vertical, Space.x8).padding(.horizontal, Space.x14).frame(minHeight: 52)
        } else {
            Button { model.router.present(.bridgeUpdate(store.id)) } label: {
                ControlRow(symbol: "arrow.trianglehead.2.clockwise", title: "Bridge") {
                    HStack(spacing: Space.x8) {
                        if isLive, let status = store.status, status.updateAvailable { Pill(text: "\(status.latestVersion ?? "Update") available", tone: .attention) }
                        if let version = store.status?.version ?? store.bridge?.version { Text(version).cxMonoSmall().foregroundStyle(cx.textMuted) }
                        Chevron()
                    }
                    .fixedSize()
                }
            }
            .buttonStyle(.plain)
            .disabled(!isLive)
        }
    }

    /// Why the last try failed and what to do about it.
    @ViewBuilder private var trouble: some View {
        if let failure = ComputerRules.failure(store.link), failure != .bridgeTooOld {
            VStack(spacing: Space.x12) {
                if failure == .unauthorized {
                    Button("Pair again") { model.router.present(.pairing(.scan)) }.buttonStyle(CxButtonStyle())
                } else {
                    if let endpoint = ComputerRules.current(store.computer) {
                        CheckList(lines: PairingRules.lines(for: failure, address: endpoint.url, computerName: store.computer.name), retrying: store)
                    }
                    if failure == .appTooOld {
                        Button("Open App Store") { if let page = URL(string: Wording.appStorePage) { openURL(page) } }.buttonStyle(CxButtonStyle())
                    }
                    Button("Check again") { store.retryNow() }.buttonStyle(CxButtonStyle(kind: .secondary))
                }
            }
            .padding(.horizontal, Space.page)
            .padding(.top, Space.x16)
        }
    }

    // MARK: - Projects

    private func projects(_ isLive: Bool) -> some View {
        ForEach(store.projects) { project in
            if project.id != store.projects.first?.id { RowLine() }
            Button { show(project) } label: {
                GroupedRow(symbol: "folder", title: project.name, subtitle: ThreadRules.shortPath(project.path), subtitleIsCode: true,
                           value: Wording.count(project.sessionCount, "session"), chevron: true, muted: !isLive)
            }
            .buttonStyle(.plain)
        }
    }

    /// The sessions of this computer in this folder.
    private func show(_ project: Project) {
        var filter = HomeFilter()
        filter.computer = store.id
        filter.project = project.path
        model.home.search = ""
        model.home.filter = filter
        model.router.popToRoot(.sessions)
        model.router.tab = .sessions
    }
}

/// An agent: its state, its limits, and the one thing to do about it.
private struct AgentRow: View {
    let store: ComputerStore
    let agent: Agent
    let ask: (AgentAction) -> Void
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText

    var body: some View {
        let line = ComputerRules.agent(agent), isLive = store.isOnline
        HStack(alignment: .top, spacing: Space.x12) {
            AgentTile(badge: agent.badge, side: 30, stale: !isLive)
            VStack(alignment: .leading, spacing: Space.x4) {
                let layout = largeText ? AnyLayout(VStackLayout(alignment: .leading, spacing: Space.x8)) : AnyLayout(HStackLayout(spacing: Space.x8))
                layout {
                    VStack(alignment: .leading, spacing: Space.x2) {
                        HStack(spacing: Space.x6) {
                            Text(agent.name).font(CxFont.row).foregroundStyle(isLive ? cx.textPrimary : cx.textMuted)
                            if agent.isExperimental { Pill(text: "Experimental") }
                        }
                        state(line, isLive)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    control(line.control).disabled(!isLive)
                }
                if agent.isUsable {
                    ForEach(agent.quota) { quota in
                        Text(ComputerRules.quota(quota, resets: quota.resetsAt.map(model.clock))).font(CxFont.label).foregroundStyle(cx.textMuted)
                    }
                }
            }
        }
        .padding(.vertical, Space.x10)
        .padding(.horizontal, Space.x14)
        .frame(minHeight: 52)
        .contentShape(.rect)
        .contextMenu {
            if isLive, agent.isUsable {
                Button("Restart", systemImage: "arrow.clockwise") { ask(.restart) }
                if agent.canSignOut { Button("Sign out", systemImage: "rectangle.portrait.and.arrow.right", role: .destructive) { ask(.signOut) } }
            }
        }
        .accessibilityElement(children: .contain)
    }

    private func state(_ line: AgentLine, _ isLive: Bool) -> some View {
        HStack(spacing: 0) {
            if let lead = line.lead { Text(lead).foregroundStyle(isLive ? cx.colour(line.tone) : cx.textMuted).cxShimmer(line.control == .busy) }
            Text(((line.lead == nil ? [] : [""]) + line.rest).joined(separator: " · "))
        }
        .font(CxFont.label)
        .foregroundStyle(cx.textMuted)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private func control(_ control: AgentLine.Control) -> some View {
        switch control {
        case .none: EmptyView()
        case .busy: CxRing().frame(width: 18, height: 18)
        case .signIn: Button("Sign in") { model.router.present(.signIn(store.id, agent.id)) }.buttonStyle(CxButtonStyle(small: true)).fixedSize()
        case .how: Button("How") { model.router.present(.agentProblem(store.id, agent.id)) }.buttonStyle(CxButtonStyle(kind: .secondary, small: true)).fixedSize()
        case .details: Button("Details") { model.router.present(.agentProblem(store.id, agent.id)) }.buttonStyle(CxButtonStyle(kind: .secondary, small: true)).fixedSize()
        }
    }
}

/// When the next try comes. It is always there and one line high, so a try moves nothing on the page.
private struct NextTry: View {
    let store: ComputerStore
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 18

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { _ in
            HStack(spacing: Space.x10) {
                ZStack {
                    if store.isRetrying { CxRing() } else { Image(systemName: "arrow.clockwise").foregroundStyle(cx.textMuted).accessibilityHidden(true) }
                }
                .frame(width: side, height: side)
                Text(ComputerRules.nextTry(store.link, isRetrying: store.isRetrying, now: model.env.now()))
                    .font(CxFont.label).monospacedDigit().foregroundStyle(cx.textSecondary)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

/// The five checks of a try to reach a computer: passed, failed with its sentence, or not reached.
struct CheckList: View {
    let lines: [PairingCheckLine]
    /// "Update bridge" on the line about versions, where the bridge is what is too old.
    var update: (() -> Void)?
    /// The computer whose next try is said under the checks.
    var retrying: ComputerStore?
    @Environment(\.cx) private var cx
    @Environment(\.openURL) private var openURL

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x12) {
            ForEach(lines) { line in
                HStack(alignment: .firstTextBaseline, spacing: Space.x10) {
                    mark(line.result)
                    VStack(alignment: .leading, spacing: Space.x4) {
                        Text(line.title).font(CxFont.row).foregroundStyle(line.result == .notReached ? cx.textMuted : cx.textPrimary)
                        if case .failed(let sentence) = line.result {
                            Text(sentence).font(CxFont.label).foregroundStyle(cx.textSecondary)
                            if line.offersSettings {
                                Button("Open Settings") { if let page = AppLink.settings { openURL(page) } }.buttonStyle(.plain).font(CxFont.label).foregroundStyle(cx.accent)
                                    .frame(minHeight: 44).contentShape(.rect)
                            }
                            if line.check == .versionsMatch, let update { Button("Update bridge", action: update).buttonStyle(CxButtonStyle(small: true)).fixedSize() }
                        }
                    }
                }
                .accessibilityElement(children: .contain)
            }
            if let retrying {
                RowLine(inset: 0)
                NextTry(store: retrying)
            }
        }
        .padding(Space.x14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(cx.bgCard, in: .rect(cornerRadius: Radius.group))
    }

    private func mark(_ result: CheckResult) -> some View {
        switch result {
        case .passed: Image(systemName: "checkmark.circle.fill").foregroundStyle(cx.done).accessibilityLabel("Passed")
        case .failed: Image(systemName: "xmark.circle.fill").foregroundStyle(cx.failed).accessibilityLabel("Failed")
        case .notReached: Image(systemName: "circle.dashed").foregroundStyle(cx.textFaint).accessibilityLabel("Not checked")
        }
    }
}

/// Why an agent cannot be used: the bridge's sentence, its last output, and the fix (a command to copy, Restart, Sign in).
/// UI spec: 6.10 Computer, "Agent problem".
struct AgentProblemSheet: View {
    let store: ComputerStore
    let agent: AgentID
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.dismiss) private var dismiss
    @State private var refusal: String?
    @State private var isWorking = false

    var body: some View {
        let agent = store.agent(agent), name = agent?.name ?? "The agent", computer = store.computer.name
        SmallSheet(title: "\(name) on \(computer)", id: AccessID.agentProblemSheet) {
            VStack(alignment: .leading, spacing: Space.x12) {
                if let agent, !agent.isUsable {
                    let message = agent.problem?.message ?? "", problem = ComputerRules.problem(message)
                    Text(problem.sentence.isEmpty ? (ComputerRules.agent(agent).lead ?? "") : problem.sentence).font(CxFont.body).foregroundStyle(cx.textPrimary)
                    if let output = problem.output { MonoBox(text: output, maxLines: 8) }
                    fix(agent, computer)
                    if let refusal { Text(refusal).font(CxFont.label).foregroundStyle(cx.failed) }
                    if !message.isEmpty { Button("Copy details") { Clipboard.copy(message) }.buttonStyle(TextButtonStyle()) }
                } else {
                    Text(agent == nil ? "This agent is not on \(computer) any more." : "\(name) is ready.").font(CxFont.body).foregroundStyle(cx.textPrimary)
                    Button("Done") { dismiss() }.buttonStyle(CxButtonStyle())
                }
            }
            .padding(.horizontal, Space.page)
        }
    }

    @ViewBuilder private func fix(_ agent: Agent, _ computer: String) -> some View {
        switch ComputerRules.fix(agent) {
        case .command(_, let command)?:
            Text(ComputerRules.runOn(computer)).font(CxFont.label).foregroundStyle(cx.textMuted)
            MonoBox(text: command)
            Button("Copy command") { Clipboard.copy(command) }.buttonStyle(CxButtonStyle())
        case .restart?:
            Button { restart(agent) } label: { if isWorking { CxRing().frame(width: 18, height: 18) } else { Text("Restart \(agent.name)") } }
                .buttonStyle(CxButtonStyle(small: true)).disabled(isWorking || !store.isOnline)
        case .signIn?:
            Button("Sign in") { model.router.show(.signIn(store.id, agent.id)) }.buttonStyle(CxButtonStyle(small: true)).disabled(!store.isOnline)
        case nil: EmptyView()
        }
    }

    private func restart(_ agent: Agent) {
        isWorking = true
        refusal = nil
        Task {
            refusal = await store.changeAgent(agent.id, .restart)
            isWorking = false
        }
    }
}
