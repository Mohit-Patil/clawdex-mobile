import Foundation

// Every request the app can make to a bridge, in the app's own terms. Adding a call means: one struct here, one case in the
// wire codec, one case in the demo link. Nothing else in the app names the wire.

/// The reply of a call that only succeeds or throws.
public struct NoReply: Sendable, Equatable { public init() {} }

// MARK: Sessions

/// Opens a session and subscribes this link to it. `have` is the cursor stored with the phone's copy, or nil.
/// Opening never takes the agent's writer lock, so a session that is open in a terminal can be read.
public struct OpenSession: BridgeCall {
    public typealias Reply = FeedOpening
    public var session: SessionID
    public var have: Cursor?
    public init(session: SessionID, have: Cursor? = nil) { self.session = session; self.have = have }
}

/// A session as `OpenSession` answers it: the newest page, or only what changed since the cursor the phone sent.
public struct FeedOpening: Sendable, Equatable {
    public var cursor: Cursor
    /// True: replace what the phone holds for this session with `turns` and `items`. False: insert or replace by id;
    /// everything else the phone holds is still valid.
    public var replaces: Bool
    public var summary: SessionSummary
    public var head: SessionHead
    public var turns: [Turn]
    /// In timeline order. When `replaces`: the newest items, plus every request item that is still open.
    public var items: [Item]
    /// Continues towards older items through `LoadEarlier.page`. Nil: there are none (or `replaces` is false).
    public var earlier: String?
    public init(cursor: Cursor = Cursor(), replaces: Bool = true, summary: SessionSummary, head: SessionHead = SessionHead(), turns: [Turn] = [],
                items: [Item] = [], earlier: String? = nil) {
        self.cursor = cursor; self.replaces = replaces; self.summary = summary; self.head = head; self.turns = turns
        self.items = items; self.earlier = earlier
    }
}

/// Unsubscribes. The agent's session is untouched.
public struct LeaveSession: BridgeCall {
    public typealias Reply = NoReply
    public var session: SessionID
    public init(session: SessionID) { self.session = session }
}

/// Older items, in timeline order. They go in front of what the phone holds.
public struct LoadEarlier: BridgeCall {
    public typealias Reply = FeedPage
    public var session: SessionID
    public var page: String
    public var limit: Int
    public init(session: SessionID, page: String, limit: Int = 60) { self.session = session; self.page = page; self.limit = limit }
}

/// An older page of a session, from `LoadEarlier`.
public struct FeedPage: Sendable, Equatable {
    public var turns: [Turn]
    public var items: [Item]
    public var earlier: String?
    public init(turns: [Turn] = [], items: [Item] = [], earlier: String? = nil) { self.turns = turns; self.items = items; self.earlier = earlier }
}

/// A page of the session index, newest first. `query` matches title, folder and preview without regard to case.
/// `refresh` also asks the agents for their lists; what that finds arrives as `LinkEvent.sessions`.
public struct LoadSessions: BridgeCall {
    public typealias Reply = SessionPage
    public var page: String?
    public var query: String?
    /// True returns only archived sessions.
    public var archived: Bool
    public var refresh: Bool
    public var limit: Int
    public init(page: String? = nil, query: String? = nil, archived: Bool = false, refresh: Bool = false, limit: Int = 50) {
        self.page = page; self.query = query; self.archived = archived; self.refresh = refresh; self.limit = limit
    }
}

/// One page of a computer's session index, from `LoadSessions`.
public struct SessionPage: Sendable, Equatable {
    public var sessions: [SessionSummary]
    public var nextPage: String?
    public init(sessions: [SessionSummary] = [], nextPage: String? = nil) { self.sessions = sessions; self.nextPage = nextPage }
}

/// A message on its way to an agent.
public struct OutgoingMessage: Sendable, Codable, Equatable {
    /// A UUID made when the person taps send. Reused on every retry: the bridge answers a repeat with the first outcome.
    public var clientMessageID: String
    public var text: String
    /// Mentions carry a path; files and images from the phone carry the id of a finished upload.
    public var attachments: [Attachment]
    public init(clientMessageID: String, text: String, attachments: [Attachment] = []) {
        self.clientMessageID = clientMessageID; self.text = text; self.attachments = attachments
    }
}

