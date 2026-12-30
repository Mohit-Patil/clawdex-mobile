import ClawdexKit
import SwiftUI

/// Pairing: the scanner or the by-hand form, then the card that names the computer, then the result.
/// UI spec: 6.11 Pairing. Machine: `PairingFlow` in the package.
struct PairingScreen: View {
    let entry: PairingEntry
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.cx) private var cx
    @State private var flow: PairingFlow?
    /// The form shows in place of the scanner.
    @State private var byHand = false
    @State private var address = ""
    @State private var key = ""
    @State private var badAddress = false
    @FocusState private var focus: Field?

    private enum Field { case address, key }

    var body: some View {
        let state = flow?.state ?? .idle
        NavigationStack {
            ZStack {
                switch state {
                case .idle, .notClawdex, .keyOnly: if isForm(state) { form(state) } else { scanner(state) }
                case .offer(let offer): scroll { OfferCard(offer: offer, isChecking: false, confirm: confirm, again: again) }
                case .checking(let offer): scroll { OfferCard(offer: offer, isChecking: true, confirm: confirm, again: again) }
                case .failed(let offer, let lines): scroll { FailedCard(offer: offer, lines: lines, confirm: confirm, again: again) }
                case .paired(let id, let name, let agents): scroll { PairedCard(id: id, name: name, agents: agents) }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(cx.bgSheet)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(AccessID.pairingCard)
            .navigationTitle("Pair a computer")
            .toolbarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { Button("Close", systemImage: "xmark") { dismiss() } }
                if QRScannerView.isAvailable, isOpen(state) {
                    ToolbarItem(placement: .topBarTrailing) {
                        if isForm(state) {
                            Button("Scan a code", systemImage: "qrcode.viewfinder") {
                                flow?.reset()
                                byHand = false
                            }
                        } else {
                            Button("Enter the address by hand", systemImage: "keyboard") { byHand = true }
                        }
                    }
                }
            }
        }
        .presentationDetents([.large])
        .interactiveDismissDisabled(isChecking(state))
        .sensoryFeedback(trigger: state) { old, new in
            if case .paired = new { return .success }
            if case .failed = new { return .error }
            if case .offer(let offer) = new, offer.source == .qr, isOpen(old) { return .impact(weight: .medium) }
            return nil
        }
        // A link that arrives while this sheet is up changes the entry of the same sheet.
        .task(id: entry) {
            let flow = self.flow ?? model.pairing(), isNew = self.flow == nil
            if isNew { byHand = entry == .manual }
            if case .offer(let offer) = entry, isNew ? flow.state == .idle : !isChecking(flow.state) { flow.received(offer) }
            self.flow = flow
        }
        .task(id: state) {
            switch state {
            case .notClawdex:
                try? await Task.sleep(for: .seconds(1.2))
                if !Task.isCancelled { flow?.reset() }
            case .keyOnly(let token):
                key = token
                focus = .address
            default: break
            }
        }
    }

    // MARK: - Which part shows

    private func isOpen(_ state: PairingState) -> Bool {
        switch state {
        case .idle, .notClawdex, .keyOnly: true
        case .offer, .checking, .failed, .paired: false
        }
    }

    private func isForm(_ state: PairingState) -> Bool {
        if case .keyOnly = state { return true }
        return byHand || !QRScannerView.isAvailable
    }

    private func isChecking(_ state: PairingState) -> Bool { if case .checking = state { true } else { false } }

    private func confirm() { Task { await flow?.confirm() } }

    /// "Scan again", or back to the form with what was typed.
    private func again() { flow?.reset() }

    // MARK: - Scanner

    private func scanner(_ state: PairingState) -> some View {
        QRScannerView(onCode: { flow?.received($0) }, byHand: { byHand = true })
            .ignoresSafeArea()
            .overlay(alignment: .top) {
                VStack(spacing: Space.x20) {
                    RoundedRectangle(cornerRadius: Radius.pairingCard, style: .continuous).stroke(Color.white, lineWidth: 3).frame(width: 240, height: 240).accessibilityHidden(true)
                    Text(.init(state == .notClawdex ? PairingRules.notClawdex : "Point the camera at the QR code that `clawdex init` shows."))
                        .font(CxFont.label).foregroundStyle(Color.white).shadow(radius: 3).multilineTextAlignment(.center)
                        .padding(.horizontal, Space.x32)
                }
                .padding(.top, 72)
                .allowsHitTesting(false)
            }
    }

    private func scroll<Card: View>(@ViewBuilder _ card: () -> Card) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x16) { card() }
                .padding(Space.x20)
                .background(cx.bgCard, in: .rect(cornerRadius: Radius.pairingCard))
                .padding(.horizontal, Space.x8)
                .padding(.vertical, Space.x16)
                .frame(maxWidth: 560)
                .frame(maxWidth: .infinity)
        }
        .scrollBounceBehavior(.basedOnSize)
    }

    // MARK: - By hand

    private func form(_ state: PairingState) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x16) {
                Text("Enter the address").font(CxFont.headline).foregroundStyle(cx.textPrimary).accessibilityAddTraits(.isHeader)
                if case .keyOnly = state { Text(PairingRules.keyOnlyNote).font(CxFont.label).foregroundStyle(cx.textSecondary) }
                VStack(alignment: .leading, spacing: Space.x6) {
                    Text("Address").font(CxFont.labelStrong).foregroundStyle(cx.textMuted)
                    CxTextField(placeholder: "100.101.102.103:8787", text: $address, error: badAddress ? PairingRules.badAddress : nil)
                        .focused($focus, equals: .address).keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                        .submitLabel(.next).onSubmit { focus = .key }
                        .accessibilityLabel("Address")
                }
                VStack(alignment: .leading, spacing: Space.x6) {
                    Text("Pairing key").font(CxFont.labelStrong).foregroundStyle(cx.textMuted)
                    CxTextField(placeholder: "From clawdex init", text: $key, secure: true)
                        .focused($focus, equals: .key).textInputAutocapitalization(.never).autocorrectionDisabled()
                        .submitLabel(.go).onSubmit(check)
                        .accessibilityLabel("Pairing key")
                    Text("The terminal shows it as Bridge token.").font(CxFont.label).foregroundStyle(cx.textMuted)
                }
                Button("Check connection", action: check).buttonStyle(CxButtonStyle()).disabled(!isFilled)
            }
            .padding(Space.x20)
            .frame(maxWidth: 560)
            .frame(maxWidth: .infinity)
        }
        .onChange(of: address) { badAddress = false }
    }

    private var isFilled: Bool { ![address, key].contains { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty } }

    private func check() {
        guard isFilled else { return }
        guard let url = PairingPayload.address(address) else {
            badAddress = true
            focus = .address
            return
        }
        focus = nil
        let offer = PairingOffer(url: url, token: key.trimmingCharacters(in: .whitespacesAndNewlines), source: .manual)
        flow?.received(offer)
        // An address that others can read on its way is confirmed on the card first.
        if !PairingRules.isReadable(offer) { confirm() }
    }
}

