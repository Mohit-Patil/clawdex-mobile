import ClawdexKit
import SwiftUI

/// Sign in to an agent: a page and a code when the phone can finish it (`store.signIn(for:)`), else the command to run
/// on the computer. UI spec: 6.12 Sign in.
struct SignInSheet: View {
    let store: ComputerStore
    let agent: AgentID
    @Environment(\.cx) private var cx
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var picked: SignInMethod?
    /// The sign-in this sheet follows, also after it closed.
    @State private var request: RequestID?
    @State private var failure: String?
    @State private var hasCopied = false

    var body: some View {
        let page = page, name = store.agent(agent)?.name ?? "the agent"
        SmallSheet(title: "Sign in", id: AccessID.signInSheet) {
            VStack(spacing: Space.x16) { content(page, name) }.padding(.horizontal, Space.page).frame(maxWidth: 560)
        }
        .sensoryFeedback(.success, trigger: page == .done) { _, isDone in isDone }
        .onChange(of: store.signIn(for: agent)?.id, initial: true) { _, new in if let new { request = new } }
        .task(id: page) {
            switch page {
            case .starting: await start()
            case .done:
                try? await Task.sleep(for: .seconds(1))
                if !Task.isCancelled { dismiss() }
            default: break
            }
        }
        .onDisappear {
            // Closing the sheet gives up a sign-in that is still open.
            guard let open = store.signIn(for: agent) else { return }
            Task { [store] in _ = try? await store.call(AnswerRequest(request: open.id, choice: .cancel)) }
        }
    }

    private var page: SignInPage {
        guard let agent = store.agent(agent) else { return .failed("This agent is not on \(store.computer.name) any more.") }
        return .resolve(agent, picked: picked, request: store.openRequests.first { $0.id == request }, isOnline: store.isOnline, failure: failure)
    }

    private func start() async {
        // One that is open already is shown, not started a second time.
        guard store.signIn(for: agent) == nil, let agent = store.agent(agent), let method = picked ?? SignInPage.methods(agent).first else { return }
        // Its own task: the sheet changes to the page and the code before the answer is through.
        let answer = Task { await store.changeAgent(agent.id, .signIn(methodID: method.id)) }
        failure = await answer.value
    }

    @ViewBuilder private func content(_ page: SignInPage, _ name: String) -> some View {
        switch page {
        case .offline:
            headline("Sign in to \(name)")
            text("Reconnect to sign in.")
        case .choose(let methods):
            headline("Sign in to \(name)")
            GroupedCard {
                ForEach(methods) { method in
                    if method.id != methods.first?.id { RowLine(inset: Space.x14) }
                    Button { picked = method } label: { GroupedRow(title: method.name, subtitle: method.fromPhone ? nil : "On \(store.computer.name)", chevron: true) }.buttonStyle(.plain)
                }
            }
            .padding(.horizontal, -Space.page)
        case .starting:
            headline("Sign in to \(name)")
            CxRing().frame(width: 26, height: 26).padding(.vertical, Space.x16).accessibilityLabel("Starting")
        case .page(let url, let code):
            headline("Sign in to \(name)")
            text(code == nil ? "Open the sign-in page and follow it." : "Open the sign-in page and enter this code.")
            if let code {
                Button { copy(code) } label: {
                    Text(code).font(.system(size: 26, weight: .semibold, design: .monospaced)).foregroundStyle(cx.textPrimary).minimumScaleFactor(0.5).lineLimit(1)
                        .padding(.vertical, Space.x12).frame(maxWidth: .infinity)
                }
                .buttonStyle(.plain).accessibilityLabel("Code \(code)").accessibilityHint("Copies the code")
            }
            if let url { Button("Open sign-in page") { openURL(url) }.buttonStyle(CxButtonStyle()) }
            if let code { Button(hasCopied ? "Copied" : "Copy code") { copy(code) }.buttonStyle(CxButtonStyle(kind: .secondary)) }
            text("This sheet closes when \(name) is signed in.")
        case .computer(let command):
            headline("\(name) signs in from a terminal")
            if let command {
                text(ComputerRules.runOn(store.computer.name))
                MonoBox(text: command)
                Button(hasCopied ? "Copied" : "Copy command") { copy(command) }.buttonStyle(CxButtonStyle())
            } else {
                text("Start \(name) in a terminal on \(store.computer.name) and sign in there.")
            }
            Button("Check again") { Task { failure = await store.changeAgent(agent, .refresh) } }.buttonStyle(CxButtonStyle(kind: .secondary))
        case .failed(let sentence):
            headline("Sign in to \(name)")
            Text(sentence).font(CxFont.body).foregroundStyle(cx.failed).multilineTextAlignment(.center)
            Button("Try again") {
                request = nil
                failure = nil
                picked = nil
            }
            .buttonStyle(CxButtonStyle())
        case .done:
            Image(systemName: "checkmark.circle.fill").font(.system(size: 34)).foregroundStyle(cx.done).accessibilityHidden(true)
            headline("Signed in")
        }
    }

    private func headline(_ text: String) -> some View {
        Text(text).font(CxFont.headline).foregroundStyle(cx.textPrimary).multilineTextAlignment(.center).accessibilityAddTraits(.isHeader)
    }

    private func text(_ text: String) -> some View { Text(text).font(CxFont.label).foregroundStyle(cx.textMuted).multilineTextAlignment(.center) }

    private func copy(_ text: String) {
        Clipboard.copy(text)
        hasCopied = true
    }
}