/// Creates a session and, with `first`, sends its first message in the same step. A repeat with the same
/// `clientSessionID` returns the same session and starts nothing new. The link is then subscribed to the session.
public struct CreateSession: BridgeCall {
    public typealias Reply = SessionCreated
    public var clientSessionID: String
    public var agent: AgentID
    public var cwd: String
    /// Option id to value, applied at creation. Without a mode the bridge's default for the agent applies.
    public var options: [String: OptionValue]
    public var first: OutgoingMessage?
    public init(clientSessionID: String, agent: AgentID, cwd: String, options: [String: OptionValue] = [:], first: OutgoingMessage? = nil) {
        self.clientSessionID = clientSessionID; self.agent = agent; self.cwd = cwd; self.options = options; self.first = first
    }
}

/// What `CreateSession` and `ForkSession` answer.
public struct SessionCreated: Sendable, Equatable {
    /// The new session's state, as `OpenSession` would return it.
    public var opening: FeedOpening
    /// Present when a first message was sent.
    public var receipt: SendReceipt?
    public var duplicate: Bool
    public init(opening: FeedOpening, receipt: SendReceipt? = nil, duplicate: Bool = false) {
        self.opening = opening; self.receipt = receipt; self.duplicate = duplicate
    }
}

/// Creates a new session with the same history. Offered when another program holds the session ("Continue in a copy").
public struct ForkSession: BridgeCall {
    public typealias Reply = SessionCreated
    public var session: SessionID
    public var clientSessionID: String
    public init(session: SessionID, clientSessionID: String) { self.session = session; self.clientSessionID = clientSessionID }
}

/// `.auto`: start a turn when the session is idle, else queue. `.queue`: always queue. `.steer`: join the running turn
/// if the agent can take it now, else become the first queued message.
public enum SendIntent: String, Sendable, Codable { case auto, queue, steer }

/// Sends a message. The bridge owns the turn and the queue. The reply comes when the message is recorded, not when the
/// agent answers; a failure of the agent is a turn that ends failed.
public struct SendMessage: BridgeCall {
    public typealias Reply = SendReceipt
    public var session: SessionID
    public var message: OutgoingMessage
    public var intent: SendIntent
    /// Send although the session was active in another client a moment ago. Set only after the person confirmed
    /// (answers `.sessionActiveElsewhere`).
    public var force: Bool
    public init(session: SessionID, message: OutgoingMessage, intent: SendIntent = .auto, force: Bool = false) {
        self.session = session; self.message = message; self.intent = intent; self.force = force
    }
}

/// What the bridge did with a message. The outbox acts on it (`Outbox.afterReceipt`).
public struct SendReceipt: Sendable, Equatable {
    /// `started`: a turn began. `queued`: it waits in the bridge's queue. `steered`: it went into the running turn.
    public enum Outcome: String, Sendable { case started, queued, steered }
    public var outcome: Outcome
    /// The turn it started, will start, or joined.
    public var turn: TurnID
    public var item: ItemID?
    public var queueItem: QueueItemID?
    /// True when the bridge had already seen this `clientMessageID`.
    public var duplicate: Bool
    public init(outcome: Outcome, turn: TurnID, item: ItemID? = nil, queueItem: QueueItemID? = nil, duplicate: Bool = false) {
        self.outcome = outcome; self.turn = turn; self.item = item; self.queueItem = queueItem; self.duplicate = duplicate
    }
}

/// Stops the running turn. Safe to repeat. The turn shows as stopping until the agent confirms; the bridge ends it
/// itself after 10 s. The queue is then held.
public struct StopTurn: BridgeCall {
    public typealias Reply = StopReceipt
    public var session: SessionID
    public init(session: SessionID) { self.session = session }
}

/// What `StopTurn` answers.
public struct StopReceipt: Sendable, Equatable {
    /// False: nothing was running.
    public var isStopping: Bool
    public init(isStopping: Bool = true) { self.isStopping = isStopping }
}

/// Answers a request. The first answer wins; a repeat is safe. A request that is not open any more is a normal reply.
public struct AnswerRequest: BridgeCall {
    public typealias Reply = AnswerReceipt
    public var request: RequestID
    public var choice: RequestChoice
    public init(request: RequestID, choice: RequestChoice) { self.request = request; self.choice = choice }
}

/// What `AnswerRequest` answers. `applied` false: the request was closed first by someone else; the card just closes.
public struct AnswerReceipt: Sendable, Equatable {
    /// True when this call resolved the request. False: it was not open any more and nothing was sent to the agent;
    /// `request.resolution` says who closed it.
    public var applied: Bool
    public var request: Request
    public init(applied: Bool, request: Request) { self.applied = applied; self.request = request }
}

