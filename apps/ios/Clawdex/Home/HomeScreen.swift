import ClawdexKit
import SwiftUI

/// Home: the session list grouped by what needs the person. The root of the Sessions tab on a phone, the sidebar in panes.
/// UI spec: 6.1 Home, 5.7 Session row.
struct HomeScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.cx) private var cx
    @Environment(\.shellLayout) private var layout
    @State private var isSearching = false
    @State private var isEarlierOpen = false
    @FocusState private var fieldHasFocus: Bool

    var body: some View {
        List {
            Group {
                if !showsSearch { HomeChips().padding(.top, Space.x4) }
                if let news = model.banner { BannerBar(news.title == "Back online", title: news.title, text: news.text, isCard: true).modifier(HomeCard()) }
                ForEach(notices) { NoticeCard(notice: $0) }
                ForEach(model.home.sections) { section in
                    if section.kind == .earlier {
                        earlier(section)
                    } else {
                        SectionHeader(title: section.title, count: section.rows.count)
                        rows(of: section)
                    }
                }
                if hasOlder, isEarlierShown || !model.home.sections.contains(where: { $0.kind == .earlier }) {
                    Button("Show older sessions") { Task { for store in model.computers { await store.loadMoreSessions() } } }
                        .buttonStyle(.plain)
                        .font(CxFont.row)
                        .foregroundStyle(cx.accent)
                        .frame(maxWidth: .infinity, minHeight: 44)
                }
                if model.isSample { sampleFooter }
            }
            .listRowInsets(EdgeInsets())
            .listRowSeparator(.hidden)
            .listRowBackground(Color.clear)
        }
        .listStyle(.plain)
        .environment(\.defaultMinListRowHeight, 0)
        .scrollContentBackground(.hidden)
        .scrollDismissesKeyboard(.immediately)
        .refreshable {
            let online = model.computers.filter(\.isOnline)
            for store in online { _ = try? await store.call(LoadSessions(refresh: true)) }
        }
        .accessibilityIdentifier(AccessID.homeList)
        .overlay { placeholder }
        .showsRefusedActions()
        .background(layout == .phone ? cx.bgScreen : cx.bgSheet)
        .safeAreaBar(edge: .top) { if showsSearch { searchField } }
        .rootHeader("Sessions", sample: model.isSample) { if layout == .phone { headerButtons } }
        // In the sidebar the name needs the width, so the buttons have a row of their own above it.
        .safeAreaBar(edge: .top) {
            if layout != .phone {
                HStack(spacing: 0) {
                    // Only a thread has the button that brings the sidebar back.
                    if model.router.tab == .sessions, model.router.selectedSession != nil {
                        Button { withAnimation { model.router.sidebarHidden = true } } label: { BarGlyph(symbol: "sidebar.left") }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Hide sidebar")
                    }
                    Spacer(minLength: 0)
                    headerButtons
                }
                .padding(.horizontal, Space.x8)
                .padding(.top, Space.x6)
            }
        }
        .safeAreaBar(edge: .bottom) { if layout != .phone { SidebarFoot() } }
        .dockBar()
        .onChange(of: fieldHasFocus) { _, focused in model.router.searchFocused = focused }
        .onDisappear { model.router.searchFocused = false }
        .task(id: model.home.search) {
            let words = model.home.search
            guard !words.trimmingCharacters(in: .whitespaces).isEmpty else { return }
            await model.env.sleep(0.3)
            for store in model.computers where !Task.isCancelled { await store.search(words) }
        }
    }

    // MARK: - The list

    private func rows(of section: HomeSection) -> some View {
        ForEach(section.rows) { row in
            let index = section.rows.firstIndex { $0.id == row.id } ?? 0
            let isLast = index == section.rows.count - 1
            Button { model.router.open(row.ref) } label: { SessionRowView(row: row) }
                .buttonStyle(ListRowButtonStyle(isSelected: isSelected(row)))
                .overlay(alignment: .bottom) {
                    if !isLast, !isSelected(row), !isSelected(section.rows[index + 1]) { cx.separator.frame(height: 0.5).padding(.leading, 60) }
                }
                .sessionActions(for: row)
                .accessibilityAddTraits(isSelected(row) ? .isSelected : [])
                .accessibilityIdentifier(AccessID.session(row.ref.session.rawValue))
        }
    }

    private func isSelected(_ row: HomeRow) -> Bool { layout != .phone && model.router.selectedSession == row.ref }

    /// Older sessions stay folded, unless they are all there is or a search found them.
    private var isEarlierShown: Bool { isEarlierOpen || model.home.sections.count == 1 || !model.home.search.isEmpty }

    @ViewBuilder private func earlier(_ section: HomeSection) -> some View {
        Button { withAnimation { isEarlierOpen.toggle() } } label: {
            HStack {
                Text(HomeRules.shelf(section.rows.count)).font(CxFont.labelStrong)
                Spacer(minLength: Space.x8)
                Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).rotationEffect(.degrees(isEarlierShown ? 90 : 0)).accessibilityHidden(true)
            }
            .foregroundStyle(cx.textMuted)
            .padding(.horizontal, Space.page)
            .frame(minHeight: 48)
            .contentShape(.rect)
        }
        .buttonStyle(ListRowButtonStyle())
        .accessibilityValue(isEarlierShown ? "Expanded" : "Collapsed")
        if isEarlierShown { rows(of: section) }
    }

    /// The bridge has older sessions than the phone holds.
    private var hasOlder: Bool { !model.home.sections.isEmpty && model.computers.contains { $0.hasMoreSessions && $0.isOnline } }

    /// Without rows the empty state speaks for the first computer in trouble; its card would say the same twice.
    private var notices: [HomeNotice] {
        if case .unreachable? = model.home.empty { return [] }
        return HomeRules.cards(model.home.notices)
    }

    private var sampleFooter: some View {
        VStack(spacing: 0) {
            Text("These are sample sessions.").font(CxFont.label).foregroundStyle(cx.textMuted)
            Button("Pair a computer") { model.router.present(.pairing(.scan)) }.buttonStyle(.plain).font(CxFont.row).foregroundStyle(cx.accent).frame(minHeight: 44)
        }
        .frame(maxWidth: .infinity)
        .padding(.top, Space.x20)
    }

    @ViewBuilder private var placeholder: some View {
        if model.computers.isEmpty {
            EmptyState(title: "Pair a computer to start", message: "Clawdex runs agents on your own computer.") {
                VStack(spacing: Space.x8) {
                    Button("Scan QR code") { model.router.present(.pairing(.scan)) }.buttonStyle(CxButtonStyle(small: true))
                    Button("Enter the address by hand") { model.router.present(.pairing(.manual)) }.buttonStyle(CxButtonStyle(kind: .secondary, small: true))
                }
            }
        } else if let empty = model.home.empty {
            HomeEmptyView(empty: empty)
        }
    }

    // MARK: - The header

    private var showsSearch: Bool { isSearching || !model.home.search.isEmpty }

    @ViewBuilder private var headerButtons: some View {
        Button { isSearching = true } label: { BarGlyph(symbol: "magnifyingglass") }
            .buttonStyle(.plain)
            .keyboardShortcut("f", modifiers: .command)
            .accessibilityLabel("Search sessions")
        FilterMenu()
        if layout != .phone {
            Button { model.router.present(.newSession(computer: nil, cwd: nil, text: nil)) } label: { BarGlyph(symbol: "plus") }
                .buttonStyle(.plain)
                .accessibilityLabel("New session")
                .accessibilityIdentifier(AccessID.dockNew)
        }
    }

    private var searchField: some View {
        @Bindable var home = model.home
        return HStack(spacing: Space.x12) {
            HStack(spacing: Space.x8) {
                Image(systemName: "magnifyingglass").font(.system(size: 16)).foregroundStyle(cx.textMuted).accessibilityHidden(true)
                TextField(text: $home.search) { Text("Search sessions").foregroundStyle(cx.textMuted) }
                    .font(CxFont.body)
                    .foregroundStyle(cx.textPrimary)
                    .focused($fieldHasFocus)
                    .submitLabel(.search)
                    .autocorrectionDisabled()
                if !home.search.isEmpty {
                    Button { home.search = "" } label: { Image(systemName: "xmark.circle.fill").font(.system(size: 16)).foregroundStyle(cx.textMuted).frame(width: 44, height: 44).contentShape(.rect) }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Clear")
                        .padding(.trailing, -Space.x14)
                }
            }
            .padding(.horizontal, Space.x14)
            .frame(minHeight: 46)
            .background(cx.bgRaised, in: .rect(cornerRadius: Radius.field))
            Button("Cancel") {
                home.search = ""
                isSearching = false
                fieldHasFocus = false
            }
            .buttonStyle(.plain)
            .font(CxFont.row)
            .foregroundStyle(cx.accent)
            .frame(minHeight: 44)
        }
        .padding(.horizontal, Space.page)
        .padding(.vertical, Space.x4)
        .onAppear { if isSearching { fieldHasFocus = true } }
    }
}

