import Foundation

/// A change to one open session, in the order the bridge sent it. Every case but `textDelta` replaces a whole object by id,
/// so applying an event twice gives the same state.
public enum FeedEvent: Sendable, Equatable {
    /// The session's row and its detail, both whole.
    case session(SessionSummary, SessionHead)
    case turn(Turn)
    /// Insert or replace by id. A new item goes to the end; a replaced item keeps its place and wins over anything deltas built.
    case item(Item)
    /// Appends to an item's text (`output == false`) or to a tool's output tail (`output == true`).
    /// `offset` is the number of UTF-8 bytes of that field that came before this delta. With `n` the bytes the phone holds:
    /// `offset == n` appends; `offset < n` drops the first `n - offset` bytes of `text` (on a character boundary) and appends
    /// the rest; `offset > n` appends and marks the copy as having a hole, so opening the item reads it with `LoadBody`.
    case textDelta(item: ItemID, output: Bool, offset: Int, text: String)
    /// The position after the events before it. Stored with the session's state and sent back in `OpenSession.have`.
    case position(Cursor)
    /// The link missed frames of this session: open it again with the stored cursor.
    case lost
    /// The timeline was rebuilt on the bridge: drop this session's state and open it again without a cursor.
    case reset
}

/// What a link delivers besides answers, in the order the bridge sent it.
public enum LinkEvent: Sendable, Equatable {
    /// Rows of the session index changed or went away. `cursor` is the new position of the index.
    case sessions(changed: [SessionSummary], removed: [SessionID], cursor: Cursor)
    /// The whole agent list.
    case agents([Agent])
    /// One request, whole, when it opens and when it stops being open. Also sign-ins.
    case request(Request)
    case feed(SessionID, [FeedEvent])
    /// Git's status of a folder changed (after a Git call, or after a run that changed files).
    case git(ChangeSet)
    /// "Update available", progress of an update, "shutting down".
    case bridge(BridgeStatus)
    /// The link is gone. Always the last event.
    case closed(LinkFailure)
}

/// The state right after a successful handshake.
public struct Hello: Sendable, Equatable {
    public var bridge: BridgeInfo
    public var agents: [Agent]
    /// True: `sessions` is the newest page of the whole index and replaces what the phone holds.
    /// False: `sessions` holds only rows changed since the cursor; merge by id and drop `removed`.
    public var replacesIndex: Bool
    public var sessions: [SessionSummary]
    public var removed: [SessionID]
    /// Continues the index through `LoadSessions.page`. Nil: there are no older rows.
    public var nextPage: String?
    /// Every request that is open on this computer, also for sessions that are not on screen, and sign-ins.
    public var openRequests: [Request]
    /// Position of the index and the bridge instance. Stored with the index, sent back in the next `open(resume:)`.
    public var cursor: Cursor
    /// True when the bridge instance differs from the one of `resume`: every stored session cursor is void, and
    /// messages the bridge had queued are gone.
    public var isNewInstance: Bool

    public init(bridge: BridgeInfo, agents: [Agent] = [], replacesIndex: Bool = true, sessions: [SessionSummary] = [], removed: [SessionID] = [],
                nextPage: String? = nil, openRequests: [Request] = [], cursor: Cursor = Cursor(), isNewInstance: Bool = true) {
        self.bridge = bridge
        self.agents = agents
        self.replacesIndex = replacesIndex
        self.sessions = sessions
        self.removed = removed
        self.nextPage = nextPage
        self.openRequests = openRequests
        self.cursor = cursor
        self.isNewInstance = isNewInstance
    }
}

/// A request to the bridge in the app's own terms. The full list is in BridgeCalls.swift.
public protocol BridgeCall: Sendable {
    associatedtype Reply: Sendable
}

/// One live connection to one bridge. Made by the wire module (real) or the demo module (scripted).
/// All dates a link hands out are on the phone's clock: the wire module shifts bridge times by the offset measured at the hello.
public protocol BridgeLink: Sendable {
    /// Everything the bridge pushes, in wire order. Call once. Ends after `.closed`.
    func events() -> AsyncStream<LinkEvent>
    /// Sends one call and waits for its answer. Throws only `BridgeError`. A call the link does not know throws `.unsupported`.
    /// A call that is waiting when the link dies throws `.offline`.
    func call<C: BridgeCall>(_ call: C) async throws -> C.Reply
    /// Closes the socket. No `.closed` event follows.
    func close() async
}

/// Opens a link to one address of a computer and does the handshake. The wire module has the real one; tests and the demo script theirs.
public protocol BridgeLinkFactory: Sendable {
    /// Opens a socket to one endpoint and completes the handshake. `resume` is the cursor of the last hello, if any.
    /// Throws `BridgeError`; its `linkFailure` says which pairing check failed.
    func open(_ endpoint: Endpoint, token: String, resume: Cursor?) async throws -> (link: any BridgeLink, hello: Hello)
}