/// A change to the bridge's queue of one session.
public enum QueueEdit: Sendable, Equatable {
    case remove(QueueItemID)
    /// Tries to put the message into the running turn; if the agent cannot take it, it moves to the front.
    case steer(QueueItemID)
    /// Releases a held queue.
    case resume
    /// Drops all messages and the hold.
    case clear
}

/// Changes the bridge's queue. The queue after the change arrives as `FeedEvent.session`.
public struct EditQueue: BridgeCall {
    public typealias Reply = NoReply
    public var session: SessionID
    public var edit: QueueEdit
    public init(session: SessionID, edit: QueueEdit) { self.session = session; self.edit = edit }
}

/// A change to a session that needs no open feed: rename, archive, or one of the agent's settings.
public enum SessionChange: Sendable, Equatable {
    case rename(String)
    /// A mark kept by the bridge. It hides the session from the index on every device.
    case archive(Bool)
    /// One of the agent's settings (mode, model, effort and the rest). The agent may refuse while a turn runs.
    case option(id: String, value: OptionValue)
}

/// Changes one thing about a session. The new state arrives as events, not in the reply.
public struct ChangeSession: BridgeCall {
    public typealias Reply = NoReply
    public var session: SessionID
    public var change: SessionChange
    public init(session: SessionID, change: SessionChange) { self.session = session; self.change = change }
}

/// Deletes the session in the agent's own store. Cannot be undone: the app asks first.
public struct DeleteSession: BridgeCall {
    public typealias Reply = NoReply
    public var session: SessionID
    public init(session: SessionID) { self.session = session }
}

/// Gives the agent's session back, so that a terminal on the computer can continue it at once. Refused while a turn runs.
public struct ReleaseSession: BridgeCall {
    public typealias Reply = NoReply
    public var session: SessionID
    public init(session: SessionID) { self.session = session }
}

/// The person has seen the session up to now. Clears `unread` on all their devices.
public struct MarkSeen: BridgeCall {
    public typealias Reply = NoReply
    public var session: SessionID
    public init(session: SessionID) { self.session = session }
}

/// The settings and commands an agent offers for a new session in a folder, before the session exists.
/// An open session has its own in `SessionHead`.
public struct LoadControls: BridgeCall {
    public typealias Reply = SessionControls
    public var agent: AgentID
    public var cwd: String
    public init(agent: AgentID, cwd: String) { self.agent = agent; self.cwd = cwd }
}

/// `.text`: an item's whole text. `.output`: a command's output. `.diff`: the patch of one file of an edit step.
/// `.input`: a tool's arguments.
public enum BodyPart: Sendable, Equatable { case text, output, diff(path: String), input }

/// Reads content that is not inline, in pieces. Offsets count UTF-8 bytes; cuts fall on character boundaries.
public struct LoadBody: BridgeCall {
    public typealias Reply = BodyChunk
    public var session: SessionID
    public var item: ItemID
    public var part: BodyPart
    public var offset: Int
    public var limit: Int
    public init(session: SessionID, item: ItemID, part: BodyPart, offset: Int = 0, limit: Int = 196_608) {
        self.session = session; self.item = item; self.part = part; self.offset = offset; self.limit = limit
    }
}

/// A long text read on demand, whole or in part.
public struct BodyChunk: Sendable, Equatable {
    public var text: String
    /// Where to continue; nil at the end.
    public var nextOffset: Int?
    public var totalBytes: Int
    /// `.output` only: bytes at the start that the bridge no longer has. The view says "Earlier output was not kept".
    public var droppedBytes: Int
    /// `.diff` only: the patch was above the bridge's limit and is cut.
    public var tooLarge: Bool
    /// `.diff` only: false when the hunks carry no real positions; the view then shows no line numbers.
    public var hasLineNumbers: Bool
    public init(text: String, nextOffset: Int? = nil, totalBytes: Int, droppedBytes: Int = 0, tooLarge: Bool = false, hasLineNumbers: Bool = true) {
        self.text = text; self.nextOffset = nextOffset; self.totalBytes = totalBytes; self.droppedBytes = droppedBytes
        self.tooLarge = tooLarge; self.hasLineNumbers = hasLineNumbers
    }
}

/// Tells the bridge whether the app is in front. A phone in front with a session open gets no push for that session.
public struct SetPresence: BridgeCall {
    public typealias Reply = NoReply
    public var active: Bool
    public init(active: Bool) { self.active = active }
}

// MARK: Agents and the bridge