/// Group by, "Mark all as seen", the archive, and in the sidebar the agent, whose chip has no room there.
private struct FilterMenu: View {
    @Environment(AppModel.self) private var model
    @Environment(\.shellLayout) private var layout

    var body: some View {
        @Bindable var home = model.home
        Menu {
            if layout != .phone {
                Menu("Agent") { AgentPicker() }
            }
            Picker("Group by", selection: $home.filter.grouping) {
                Text("Status").tag(HomeGrouping.status)
                Text("Project").tag(HomeGrouping.project)
                if model.computers.count > 1 { Text("Computer").tag(HomeGrouping.computer) }
            }
            .pickerStyle(.menu)
            Divider()
            Button("Mark all as seen", systemImage: "checkmark.circle") { Task { await model.markAllSeen() } }
            Button("Archived sessions", systemImage: "archivebox") {
                // Beside the sidebar the conversation has no stack for it; the Settings pane has.
                if layout == .phone { model.router.sessionsPath = [.archived] } else {
                    model.router.tab = .settings
                    model.router.settingsPath = [.archived]
                }
            }
        } label: {
            BarGlyph(symbol: "line.3.horizontal.decrease")
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Filter")
        .accessibilityIdentifier(AccessID.homeFilter)
    }
}

private struct AgentPicker: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var home = model.home
        Picker("Agent", selection: $home.filter.agent) {
            Text("All agents").tag(AgentID?.none)
            ForEach(model.agentsOfHome) { Text(verbatim: $0.name).tag(AgentID?.some($0.id)) }
        }
        .pickerStyle(.inline)
        .labelsHidden()
    }
}

