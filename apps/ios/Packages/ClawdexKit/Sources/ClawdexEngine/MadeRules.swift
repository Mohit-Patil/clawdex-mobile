import ClawdexDomain
import ClawdexText
import Foundation

/// Something that a web view draws.
public enum PageSource: Hashable, Sendable {
    /// An HTML or SVG file on the computer. `version` tells two states of the same file apart.
    case file(ComputerID, path: String, version: String)
    /// The source of a Mermaid diagram.
    case diagram(String)
    case svg(String)
    case html(String)
}

/// What of an agent's work is drawn as itself: pictures, pages, diagrams.
public enum MadeRules {
    /// What a file is by its name. Nil: a file that only has a name in the text.
    public static func kind(of path: String) -> Made.Kind? {
        guard let dot = path.lastIndex(of: ".") else { return nil }
        return switch path[path.index(after: dot)...].lowercased() {
        case "png", "jpg", "jpeg", "gif", "webp", "svg", "heic": .image
        case "html", "htm": .page
        case "pdf", "csv", "xlsx", "docx", "pptx", "mp4", "mov", "mp3", "wav": .file
        default: nil
        }
    }

    public static func isSVG(_ path: String) -> Bool { path.lowercased().hasSuffix(".svg") }

    /// The absolute path for a path as an agent writes it: relative to the session's folder, `file://`, or `sandbox:` as some
    /// models put before it. Nil for an address of the web, and without a folder for a relative path.
    public static func path(_ written: String, in folder: String?) -> String? {
        var path = written
        for scheme in ["file://", "sandbox:"] where path.hasPrefix(scheme) {
            path = String(path.dropFirst(scheme.count))
            path = path.removingPercentEncoding ?? path
        }
        if path.contains("://") || path.isEmpty { return nil }
        // A Windows path is absolute too.
        if path.hasPrefix("/") || path.dropFirst().hasPrefix(":/") || path.dropFirst().hasPrefix(":\\") { return path }
        guard let folder, !folder.isEmpty, !path.hasPrefix("~") else { return nil }
        var parts = folder.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        if parts.last == "" { parts.removeLast() }
        for part in path.split(separator: "/") where part != "." {
            if part == ".." { if parts.count > 1 { parts.removeLast() } } else { parts.append(String(part)) }
        }
        return parts.joined(separator: "/")
    }

    /// The pictures, pages and documents that a text names in code or as a link, at most 6. Many agents write a chart with a
    /// script and only say where it is. Left out: what the text already shows as an image, and the paths of `except`.
    public static func named(in blocks: [MarkdownBlock], folder: String?, except: Set<String>) -> [Made] {
        var seen = except, found: [Made] = []
        func look(_ runs: [InlineRun]) {
            for run in runs where run.traits.contains(.code) || run.link != nil {
                let word = run.link ?? run.text
                // A name with a blank in it is more often a command.
                guard found.count < 6, let kind = kind(of: word), run.link != nil || !word.contains(where: \.isWhitespace), !word.contains("*"),
                      let path = path(word.removingPercentEncoding ?? word, in: folder), seen.insert(path).inserted else { continue }
                found.append(Made(kind, name: path.split(separator: "/").last.map(String.init) ?? path, path: path))
            }
        }
        func shown(_ blocks: [MarkdownBlock]) {
            for block in blocks {
                switch block {
                case .image(_, let source): if let path = path(source, in: folder) { seen.insert(path) }
                case .list(let items): items.forEach { shown($0.blocks) }
                case .quote(let inner): shown(inner)
                default: break
                }
            }
        }
        func walk(_ blocks: [MarkdownBlock]) {
            for block in blocks {
                switch block {
                case .paragraph(let runs), .heading(_, let runs): look(runs)
                case .list(let items): items.forEach { walk($0.blocks) }
                case .quote(let inner): walk(inner)
                case .table(let header, let rows): (header + rows.flatMap(\.self)).forEach(look)
                case .code, .rule, .image: break
                }
            }
        }
        shown(blocks)
        walk(blocks)
        return found
    }