/// The computer's tile, name and one line about it.
private struct CardHead<End: View>: View {
    let offer: PairingOffer
    let note: String
    @ViewBuilder var end: End
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: Space.x12) {
            Image(systemName: "desktopcomputer").font(.system(size: 24)).foregroundStyle(cx.textSecondary)
                .frame(width: 46, height: 46).background(cx.bgRaised, in: .rect(cornerRadius: Radius.tile(side: 46))).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.x2) {
                Text(PairingRules.name(for: offer)).font(CxFont.cardTitle).foregroundStyle(cx.textPrimary)
                Text(note).font(CxFont.label).foregroundStyle(cx.textMuted)
            }
            Spacer(minLength: Space.x8)
            end.fixedSize()
        }
    }
}

/// What was scanned, sent or typed, before anything connects.
private struct OfferCard: View {
    let offer: PairingOffer
    let isChecking: Bool
    let confirm: () -> Void
    let again: () -> Void
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText

    var body: some View {
        CardHead(offer: offer, note: isChecking ? "Checking…" : "Not checked yet") {
            switch offer.source {
            case .qr: Pill(text: "Code read", tone: .done)
            case .link: Pill(text: "From a link", tone: .attention)
            case .manual: Pill(text: "Typed")
            }
        }
        VStack(spacing: 0) {
            fact("Address", ComputerRules.address(offer.url), isCode: true)
            RowLine(inset: Space.x14)
            fact("Network", PairingRules.network(offer.network))
            RowLine(inset: Space.x14)
            fact("Pairing key", "ends in \(offer.tokenEnding)", isCode: true)
        }
        .background(cx.bgSunken, in: .rect(cornerRadius: Radius.box))
        ForEach(PairingRules.warnings(offer), id: \.text) { line in
            Text(line.text).font(CxFont.label).foregroundStyle(line.isAttention ? cx.attention : cx.textSecondary)
        }
        VStack(spacing: Space.x4) {
            Button(action: confirm) {
                if isChecking {
                    HStack(spacing: Space.x8) {
                        CxRing().frame(width: 16, height: 16)
                        Text("Pairing…")
                    }
                } else {
                    Text("Pair with \(PairingRules.name(for: offer))")
                }
            }
            .buttonStyle(CxButtonStyle()).disabled(isChecking)
            Button(offer.source == .manual ? "Change the address" : "Scan again", action: again).buttonStyle(TextButtonStyle()).disabled(isChecking)
        }
    }

