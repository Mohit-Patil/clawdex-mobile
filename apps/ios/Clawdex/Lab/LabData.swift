#if DEBUG
import ClawdexKit
import SwiftUI

/// Round K: four containers, the same rows, the same tests. `-LabList A|B|Bn|C|D` starts here instead of the shell.
nonisolated enum Lab {
    static let variant = UserDefaults.standard.string(forKey: "LabList")
    static let grows = UserDefaults.standard.bool(forKey: "LabGrow")
    static let log = ProcessInfo.processInfo.environment["LAB_LOG"]
}

/// One paragraph, step or message: one `Text`.
@Observable final class LabBlock: Identifiable {
    enum Kind { case step, user, prose }
    let id: String, kind: Kind
    var text: String
    init(_ id: String, _ kind: Kind, _ text: String) { self.id = id; self.kind = kind; self.text = text }
}

struct LabRow: Identifiable {
    let id: String
    var blocks: [LabBlock]
}

@Observable final class LabData {
    static let shared = LabData()
    var path: [String] = []
    private(set) var rows: [LabRow] = (0..<300).map { LabData.row($0, "x") }
    @ObservationIgnored private(set) var words = 0
    @ObservationIgnored private var timer: DispatchSourceTimer?

    private static let pool = "the list keeps its place while text comes in above and below the row that you read and every word is drawn where it was before so nothing on the screen moves unless a finger moves it".split(separator: " ").map(String.init)
    static func text(_ count: Int, _ seed: Int) -> String { (0..<count).map { pool[($0 * 7 + seed * 3 + $0 / 5) % pool.count] }.joined(separator: " ") + "." }

    /// One-line steps, messages, paragraphs, three rows of 40 lines, a finished answer of 40 blocks, the growing answer last.
    static func row(_ i: Int, _ name: String) -> LabRow {
        let id = "\(name)-\(i)"
        func one(_ kind: LabBlock.Kind, _ text: String) -> LabRow { LabRow(id: id, blocks: [LabBlock(id + "/0", kind, text)]) }
        switch i {
        case 40, 160, 280: return one(.prose, (1...40).map { "Row \(i), line \($0) of 40." }.joined(separator: "\n"))
        case 290: return LabRow(id: id, blocks: (0..<40).map { LabBlock("\(id)/\($0)", .prose, "Block \($0). " + text(12 + $0 * 17 % 50, $0)) })
        case 299: return LabRow(id: id, blocks: (0..<12).map { LabBlock("\(id)/\($0)", .prose, "Paragraph \($0). " + text(30 + $0 * 11 % 30, $0)) })
        default:
            if i % 5 == 0 { return one(.prose, "Row \(i). " + text(10 + i * 13 % 70, i)) }
            if i % 20 == 4 { return one(.user, "Message \(i). " + text(4 + i % 17, i)) }
            return one(.step, "Read Sources/Engine/File\(i).swift")
        }
    }

    /// 20 words a second from a background queue, as the network would bring them. A new paragraph every 60 words.
    func grow(_ on: Bool) {
        timer?.cancel(); timer = nil
        guard on else { return }
        let timer = DispatchSource.makeTimerSource(queue: .global(qos: .userInitiated))
        timer.schedule(deadline: .now(), repeating: .milliseconds(50), leeway: .milliseconds(1))
        timer.setEventHandler { @Sendable in DispatchQueue.main.async { MainActor.assumeIsolated { LabData.shared.word() } } }
        timer.resume(); self.timer = timer
    }
    private func word() {
        words += 1
        let last = rows.count - 1
        if words % 60 == 1 { rows[last].blocks.append(LabBlock("x-299/\(rows[last].blocks.count)", .prose, "word\(words)")) }
        else { rows[last].blocks.last?.text += words % 9 == 0 ? " word\(words)" : " " + Self.pool[words % Self.pool.count] }
    }
    func insertAbove() { rows.insert(contentsOf: (0..<100).map { Self.row($0, "old") }, at: 0) }
}

/// Draws one block. The same in all containers.
struct LabBlockView: View {
    let block: LabBlock
    @Environment(\.cx) private var cx
    var body: some View {
        Group {
            switch block.kind {
            case .step: Text(block.text).font(CxFont.choice).foregroundStyle(cx.textSecondary)
            case .prose: Text(block.text).font(CxFont.body).foregroundStyle(cx.textPrimary)
            case .user: Text(block.text).font(CxFont.body).foregroundStyle(cx.textPrimary).padding(.vertical, 9).padding(.horizontal, 13)
                .background(cx.bgRaised, in: .rect(cornerRadius: Radius.bubble))
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: block.kind == .user ? .trailing : .leading)
        .background(LabMark(id: block.id))
    }
}

/// A row as one piece: A and C.
struct LabRowView: View {
    let row: LabRow
    var body: some View { VStack(alignment: .leading, spacing: Space.x12) { ForEach(row.blocks) { LabBlockView(block: $0) } } }
}

struct LabLatest: View {
    let action: () -> Void
    @Environment(\.cx) private var cx
    var body: some View {
        Button { LabProbe.shared.latestRan(); action() } label: {
            Image(systemName: "chevron.down").font(.system(size: 17, weight: .semibold)).frame(width: 40, height: 40)
        }
        .buttonStyle(.plain).foregroundStyle(cx.textPrimary).cxGlass(in: Circle(), interactive: true).padding(.bottom, Space.x8)
        .accessibilityLabel("Scroll to latest").accessibilityIdentifier(AccessID.threadLatest)
    }
}

struct LabRoot: View {
    @Bindable private var data = LabData.shared
    @Environment(\.cx) private var cx
    var body: some View {
        NavigationStack(path: $data.path) {
            cx.bgScreen.ignoresSafeArea().navigationTitle("Lab").navigationDestination(for: String.self) { _ in LabScreen(data: data) }
        }
        .task { LabProbe.shared.start() } // not in `onAppear`: the link must not change during an update
    }
}

struct LabScreen: View {
    let data: LabData
    @State private var draft = ""
    @Environment(\.cx) private var cx
    var body: some View {
        Group {
            switch Lab.variant {
            case "B": LabLazy(data: data, isByBlock: true)
            case "Bn": LabLazy(data: data, isByBlock: true, awayAnchor: nil)
            case "C": LabPlain(data: data)
            case "D": LabCollection(data: data)
            default: LabLazy(data: data, isByBlock: false)
            }
        }
        .overlay(alignment: .top) { Color.clear.frame(height: 0).background(LabMark(id: "top")) }
        .safeAreaBar(edge: .bottom, spacing: 0) {
            TextField("Message", text: $draft, axis: .vertical).lineLimit(1...6).font(CxFont.body).padding(.vertical, 13).padding(.horizontal, 16)
                .accessibilityIdentifier(AccessID.composerField)
                .cxGlass(in: RoundedRectangle(cornerRadius: Radius.ask, style: .continuous))
                .padding(.horizontal, Space.floating)
                .background(LabMark(id: "composer"))
        }
        .background(cx.bgScreen)
        .navigationTitle("Lab \(Lab.variant ?? "")").toolbarTitleDisplayMode(.inline)
    }
}
#endif