private extension AppModel {
    /// Every agent of every computer, once.
    var agentsOfHome: [Agent] {
        computers.flatMap(\.agents).reduce(into: []) { found, agent in if !found.contains(where: { $0.id == agent.id }) { found.append(agent) } }
    }
}

/// The glass circle around a symbol of a root header.
private struct BarGlyph: View {
    let symbol: String
    @Environment(\.cx) private var cx

    var body: some View {
        Image(systemName: symbol).font(.system(size: 19, weight: .medium)).foregroundStyle(cx.textPrimary)
            .frame(width: 44, height: 44)
            .contentShape(.circle)
            .cxGlass(in: Circle(), interactive: true)
    }
}

/// A row that is one target across the list: `bgRaised` while pressed, `bgSelected` when its session is open beside it.
struct ListRowButtonStyle: ButtonStyle {
    var isSelected = false
    @Environment(\.cx) private var cx

    func makeBody(configuration: Configuration) -> some View {
        configuration.label.background {
            if isSelected {
                RoundedRectangle(cornerRadius: Radius.field, style: .continuous).fill(cx.bgSelected).padding(.horizontal, Space.x8)
            } else if configuration.isPressed {
                cx.bgRaised.opacity(0.6)
            }
        }
    }
}

// MARK: - Chips

private struct HomeChips: View {
    @Environment(AppModel.self) private var model
    @Environment(\.shellLayout) private var layout
    @Environment(\.isLargeText) private var largeText
    @Environment(\.cx) private var cx

    var body: some View {
        if largeText {
            FlowLayout(spacing: Space.x8) { chips }.padding(.horizontal, Space.page)
        } else {
            ScrollView(.horizontal) { HStack(spacing: Space.x8) { chips }.padding(.horizontal, Space.page) }.scrollIndicators(.hidden)
        }
    }