    /// What a code block draws, once it is complete. Nil: it is only code.
    public static func drawing(language: String?, code: String) -> PageSource? {
        let start = code.drop { $0.isWhitespace }.prefix(200).lowercased()
        return switch language?.lowercased() {
        case "mermaid", "mmd": .diagram(code)
        case "svg": .svg(code)
        case "xml" where start.hasPrefix("<svg"), nil where start.hasPrefix("<svg"), "html" where start.hasPrefix("<svg"): .svg(code)
        // A part of a page is code that somebody explains; a whole page is meant to be seen.
        case "html" where start.hasPrefix("<!doctype html") || start.hasPrefix("<html"): .html(code)
        default: nil
        }
    }
}

/// Which of the pictures that rows have drawn stay in memory: every one on screen, and the newest others up to `limit`.
public struct PictureShelf<Key: Hashable> {
    public let limit: Int
    /// The oldest first.
    private var order: [Key] = []
    private var users: [Key: Int] = [:]
    public init(limit: Int) { self.limit = limit }

    /// A view shows the picture from now on, also while it is still loaded.
    public mutating func take(_ key: Key) { users[key, default: 0] += 1 }
    public mutating func release(_ key: Key) {
        guard let count = users[key] else { return }
        users[key] = count > 1 ? count - 1 : nil
    }

    /// A picture was loaded. Returns those that go for it.
    public mutating func add(_ key: Key) -> [Key] {
        order.removeAll { $0 == key }
        order.append(key)
        let isIdle = order.dropLast().filter { users[$0] == nil }
        let gone = Array(isIdle.prefix(max(order.count - limit, 0)))
        order.removeAll { gone.contains($0) }
        return gone
    }
}

/// The document that a web view loads, and what it may do. The text was written by a model and can have been steered by
/// something it read, so the page runs without the app's data and without the network, but for the libraries that charts are
/// commonly drawn with. It cannot send a form, open a frame or go to another page.
public enum PageDocument {
    /// The scheme of files that lie next to a page on the computer.
    public static let scheme = "clawdex-page"
    static let hosts = ["cdn.jsdelivr.net", "cdnjs.cloudflare.com", "unpkg.com", "esm.sh", "d3js.org", "cdn.plot.ly", "cdn.tailwindcss.com", "code.jquery.com",
                        "code.highcharts.com", "fonts.googleapis.com", "fonts.gstatic.com"]
    static let libraries = hosts.map { "https://\($0)" }.joined(separator: " ")
    static let policy = "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' blob: \(scheme): \(libraries); style-src 'unsafe-inline' \(scheme): \(libraries); "
        + "font-src data: \(scheme): \(libraries); img-src data: blob: \(scheme): \(libraries); media-src data: blob: \(scheme):; connect-src data: blob: \(scheme): \(libraries); "
        + "worker-src blob:; form-action 'none'; base-uri 'none'"

    /// Runs before the page's own scripts, in every frame. A video call is the one connection that the policy does not cover, and
    /// it reaches any address. It also notes what a tag asked for and did not get.
    public static let guardScript = "for (const name of ['RTCPeerConnection', 'webkitRTCPeerConnection', 'WebTransport']) delete window[name];"
        + "addEventListener('error', e => { if (e.target !== window) window.clawdexMissed = true }, true);"
    /// The body of a function that says whether nothing is missing.
    public static let isComplete = "return !window.clawdexMissed"

    /// The page with its limits in front of everything else in it. They must stand behind the doctype: before it, the
    /// page would be drawn by the rules of old browsers.
    public static func html(_ source: String) -> String {
        let source = askingTheApp(source)
        var head = "<meta http-equiv=\"Content-Security-Policy\" content=\"\(policy)\">"
        if source.range(of: "name=[\"']?viewport", options: [.regularExpression, .caseInsensitive]) == nil {
            head += "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"
        }
        if let doctype = source.range(of: "^\\s*<!doctype[^>]*>", options: [.regularExpression, .caseInsensitive]) {
            return source[..<doctype.upperBound] + head + source[doctype.upperBound...]
        }
        return "<!doctype html>" + head + source
    }

