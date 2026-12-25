import Foundation
import Observation

public struct ThreadSummary: Codable, Identifiable, Hashable, Sendable {
    public var id: String
    public var title: String
    public var isRunning: Bool

    public init(id: String, title: String, isRunning: Bool) {
        self.id = id
        self.title = title
        self.isRunning = isRunning
    }
}

@MainActor @Observable
public final class ThreadStore {
    public private(set) var threads: [ThreadSummary]

    public init(threads: [ThreadSummary] = []) {
        self.threads = threads
    }

    public static var demo: ThreadStore {
        ThreadStore(threads: [
            ThreadSummary(id: "1", title: "Fix the reconnect loop", isRunning: true),
            ThreadSummary(id: "2", title: "Write release notes", isRunning: false),
        ])
    }
}