    @ViewBuilder private var chips: some View {
        @Bindable var home = model.home
        if !model.computers.isEmpty { computerChip }
        let projects = HomeRules.projects(home.projects)
        if !projects.isEmpty {
            Menu {
                Picker("Project", selection: $home.filter.project) {
                    Text("All projects").tag(String?.none)
                    ForEach(projects, id: \.path) { Text(verbatim: $0.name).tag(String?.some($0.path)) }
                }
                .pickerStyle(.inline)
                .labelsHidden()
            } label: {
                let chosen = projects.first { $0.path == home.filter.project }
                Chip(text: chosen?.name ?? "All projects", isOn: chosen != nil, isCode: chosen != nil, opensMenu: true)
            }
            .buttonStyle(.plain)
        }
        if layout == .phone, !model.agentsOfHome.isEmpty {
            Menu { AgentPicker() } label: {
                let chosen = model.agentsOfHome.first { $0.id == home.filter.agent }
                Chip(text: chosen?.name ?? "All agents", isOn: chosen != nil, opensMenu: true)
            }
            .buttonStyle(.plain)
        }
    }

    private var computerChip: some View {
        @Bindable var home = model.home
        let all = HomeRules.computers(model.computers.map { ($0.computer.name, $0.link) })
        let chosen = model.computers.first { $0.id == home.filter.computer }
        let reach = chosen.map { HomeRules.computers([($0.computer.name, $0.link)]).reach } ?? all.reach
        return Menu {
            Button { home.filter.computer = nil } label: { if chosen == nil { Label("All computers", systemImage: "checkmark") } else { Text("All computers") } }
            ForEach(model.computers) { store in
                Button { home.filter.computer = store.id } label: {
                    Text(verbatim: store.computer.name)
                    Text(verbatim: HomeRules.state(store.link, savedAt: store.savedAt.map(model.clock)))
                    if store.id == chosen?.id { Image(systemName: "checkmark") }
                }
            }
            Divider()
            Button("Add a computer…", systemImage: "plus") { model.router.present(.pairing(.scan)) }
        } label: {
            Chip(text: chosen?.computer.name ?? all.text, isOn: chosen != nil, opensMenu: true) {
                if reach == .none {
                    Circle().stroke(cx.controlOutline, lineWidth: 1.5).frame(width: 8, height: 8)
                } else {
                    Circle().fill(reach == .all ? cx.done : cx.attention).frame(width: 8, height: 8)
                }
            }
        }
        .buttonStyle(.plain)
    }
}

extension AppModel {
    /// A clock time as this phone shows it.
    func clock(_ date: Date) -> String { Wording.clock(date, now: env.now(), calendar: env.calendar, twelveHour: env.twelveHourClock) }
}

/// A chip, 32 high in a target of 44 (UI spec 5.4).
struct Chip<Lead: View>: View {
    let text: String
    var isOn = false
    var isCode = false
    var isOutlined = false
    var opensMenu = false
    @ViewBuilder var lead: Lead
    @Environment(\.cx) private var cx

    var body: some View {
        HStack(spacing: Space.x6) {
            lead
            if isCode { Text(verbatim: text).cxMonoSmall(.medium).lineLimit(1) } else { Text(verbatim: text).font(CxFont.label).fontWeight(.medium).lineLimit(1) }
            if opensMenu { Image(systemName: "chevron.down").font(.system(size: 11, weight: .semibold)).accessibilityHidden(true) }
        }
        .foregroundStyle(isOn ? cx.onProminent : cx.textSecondary)
        .padding(.horizontal, Space.x12)
        .frame(minHeight: 32)
        .background(isOn ? cx.prominent : isOutlined ? .clear : cx.bgRaised, in: .capsule)
        .overlay { if isOutlined { Capsule().stroke(cx.border, lineWidth: 1) } }
        .frame(minWidth: 44, minHeight: 44)
        .contentShape(.rect)
    }
}

extension Chip where Lead == EmptyView {
    init(text: String, isOn: Bool = false, isCode: Bool = false, isOutlined: Bool = false, opensMenu: Bool = false) {
        self.init(text: text, isOn: isOn, isCode: isCode, isOutlined: isOutlined, opensMenu: opensMenu) { EmptyView() }
    }
}