    /// The page with the scripts of `hosts` asked of the app, which keeps them: a web view forgets them with every page. The host
    /// stays in the address. A script whose bytes are checked and a module, whose parts have addresses of their own, are loaded
    /// from the web as before.
    private static func askingTheApp(_ source: String) -> String {
        var page = "", rest = source[...]
        while let tag = rest.range(of: "<script\\b[^>]*>", options: [.regularExpression, .caseInsensitive]) {
            var words = String(rest[tag])
            if !["integrity", "crossorigin", "module"].contains(where: words.lowercased().contains) {
                for host in hosts { words = words.replacingOccurrences(of: "https://\(host)/", with: "\(scheme)://\(host)/") }
            }
            page += rest[..<tag.lowerBound] + words
            rest = rest[tag.upperBound...]
        }
        return page + rest
    }

    /// The web address of a library that a page asks the app for.
    public static func library(_ address: URL) -> URL? {
        guard address.scheme == scheme, var parts = URLComponents(url: address, resolvingAgainstBaseURL: false) else { return nil }
        parts.scheme = "https"
        return parts.url.flatMap { isLibrary($0) ? $0 : nil }
    }

    public static func isLibrary(_ address: URL) -> Bool { address.scheme == "https" && address.host().map(hosts.contains) ?? false }

    /// A drawing in the middle of an empty page. A script in it does not run.
    public static func svg(_ source: String) -> String {
        still("<img alt=\"\" src=\"data:image/svg+xml;base64,\(Data(source.utf8).base64EncodedString())\">")
    }

    /// The page for a Mermaid diagram. The app runs `mermaid.min.js` and then `drawDiagram` in it.
    public static func diagram() -> String { still("<div id=\"drawing\"></div>") }

    private static func still(_ body: String) -> String {
        """
        <!doctype html><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:">
        <meta name="viewport" content="width=device-width, initial-scale=1, minimum-scale=0.5, maximum-scale=8">
        <style>html,body{margin:0;background:transparent}body{padding:12px;box-sizing:border-box;display:flex;justify-content:center}
        img,#drawing{width:100%}img{height:auto}#drawing svg{display:block;margin:0 auto;max-width:100%;height:auto}</style>\(body)
        """
    }

    /// The body of a function that draws `source` and returns nothing, or throws when Mermaid does not understand it.
    public static let drawDiagram = """
    mermaid.initialize({ startOnLoad: false, securityLevel: 'strict', theme: dark ? 'dark' : 'default', fontFamily: '-apple-system, sans-serif' });
    const { svg } = await mermaid.render('diagram', source);
    document.getElementById('drawing').innerHTML = svg;
    """

    /// The file on the computer for an address inside a page, and its type. Only what pages are made of, and only from the
    /// page's folder: the page could tell others what it reads.
    public static func neighbour(_ address: URL, of page: String) -> (path: String, type: String)? {
        let types = ["js": "text/javascript", "mjs": "text/javascript", "css": "text/css", "json": "application/json", "csv": "text/csv", "svg": "image/svg+xml",
                     "png": "image/png", "jpg": "image/jpeg", "jpeg": "image/jpeg", "gif": "image/gif", "webp": "image/webp", "woff": "font/woff", "woff2": "font/woff2",
                     "ttf": "font/ttf", "mp4": "video/mp4", "mp3": "audio/mpeg"]
        let parts = address.path.split(separator: "/")
        guard address.scheme == scheme, address.host() == "page", !parts.isEmpty, !parts.contains(where: { $0.hasPrefix(".") || $0.contains("\\") }), let slash = page.lastIndex(of: "/"),
              let type = types[address.pathExtension.lowercased()] else { return nil }
        return (page[...slash] + parts.joined(separator: "/"), type)
    }
}
