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

    func load(_ key: Key, file: @escaping (String) async -> Data?) async {
        switch entries[key] {
        case .loading?, .image?: return
        case .failed?, nil: break
        }
        if entries.count > 40 { entries = entries.filter { if case .loading = $0.value { true } else { false } } }
        entries[key] = .loading
        let before = last
        // Not the row's own task: a row that is scrolled away must not leave a half drawn page.
        let work = Task {
            await before?.value
            #if canImport(WebKit) && canImport(UIKit)
            entries[key] = await Self.picture(key, file: file).map { .image(Image(uiImage: $0), aspect: $0.size.width / $0.size.height) } ?? .failed
            #else
            entries[key] = .failed
            #endif
        }
        last = work
        await work.value
    }

    #if canImport(WebKit) && canImport(UIKit)
    static func picture(_ key: Key, file: @escaping (String) async -> Data?) async -> UIImage? {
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

/// A page that can be used: touched, scrolled, zoomed. Links open outside of the app.
struct PageView: View {
    let source: PageSource
    let file: (String) async -> Data?
    var onFailure: () -> Void = {}
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        #if canImport(WebKit) && canImport(UIKit)
        PageHost(source: source, isDark: scheme == .dark, file: file, onFailure: onFailure).id(scheme)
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
    let onFailure: () -> Void

    func makeCoordinator() -> LivePage { LivePage(source: source, isDark: isDark, file: file) }
    func makeUIView(context: Context) -> WKWebView {
        let page = context.coordinator, onFailure = onFailure
        page.opensLinks = true
        Task { if await !page.load() { onFailure() } }
        return page.view
    }
    func updateUIView(_ view: WKWebView, context: Context) {}
}

/// One page in a web view of its own, which keeps nothing: no cookies, no storage. `PageDocument` holds what it may load.
final class LivePage: NSObject, WKNavigationDelegate, WKUIDelegate {
    let view: WKWebView
    var opensLinks = false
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
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) { finish(false) }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
        if !hasStarted {
            hasStarted = true
            return .allow
        }
        if let url = action.request.url {
            // A place on the same page.
            if url.scheme == PageDocument.scheme, url.fragment != nil, url.path == "/" { return .allow }
            if opensLinks, action.navigationType == .linkActivated, ["http", "https", "mailto"].contains(url.scheme ?? "") { await UIApplication.shared.open(url) }
        }
        return .cancel
    }

    /// A link that wants a window of its own.
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        if opensLinks, action.navigationType == .linkActivated, let url = action.request.url, ["http", "https"].contains(url.scheme ?? "") { UIApplication.shared.open(url) }
        return nil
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
