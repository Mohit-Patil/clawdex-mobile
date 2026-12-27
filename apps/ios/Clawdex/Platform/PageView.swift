import ClawdexKit
import SwiftUI
#if canImport(WebKit) && canImport(UIKit)
import UIKit
import WebKit
#endif

/// The still pictures of pages and diagrams that the thread shows. A live web view in every row would make scrolling
/// stutter, so a page is drawn once, out of sight, and the row shows its picture. A tap opens the page itself.
@Observable final class PageShots {
    static let shared = PageShots()
    enum Entry { case loading, image(Image, aspect: Double), failed }
    struct Key: Hashable { var source: PageSource; var isDark: Bool }
    private(set) var entries: [Key: Entry] = [:]
    /// Pages are drawn one after the other: each needs a web process.
    @ObservationIgnored private var last: Task<Void, Never>?
    @ObservationIgnored private var shelf = PictureShelf<Key>(limit: 12)

    /// For as long as a row shows the picture: it is loaded, and it stays.
    func show(_ key: Key, file: @escaping (String) async -> Data?) async {
        shelf.take(key)
        defer { shelf.release(key) }
        await load(key, file: file)
        while !Task.isCancelled { try? await Task.sleep(for: .seconds(3600)) }
    }

    func load(_ key: Key, file: @escaping (String) async -> Data?) async {
        switch entries[key] {
        case .loading?, .image?: return
        case .failed?, nil: break
        }
        entries[key] = .loading
        let before = last
        // Not the row's own task: a row that is scrolled away must not leave a half drawn page.
        let work = Task {
            await before?.value
            #if canImport(WebKit) && canImport(UIKit)
            guard let picture = await Self.picture(key, file: file) else {
                entries[key] = .failed
                return
            }
            entries[key] = .image(Image(uiImage: picture), aspect: picture.size.width / picture.size.height)
            for old in shelf.add(key) { entries[old] = nil }
            #else
            entries[key] = .failed
            #endif
        }
        last = work
        await work.value
    }

    #if canImport(WebKit) && canImport(UIKit)
    /// Nil when there is nothing to draw, or after `limit`: a page whose script never ends answers nothing at all, and the next
    /// pages wait for this one.
    static func picture(_ key: Key, limit: Duration = .seconds(30), file: @escaping (String) async -> Data?) async -> UIImage? {
        guard let window = UIApplication.shared.connectedScenes.compactMap({ ($0 as? UIWindowScene)?.keyWindow }).first else { return nil }
        let width = min(window.bounds.width - 32, 640)
        let page = LivePage(source: key.source, isDark: key.isDark, file: file)
        let view = page.view
        view.frame = CGRect(x: 0, y: 0, width: width, height: width * 0.75)
        view.isUserInteractionEnabled = false
        view.accessibilityElementsHidden = true
        // It lies under the status bar: without this its content would start below that.
        view.scrollView.contentInsetAdjustmentBehavior = .never
        // The system blurs the edges of a scroller. That would be in the picture.
        view.scrollView.topEdgeEffect.isHidden = true
        view.scrollView.bottomEdgeEffect.isHidden = true
        // Behind everything else: a web view without a window draws nothing.
        window.insertSubview(view, at: 0)
        defer { view.removeFromSuperview() }
        return await firstAnswer(within: limit) { await draw(page, width: width) }
    }

    private static func draw(_ page: LivePage, width: Double) async -> UIImage? {
        let view = page.view
        guard await page.load() else { return nil }
        if page.isStill, let height = await page.contentHeight(), height > 0 {
            view.frame.size.height = min(max(height, 40), width * 2)
            // The web process draws the new size a moment later. A picture taken before that is empty.
            await page.redrawn()
        } else {
            // Charts are drawn by a script and often move at first.
            try? await Task.sleep(for: .milliseconds(1200))
        }
        guard let picture = try? await view.takeSnapshot(configuration: nil), picture.size.height > 0 else { return nil }
        return picture
    }
    #endif
}

private final class Once<Value: Sendable> { var next: CheckedContinuation<Value?, Never>? }