/// Views in a line that goes on in the next one when the width is used up.
struct FlowLayout: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        let spots = spots(for: subviews, in: width)
        let end = spots.map { $0.maxY }.max() ?? 0
        return CGSize(width: width.isFinite ? width : spots.map { $0.maxX }.max() ?? 0, height: end)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (view, spot) in zip(subviews, spots(for: subviews, in: bounds.width)) {
            view.place(at: CGPoint(x: bounds.minX + spot.minX, y: bounds.minY + spot.minY), proposal: ProposedViewSize(spot.size))
        }
    }

    private func spots(for subviews: Subviews, in width: CGFloat) -> [CGRect] {
        var spots: [CGRect] = [], x: CGFloat = 0, y: CGFloat = 0, line: CGFloat = 0
        for view in subviews {
            let wanted = view.sizeThatFits(.unspecified), size = CGSize(width: min(wanted.width, width), height: wanted.height)
            if x > 0, x + size.width > width {
                x = 0
                y += line
                line = 0
            }
            spots.append(CGRect(x: x, y: y, width: size.width, height: size.height))
            x += size.width + spacing
            line = max(line, size.height)
        }
        return spots
    }
}

// MARK: - Cards and empty states

private struct HomeCard: ViewModifier {
    func body(content: Content) -> some View { content.padding(.horizontal, Space.page).padding(.vertical, Space.x4) }
}

/// A computer that is not connected. It counts down to the next try.
private struct NoticeCard: View {
    let notice: HomeNotice
    @Environment(AppModel.self) private var model

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { _ in
            let copy = HomeRules.card(notice, now: model.env.now(), savedAt: notice.savedAt.map(model.clock))
            BannerBar(symbol: notice.failure.needsPerson ? "exclamationmark.triangle.fill" : "wifi.slash", tone: notice.failure == .unauthorized ? .failed : .attention,
                      title: copy.text, text: copy.detail, button: copy.action.label, action: { model.act(on: notice) }, isCard: true)
        }
        .modifier(HomeCard())
    }
}

/// What home shows in place of an empty list (`HomeEmpty`). A computer that cannot be reached says so in its own
/// words and offers its own button; "New session" is offered only when a computer answered.
struct HomeEmptyView: View {
    let empty: HomeEmpty
    @Environment(AppModel.self) private var model

    var body: some View {
        switch empty {
        case .noResults:
            EmptyState(title: "No sessions match", message: "Nothing fits the search or the filter.") {
                Button("Clear") {
                    let grouping = model.home.filter.grouping
                    model.home.search = ""
                    model.home.filter = HomeFilter()
                    model.home.filter.grouping = grouping
                }
                .buttonStyle(CxButtonStyle(kind: .secondary, small: true))
            }
        case .unreachable(let notice):
            TimelineView(.periodic(from: .now, by: 1)) { _ in
                let copy = HomeRules.card(notice, now: model.env.now(), savedAt: nil)
                EmptyState(title: copy.text, message: copy.detail ?? "Your sessions show here when \(notice.computerName) answers.") {
                    if let label = copy.action.label {
                        Button(label) { model.act(on: notice) }.buttonStyle(CxButtonStyle(small: true))
                    }
                }
            }
        case .connecting: HomeSkeleton()
        case .noSessions:
            EmptyState(title: "No sessions yet", message: "Start one here, or pick up one that you started in a terminal.") {
                Button("New session") { model.router.present(.newSession(computer: nil, cwd: nil, text: nil)) }.buttonStyle(CxButtonStyle(small: true))
            }
        }
    }
}

/// Six rows whose text has not arrived. A connection that answers within 0.3 s shows none of them.
private struct HomeSkeleton: View {
    @Environment(\.cx) private var cx
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var isShown = false
    @State private var isDim = false

    var body: some View {
        VStack(spacing: 0) {
            ForEach(0..<6, id: \.self) { _ in
                HStack(spacing: Space.x12) {
                    RoundedRectangle(cornerRadius: Radius.tile(side: 32), style: .continuous).fill(cx.bgRaised).frame(width: 32, height: 32)
                    VStack(alignment: .leading, spacing: Space.x8) {
                        Skeleton()
                        Skeleton(fraction: 0.4, height: 10)
                    }
                }
                .padding(.horizontal, Space.page)
                .frame(minHeight: 62)
            }
        }
        .padding(.top, 48)
        .frame(maxHeight: .infinity, alignment: .top)
        .opacity(isShown ? (isDim ? 0.5 : 1) : 0)
        .animation(isShown && !reduceMotion ? .easeInOut(duration: 1).repeatForever(autoreverses: true) : nil, value: isDim)
        .task {
            try? await Task.sleep(for: .seconds(0.3))
            isShown = true
            isDim = !reduceMotion
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Loading sessions")
    }
}