/// What a person can do with an agent from the phone.
public enum AgentAction: Sendable, Equatable {
    /// Looks for the agents' programs again.
    case refresh
    /// Starts a sign-in that can be finished from the phone. The reply carries the request with the link and the code.
    case signIn(methodID: String)
    case signOut
    /// Stops the agent's process and starts it again. Its running turns fail.
    case restart
}

/// The new agent list arrives as `LinkEvent.agents`.
public struct ChangeAgent: BridgeCall {
    public typealias Reply = AgentReply
    public var agent: AgentID
    public var action: AgentAction
    public init(agent: AgentID, action: AgentAction) { self.agent = agent; self.action = action }
}

/// What `ChangeAgent` answers.
public struct AgentReply: Sendable, Equatable {
    /// For `.signIn`: the open sign-in request. It closes through `LinkEvent.request`.
    public var signIn: Request?
    public init(signIn: Request? = nil) { self.signIn = signIn }
}

/// Reads the bridge's version and the state of its update.
public struct LoadBridgeStatus: BridgeCall {
    public typealias Reply = BridgeStatus
    public init() {}
}

/// Update the bridge, or restart it.
public enum BridgeAction: String, Sendable { case update, restart }

/// Starts the bridge's self-update or a restart. Progress arrives as `LinkEvent.bridge`; the link then closes and comes back.
public struct ChangeBridge: BridgeCall {
    public typealias Reply = BridgeStatus
    public var action: BridgeAction
    public init(action: BridgeAction) { self.action = action }
}

// MARK: Files and Git

/// Folders that have sessions, newest first.
public struct ListProjects: BridgeCall {
    public typealias Reply = [Project]
    public var limit: Int
    public init(limit: Int = 50) { self.limit = limit }
}

/// The folders inside `path`; nil lists the bridge's root.
public struct ListFolder: BridgeCall {
    public typealias Reply = FolderListing
    public var path: String?
    public init(path: String? = nil) { self.path = path }
}

/// File paths under `cwd` whose name matches `query`, relative to `cwd`, for `@` mentions. An empty query returns the first entries.
public struct SearchFiles: BridgeCall {
    public typealias Reply = [String]
    public var cwd: String
    public var query: String
    public var limit: Int
    public init(cwd: String, query: String, limit: Int = 50) { self.cwd = cwd; self.query = query; self.limit = limit }
}

/// Git's status of a folder. Throws `.notAGitRepo` for a folder that is no repository.
public struct LoadChanges: BridgeCall {
    public typealias Reply = ChangeSet
    public var cwd: String
    public init(cwd: String) { self.cwd = cwd }
}

/// The unified diff of one uncommitted file: its staged part (`staged == true`) or its unstaged part.
public struct LoadFileDiff: BridgeCall {
    public typealias Reply = FileDiff
    public var cwd: String
    public var path: String
    public var staged: Bool
    public init(cwd: String, path: String, staged: Bool = false) { self.cwd = cwd; self.path = path; self.staged = staged }
}

/// One Git command the phone can ask for. Each case is one method of the contract.
public enum GitAction: Sendable, Equatable {
    /// Paths are taken literally, never as patterns.
    case stage(path: String), unstage(path: String), stageAll, unstageAll
    /// Commits what is staged.
    case commit(message: String)
    case push
    /// Fast-forward only. A branch that has diverged is a failure with Git's own words.
    case pull
    /// Fetches all remotes and prunes.
    case fetch
    case switchBranch(String)
    /// Throws away the changes of one file: a tracked file goes back to its committed content, a new file is deleted.
    /// It cannot be undone, so the app asks first.
    case discard(path: String)
}

/// Runs Git in a folder on the computer. A failure of Git is a reply (`ok == false`), not an error, so the app can show Git's own words.
public struct RunGit: BridgeCall {
    public typealias Reply = GitResult
    public var cwd: String
    public var action: GitAction
    public init(cwd: String, action: GitAction) { self.cwd = cwd; self.action = action }
}

/// What Git answered. `ok` false is Git refusing, not a failed call: `output` holds Git's own words.
public struct GitResult: Sendable, Equatable {
    public var ok: Bool
    /// Git's own words: its error output, or its output when that is empty. At most 64 KiB.
    public var output: String
    public init(ok: Bool, output: String = "") { self.ok = ok; self.output = output }
}

/// Clones a repository into a new folder `name` inside `parent` (nil: the bridge's root). May take two minutes.
/// A failure of Git is a reply (`ok == false`), not an error.
public struct CloneRepository: BridgeCall {
    public typealias Reply = CloneResult
    public var url: String
    public var parent: String?
    public var name: String
    public init(url: String, parent: String? = nil, name: String) { self.url = url; self.parent = parent; self.name = name }
}