    private func fact(_ label: String, _ value: String, isCode: Bool = false) -> some View {
        let layout = largeText ? AnyLayout(VStackLayout(alignment: .leading, spacing: Space.x2)) : AnyLayout(HStackLayout(spacing: Space.x12))
        return layout {
            Text(label).font(CxFont.label).foregroundStyle(cx.textMuted)
            if !largeText { Spacer(minLength: 0) }
            if isCode { Text(value).cxMonoSmall().foregroundStyle(cx.textPrimary) } else { Text(value).font(CxFont.label).foregroundStyle(cx.textPrimary) }
        }
        .frame(maxWidth: .infinity, minHeight: 40, alignment: .leading)
        .padding(.horizontal, Space.x14)
        .accessibilityElement(children: .combine)
    }
}

/// Which of the five checks failed.
private struct FailedCard: View {
    let offer: PairingOffer
    let lines: [PairingCheckLine]
    let confirm: () -> Void
    let again: () -> Void
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @State private var hasCopied = false

    var body: some View {
        CardHead(offer: offer, note: "Not paired") {}
        if lines.isEmpty {
            Text(PairingRules.full).font(CxFont.body).foregroundStyle(cx.textPrimary)
        } else {
            CheckList(lines: lines, update: update).padding(.horizontal, -Space.x14)
        }
        VStack(spacing: Space.x4) {
            Button("Try again", action: confirm).buttonStyle(CxButtonStyle())
            if !lines.isEmpty {
                Button(hasCopied ? "Copied" : "Copy details") {
                    Clipboard.copy(PairingRules.details(lines))
                    hasCopied = true
                }
                .buttonStyle(TextButtonStyle())
            }
            Button(offer.source == .manual ? "Change the address" : "Scan again", action: again).buttonStyle(TextButtonStyle())
        }
    }

    /// Only a bridge that is too old can be updated from here; one that is too new needs a newer app.
    private var update: (() -> Void)? {
        guard PairingRules.needsBridgeUpdate(lines) else { return nil }
        return { if let id = model.keep(offer) { model.router.show(.bridgeUpdate(id)) } }
    }
}

private struct PairedCard: View {
    let id: ComputerID
    let name: String
    let agents: [String]
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.cx) private var cx

    var body: some View {
        VStack(spacing: Space.x8) {
            Image(systemName: "checkmark.circle.fill").font(.system(size: 28)).foregroundStyle(cx.done).accessibilityHidden(true)
            Text("Paired with \(name)").font(CxFont.cardTitle).foregroundStyle(cx.textPrimary)
            Text(PairingRules.ready(agents)).font(CxFont.label).foregroundStyle(cx.textMuted)
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        VStack(spacing: Space.x4) {
            Button("Start a session") { model.router.show(.newSession(computer: id, cwd: nil, text: nil)) }.buttonStyle(CxButtonStyle())
            Button("Done") { dismiss() }.buttonStyle(TextButtonStyle())
        }
    }
}
