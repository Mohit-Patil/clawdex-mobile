import ClawdexKit
import SwiftUI

/// The question card. It takes the composer's place, because the answer is the next message. UI spec: 5.11 and 6.3.
struct QuestionCard: View {
    let request: Request
    let position: Int
    let total: Int
    let feed: SessionFeed
    /// "Hide question" was tapped: a bar in the card's place, and the screen draws the composer under it. The answers stay here.
    var isHidden: Binding<Bool> = .constant(false)
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.isLargeText) private var largeText
    @State private var answers: [String: AnswerValue] = [:]
    /// What is typed into number fields: "1." is no number yet and must not be taken away.
    @State private var numbers: [String: String] = [:]

    var body: some View {
        ZStack {
            if isHidden.wrappedValue {
                CardBar(symbol: "questionmark.bubble.fill", text: "Question waiting", button: "Answer", isPrimary: true) { isHidden.wrappedValue = false }
            } else {
                card
            }
        }
        .onAppear(perform: fill)
    }

    private var card: some View {
        let computer = model.computer(feed.ref.computer)?.computer.name ?? "the computer"
        return VStack(alignment: .leading, spacing: Space.x16) {
            VStack(alignment: .leading, spacing: 0) {
                CardEyebrow(symbol: "questionmark.bubble.fill", text: RequestRules.eyebrow(request), position: position, total: total) {
                    if feed.isOnline { decline }
                }
                if shown.isEmpty { Text(request.title).font(CxFont.headline).foregroundStyle(cx.textPrimary) }
            }
            ForEach(shown) { field in question(field) }
            if let failure = feed.answerFailure { Text(failure).font(CxFont.label).foregroundStyle(cx.failed) }
            if feed.isOnline { footer } else {
                Text(Wording.reconnectToAnswer(computer)).font(CxFont.label).foregroundStyle(cx.textSecondary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(Space.x14)
        .cxCard()
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(AccessID.questionCard)
    }

    private var fields: [QuestionField] { if case .question(let fields) = request.body { fields } else { [] } }
    /// The free text of a choice is drawn inside the choice.
    private var shown: [QuestionField] {
        let others = Set(fields.compactMap(\.otherFieldID))
        return fields.filter { !others.contains($0.id) }
    }
    private var isSending: Bool { feed.answering == request.id }

    /// The agent's defaults, and "no" for a switch: it shows that, so that is what is sent.
    private func fill() {
        guard answers.isEmpty else { return }
        for field in fields {
            if let value = field.defaultValue { answers[field.id] = value } else if field.kind == .boolean { answers[field.id] = .flag(false) }
            if case .number(let number)? = field.defaultValue { numbers[field.id] = number == number.rounded() ? String(Int(number)) : String(number) }
        }
    }

    // MARK: - The parts

    private var decline: some View {
        let words = RequestRules.decline(request)
        return HStack(spacing: Space.x6) {
            if let caption = words.caption { Text(caption).font(CxFont.caption).foregroundStyle(cx.textMuted) }
            Button { answer(.decline) } label: { Text(words.label).font(CxFont.label).foregroundStyle(cx.accent).fixedSize().frame(minWidth: 44, minHeight: 44).contentShape(.rect) }
                .buttonStyle(.plain)
                .disabled(isSending)
        }
    }

    private func question(_ field: QuestionField) -> some View {
        VStack(alignment: .leading, spacing: Space.x8) {
            if field.kind == .boolean {
                Toggle(isOn: Binding(get: { answers[field.id] == .flag(true) }, set: { answers[field.id] = .flag($0) })) { heading(field) }
            } else {
                heading(field)
            }
            switch field.kind {
            case .boolean: EmptyView()
            case .choice, .multi:
                VStack(spacing: 0) {
                    ForEach(Array(field.options.enumerated()), id: \.element.id) { index, option in
                        if index > 0 { Rectangle().fill(cx.separator).frame(height: 0.5) }
                        choice(option, of: field)
                    }
                }
                if let other = field.otherFieldID { otherField(other, of: field) }
            case .text: CxTextField(placeholder: "Your answer", text: text(field.id), secure: field.isSecret)
            case .number: CxTextField(placeholder: "Number", text: number(field.id)).keyboardType(.decimalPad)
            }
        }
    }

    private func heading(_ field: QuestionField) -> some View {
        VStack(alignment: .leading, spacing: Space.x4) {
            Text(field.title).font(shown.count == 1 ? CxFont.headline : CxFont.rowStrong).foregroundStyle(cx.textPrimary)
            if let detail = field.detail, !detail.isEmpty { Text(detail).cxDetail().foregroundStyle(cx.textMuted) }
        }
        .fixedSize(horizontal: false, vertical: true)
        .accessibilityAddTraits(.isHeader)
    }

    private func choice(_ option: QuestionOption, of field: QuestionField) -> some View {
        let isOn = isChosen(option, of: field)
        return Button { toggle(option, of: field) } label: {
            HStack(alignment: .top, spacing: Space.x12) {
                CheckCircle(isOn: isOn, square: field.kind == .multi)
                VStack(alignment: .leading, spacing: Space.x2) {
                    Text(option.title).font(CxFont.row).fontWeight(.medium).foregroundStyle(cx.textPrimary)
                    if let detail = option.detail, !detail.isEmpty { Text(detail).font(CxFont.label).foregroundStyle(cx.textMuted) }
                }
                .multilineTextAlignment(.leading)
                Spacer(minLength: 0)
            }
            .padding(.vertical, 11)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isOn ? .isSelected : [])
        .sensoryFeedback(.selection, trigger: isOn)
    }

    private func otherField(_ id: String, of field: QuestionField) -> some View {
        HStack(spacing: Space.x8) {
            Image(systemName: "pencil").font(CxFont.body).foregroundStyle(cx.textMuted).accessibilityHidden(true)
            TextField("Something else…", text: Binding(get: { text(id).wrappedValue }, set: { typed in
                text(id).wrappedValue = typed
                if field.kind == .choice, !typed.isEmpty { answers[field.id] = nil }
            }))
            .font(CxFont.body)
            .foregroundStyle(cx.textPrimary)
        }
        .padding(.horizontal, Space.x14)
        .frame(minHeight: 46)
        .background(cx.bgRaised, in: .rect(cornerRadius: Radius.field))
    }

    private var footer: some View {
        HStack(spacing: Space.x10) {
            round("chevron.down", label: "Hide question") { isHidden.wrappedValue = true }
            Button { answer(.answers(answers)) } label: {
                if isSending { CxRing().frame(width: 20, height: 20) } else { Text("Send answer").lineLimit(1).minimumScaleFactor(0.7) }
            }
            .buttonStyle(CxButtonStyle())
            .disabled(isSending || !RequestRules.canSend(fields, answers: answers))
            if feed.turnRunning, feed.head.can.stop, !largeText { round("stop.fill", label: "Stop") { Task { await feed.stop() } } }
        }
    }

    private func round(_ symbol: String, label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: symbol).font(CxFont.headline).foregroundStyle(cx.textPrimary).frame(width: 44, height: 44).contentShape(.circle) }
            .buttonStyle(.plain)
            .cxGlass(in: Circle(), interactive: true)
            .accessibilityLabel(Text(verbatim: label))
    }

    // MARK: - The answers

    private func answer(_ choice: RequestChoice) {
        // The card takes the composer's place: a tap that was meant for Send must not answer.
        guard RequestRules.acceptsTaps(arrivedAt: feed.arrivedAt[request.id] ?? .distantPast, now: model.env.now()) else { return }
        Task { await feed.answer(request.id, choice) }
    }

    private func isChosen(_ option: QuestionOption, of field: QuestionField) -> Bool {
        switch answers[field.id] {
        case .text(let value)?: value == option.value
        case .list(let values)?: values.contains(option.value)
        default: false
        }
    }

    private func toggle(_ option: QuestionOption, of field: QuestionField) {
        guard field.kind == .multi else {
            answers[field.id] = .text(option.value)
            if let other = field.otherFieldID { answers[other] = nil }
            return
        }
        var values: [String] = if case .list(let held)? = answers[field.id] { held } else { [] }
        if let index = values.firstIndex(of: option.value) { values.remove(at: index) } else { values.append(option.value) }
        answers[field.id] = .list(values)
    }

    private func text(_ id: String) -> Binding<String> {
        Binding(get: { if case .text(let text)? = answers[id] { text } else { "" } }, set: { answers[id] = .text($0) })
    }

    private func number(_ id: String) -> Binding<String> {
        Binding(get: { numbers[id] ?? "" }, set: { typed in
            numbers[id] = typed
            // The decimal pad writes the separator of the phone's region.
            answers[id] = Double(typed.replacingOccurrences(of: ",", with: ".")).map(AnswerValue.number)
        })
    }
}

/// A request card that gave way: a glass bar 44 high with its glyph, its words and the button that brings the card back.
struct CardBar: View {
    let symbol: String
    let text: String
    let button: String
    var isPrimary = false
    let action: () -> Void
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: Space.x8) {
            Image(systemName: symbol).font(CxFont.choice).foregroundStyle(cx.attention).accessibilityHidden(true)
            Text(text).font(CxFont.labelStrong).foregroundStyle(cx.textPrimary)
            Spacer(minLength: Space.x8)
            Button(button, action: action).buttonStyle(CxButtonStyle(kind: isPrimary ? .primary : .secondary, small: true))
        }
        .padding(.leading, Space.x14)
        .padding(.trailing, 5)
        .frame(minHeight: 44)
        .cxGlass(in: Capsule())
        .accessibilityElement(children: .contain)
    }
}