/// What `CloneRepository` answers: the new folder's path, or Git's own words.
public struct CloneResult: Sendable, Equatable {
    public var ok: Bool
    /// The new folder, when it worked.
    public var path: String?
    /// Git's own words. At most 64 KiB.
    public var output: String
    public init(ok: Bool, path: String? = nil, output: String = "") { self.ok = ok; self.path = path; self.output = output }
}

/// Reads the branches of a folder's repository.
public struct ListBranches: BridgeCall {
    public typealias Reply = BranchList
    public var cwd: String
    public init(cwd: String) { self.cwd = cwd }
}

/// The current branch and the names to offer, local ones first.
public struct BranchList: Sendable, Equatable {
    public var current: String?
    /// Local branches first, then remote ones the folder has no local branch for.
    public var branches: [String]
    public init(current: String? = nil, branches: [String] = []) { self.current = current; self.branches = branches }
}

// MARK: Uploads, files, push, voice, preview

/// Sends a file to the computer. A repeat with the same `id` stores nothing new. Throws `.tooLarge` above the bridge's limit
/// and `.insecureAddress` when iOS refuses plain HTTP to this address.
public struct UploadFile: BridgeCall {
    public typealias Reply = UploadID
    public var id: UploadID
    public var name: String
    public var mimeType: String
    public var data: Data
    public init(id: UploadID, name: String, mimeType: String, data: Data) {
        self.id = id; self.name = name; self.mimeType = mimeType; self.data = data
    }
}

/// Reads a file from the computer by its absolute path: an attachment, or an image an agent mentioned.
public struct FetchFile: BridgeCall {
    public typealias Reply = Data
    public var path: String
    public init(path: String) { self.path = path }
}

/// Registers this device for notifications, or replaces its registration. A nil token removes it.
public struct RegisterPush: BridgeCall {
    public typealias Reply = NoReply
    /// The same id the link's handshake carries.
    public var deviceID: String
    public var token: String?
    /// For the list on the computer.
    public var deviceName: String
    /// Approvals and questions.
    public var requests: Bool
    /// Finished and failed runs.
    public var results: Bool
    /// False: the notification names only the agent and the folder.
    public var showsText: Bool
    public init(deviceID: String, token: String?, deviceName: String = "iPhone", requests: Bool = true, results: Bool = true, showsText: Bool = true) {
        self.deviceID = deviceID; self.token = token; self.deviceName = deviceName; self.requests = requests; self.results = results
        self.showsText = showsText
    }
}

/// Turns an uploaded recording into text on the computer. Throws `.transcriptionUnavailable` when it is not set up there.
public struct Transcribe: BridgeCall {
    public typealias Reply = String
    public var audio: UploadID
    public init(audio: UploadID) { self.audio = audio }
}

/// Looks for web servers on the computer's own ports.
public struct FindPreviews: BridgeCall {
    public typealias Reply = [PreviewSuggestion]
    public init() {}
}

/// Opens a preview of a web server that runs on the computer. The reply's `url` is opened in Safari.
public struct OpenPreview: BridgeCall {
    public typealias Reply = WebPreview
    public var targetURL: String
    public init(targetURL: String) { self.targetURL = targetURL }
}

/// Closes a preview that `OpenPreview` opened.
public struct ClosePreview: BridgeCall {
    public typealias Reply = NoReply
    public var id: String
    public init(id: String) { self.id = id }
}

/// Every call type, so the wire codec's and the demo link's tests can prove that none is forgotten.
public enum BridgeCalls {
    public static let all: [any BridgeCall.Type] = [
        OpenSession.self, LeaveSession.self, LoadEarlier.self, LoadSessions.self, CreateSession.self, ForkSession.self, SendMessage.self,
        StopTurn.self, AnswerRequest.self, EditQueue.self, ChangeSession.self, DeleteSession.self, ReleaseSession.self, MarkSeen.self,
        LoadControls.self, LoadBody.self, SetPresence.self, ChangeAgent.self, LoadBridgeStatus.self, ChangeBridge.self, ListProjects.self,
        ListFolder.self, SearchFiles.self, LoadChanges.self, LoadFileDiff.self, RunGit.self, CloneRepository.self, ListBranches.self, UploadFile.self,
        FetchFile.self, RegisterPush.self, Transcribe.self, FindPreviews.self, OpenPreview.self, ClosePreview.self,
    ]
}