/// What `work` returns, or nil when it takes longer. It is not ended then: a web view that hangs cannot be.
func firstAnswer<Value: Sendable>(within limit: Duration, _ work: @escaping () async -> Value?) async -> Value? {
    let once = Once<Value>()
    func answer(_ value: Value?) {
        once.next?.resume(returning: value)
        once.next = nil
    }
    return await withCheckedContinuation { next in
        once.next = next
        let clock = Task {
            try? await Task.sleep(for: limit)
            if !Task.isCancelled { answer(nil) }
        }
        Task {
            answer(await work())
            clock.cancel()
        }
    }
}

/// A page that can be used: touched, scrolled, zoomed. It opens no address itself: `onLink` gets it.
struct PageView: View {
    let source: PageSource
    let file: (String) async -> Data?
    var onLink: (URL) -> Void = { _ in }
    var onFailure: () -> Void = {}
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        #if canImport(WebKit) && canImport(UIKit)
        PageHost(source: source, isDark: scheme == .dark, file: file, onLink: onLink, onFailure: onFailure).id(scheme)
        #else
        Color.clear
        #endif
    }
}

#if canImport(WebKit) && canImport(UIKit)
private struct PageHost: UIViewRepresentable {
    let source: PageSource
    let isDark: Bool
    let file: (String) async -> Data?
    let onLink: (URL) -> Void
    let onFailure: () -> Void

    func makeCoordinator() -> LivePage { LivePage(source: source, isDark: isDark, file: file) }
    func makeUIView(context: Context) -> WKWebView {
        let page = context.coordinator, onFailure = onFailure
        page.onLink = onLink
        page.onEnd = onFailure
        Task { if await !page.load() { onFailure() } }
        return page.view
    }
    func updateUIView(_ view: WKWebView, context: Context) {}
}

/// One page in a web view of its own, which keeps nothing: no cookies, no storage. `PageDocument` holds what it may load.
final class LivePage: NSObject, WKNavigationDelegate, WKUIDelegate {
    let view: WKWebView
    /// Nil: the page is only drawn, and its links do nothing.
    var onLink: ((URL) -> Void)?
    /// The system ended the page, mostly for want of memory. It is empty from then on.
    var onEnd: () -> Void = {}
    private let source: PageSource
    private let isDark: Bool
    private let file: (String) async -> Data?
    private var loaded: CheckedContinuation<Bool, Never>?
    private var hasStarted = false

    init(source: PageSource, isDark: Bool, file: @escaping (String) async -> Data?) {
        self.source = source
        self.isDark = isDark
        self.file = file
        let setup = WKWebViewConfiguration()
        setup.websiteDataStore = .nonPersistent()
        setup.allowsInlineMediaPlayback = true
        setup.preferences.javaScriptCanOpenWindowsAutomatically = false
        setup.userContentController.addUserScript(WKUserScript(source: PageDocument.guardScript, injectionTime: .atDocumentStart, forMainFrameOnly: false))
        if case .file(_, let path, _) = source { setup.setURLSchemeHandler(Neighbours(page: path, file: file), forURLScheme: PageDocument.scheme) }
        view = WKWebView(frame: .zero, configuration: setup)
        super.init()
        view.navigationDelegate = self
        view.uiDelegate = self
        view.allowsLinkPreview = false
        if case .diagram = source {
            view.isOpaque = false
            view.backgroundColor = .clear
            view.scrollView.backgroundColor = .clear
        }
        view.overrideUserInterfaceStyle = isDark ? .dark : .light
    }

    /// A drawing: it has a height of its own and does not move.
    var isStill: Bool {
        switch source {
        case .diagram, .svg: true
        case .file(_, let path, _): MadeRules.isSVG(path)
        case .html: false
        }
    }

