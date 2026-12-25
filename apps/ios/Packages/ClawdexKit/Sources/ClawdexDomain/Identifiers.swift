import Foundation

/// A typed string id. Ids from the bridge are opaque: never parse, split or build one in the app.
public struct Identifier<Scope>: Hashable, Sendable, Codable, CustomStringConvertible, ExpressibleByStringLiteral {
    public let rawValue: String
    public init(_ rawValue: String) { self.rawValue = rawValue }
    public init(stringLiteral value: String) { rawValue = value }
    public init(from decoder: any Decoder) throws { rawValue = try decoder.singleValueContainer().decode(String.self) }
    /// Encodes as a bare string.
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
    public var description: String { rawValue }
}

/// Tags for `Identifier` (this line and the seven below), so ids of different things cannot be mixed up.
public enum ComputerScope {}
public enum AgentScope {}
public enum SessionScope {}
public enum TurnScope {}
public enum ItemScope {}
public enum RequestScope {}
public enum QueueScope {}
public enum UploadScope {}

/// Made on this phone when a computer is paired. Never sent to a bridge.
public typealias ComputerID = Identifier<ComputerScope>
/// The id types of the domain (this line and the lines below). All are strings the bridge or the phone made.
public typealias AgentID = Identifier<AgentScope>
/// The bridge's id for a session. Unique only within one computer: use `SessionRef` across computers.
public typealias SessionID = Identifier<SessionScope>
public typealias TurnID = Identifier<TurnScope>
public typealias ItemID = Identifier<ItemScope>
public typealias RequestID = Identifier<RequestScope>
public typealias QueueItemID = Identifier<QueueScope>
/// The phone's id of an upload. Made before the first attempt; a repeat with the same id stores nothing new.
public typealias UploadID = Identifier<UploadScope>

/// The app-wide address of a session: which computer, which session.
public struct SessionRef: Hashable, Sendable, Codable, CustomStringConvertible {
    public var computer: ComputerID
    public var session: SessionID
    public init(computer: ComputerID, session: SessionID) {
        self.computer = computer
        self.session = session
    }
    public var description: String { "\(computer)/\(session)" }
}

/// Position data owned by the wire module (bridge instance and revision counters). The engine stores it with the
/// state it belongs to and hands it back unchanged; it never reads it.
public struct Cursor: Hashable, Sendable, Codable {
    public var fields: [String: String]
    public init(_ fields: [String: String] = [:]) { self.fields = fields }
}