    /// Returns when the page is drawn, or false when there is nothing to draw.
    func load() async -> Bool {
        let html: String
        switch source {
        case .diagram: html = PageDocument.diagram()
        case .svg(let text): html = PageDocument.svg(text)
        case .html(let text): html = PageDocument.html(text)
        case .file(_, let path, _):
            guard let data = await file(path), !data.isEmpty else { return false }
            let text = String(decoding: data, as: UTF8.self)
            html = MadeRules.isSVG(path) ? PageDocument.svg(text) : PageDocument.html(text)
        }
        guard await show(html) else { return false }
        guard case .diagram(let text) = source else { return true }
        guard let script = Bundle.main.url(forResource: "mermaid.min", withExtension: "js").flatMap({ try? String(contentsOf: $0, encoding: .utf8) }) else { return false }
        do {
            // Apart from the page's own scripts, of which a diagram has none.
            _ = try await view.callAsyncJavaScript(script + "\nglobalThis.mermaid ??= mermaid;", arguments: [:], in: nil, contentWorld: .defaultClient)
            _ = try await view.callAsyncJavaScript(PageDocument.drawDiagram, arguments: ["source": text, "dark": isDark], in: nil, contentWorld: .defaultClient)
            return true
        } catch {
            return false
        }
    }

    func contentHeight() async -> Double? {
        let height = try? await view.callAsyncJavaScript("return document.body.getBoundingClientRect().height", arguments: [:], in: nil, contentWorld: .defaultClient)
        return (height as? NSNumber)?.doubleValue
    }

    /// Returns once the page was drawn at its present size, at the latest after a second.
    func redrawn() async {
        let frames = "await Promise.race([new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))), new Promise(done => setTimeout(done, 1000))])"
        _ = try? await view.callAsyncJavaScript(frames, arguments: [:], in: nil, contentWorld: .defaultClient)
        try? await Task.sleep(for: .milliseconds(250))
    }

    private func show(_ html: String) async -> Bool {
        // A library that does not answer must not keep the page from being shown.
        let limit = Task { [weak self] in
            try? await Task.sleep(for: .seconds(8))
            if !Task.isCancelled { self?.finish(true) }
        }
        defer { limit.cancel() }
        return await withCheckedContinuation { next in
            loaded = next
            view.loadHTMLString(html, baseURL: URL(string: "\(PageDocument.scheme)://page/"))
        }
    }

    private func finish(_ isDrawn: Bool) {
        loaded?.resume(returning: isDrawn)
        loaded = nil
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { finish(true) }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: any Error) { finish(false) }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: any Error) { finish(false) }
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        if loaded != nil { finish(false) } else { onEnd() }
    }

    /// The person let the app use the microphone and the camera, not a page.
    func webView(_ webView: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin, initiatedByFrame frame: WKFrameInfo, type: WKMediaCaptureType,
                 decisionHandler: @escaping @MainActor (WKPermissionDecision) -> Void) { decisionHandler(.deny) }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
        if !hasStarted {
            hasStarted = true
            return .allow
        }
        if let url = action.request.url {
            // A place on the same page.
            if url.scheme == PageDocument.scheme, url.fragment != nil, url.path == "/" { return .allow }
            follow(action, to: url)
        }
        return .cancel
    }

    /// A link that wants a window of its own.
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        if let url = action.request.url { follow(action, to: url) }
        return nil
    }

    /// A script can press a link too, and an address can carry what the page has read. So the person sees it first.
    private func follow(_ action: WKNavigationAction, to url: URL) {
        if action.navigationType == .linkActivated, ["http", "https", "mailto"].contains(url.scheme?.lowercased() ?? "") { onLink?(url) }
    }
}

/// Reads the files that lie next to a page from the computer.
private final class Neighbours: NSObject, WKURLSchemeHandler {
    let page: String
    let file: (String) async -> Data?
    private var running: [ObjectIdentifier: Task<Void, Never>] = [:]

    init(page: String, file: @escaping (String) async -> Data?) {
        self.page = page
        self.file = file
    }

    func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        guard let url = task.request.url, let found = PageDocument.neighbour(url, of: page) else {
            task.didFailWithError(URLError(.fileDoesNotExist))
            return
        }
        let id = ObjectIdentifier(task)
        running[id] = Task {
            let data = await file(found.path)
            // WebKit raises an exception for an answer to a task that it stopped.
            guard !Task.isCancelled else { return }
            running[id] = nil
            guard let data, let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: ["Content-Type": found.type, "Access-Control-Allow-Origin": "*"]) else {
                task.didFailWithError(URLError(.fileDoesNotExist))
                return
            }
            task.didReceive(response)
            task.didReceive(data)
            task.didFinish()
        }
    }

    func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) { running.removeValue(forKey: ObjectIdentifier(task))?.cancel() }
}
#endif
