import ClawdexDomain
import Foundation

/// The retry schedule.
public enum Backoff {
    /// How long a link that was still open when the app came back to the front has to answer `SetPresence`. A bridge
    /// that went silent while the app was away still reports every send as done; only an answer proves the link.
    public static let returnAnswerSeconds = 3.0

    /// Seconds to wait before retry number `attempt` (1 is the first retry): 1, 2, 5, then 10 for every later one
    /// (the contract's schedule).
    /// `jitter` is a random number in -1...1 and moves the delay by up to 20%, so many phones do not retry together.
    public static func delay(attempt: Int, jitter: Double) -> Double {
        let steps = [1.0, 2, 5, 10]
        let base = steps[min(max(attempt, 1), steps.count) - 1]
        return base * (1 + 0.2 * min(1, max(-1, jitter)))
    }
}

/// What can happen to a computer's connection.
public enum ConnectionEvent: Sendable, Equatable {
    /// The app is in front and this computer should be connected.
    case start
    /// The handshake finished.
    case opened
    /// Opening failed, or the live link dropped.
    case lost(LinkFailure)
    /// The retry timer fired.
    case retryDue
    /// The person tapped Retry, the app came to the front, or the phone got a network path back.
    /// It connects from every state that is not connected or connecting, also from `idle`.
    case retryNow
    /// The phone lost every network path.
    case phoneOffline
    /// The app left the front, or the computer was forgotten.
    case stop
}

/// What the machine asks `ComputerStore` to do.
public enum ConnectionEffect: Sendable, Equatable {
    /// Open a link to the endpoint at this index (endpoints are kept newest success first).
    case open(endpoint: Int)
    case close
    case schedule(after: Double)
    case cancelSchedule
}

/// One computer's connection, as a pure machine. The engine feeds it events and carries out the effects.
/// The table is in the design document (state machines, connection); this code and that table must agree.
public struct ConnectionMachine: Sendable, Equatable {
    public private(set) var state = LinkState.idle
    /// Failed attempts since the last time the link was online.
    public private(set) var failures = 0
    /// The endpoint tried now or next.
    public private(set) var endpoint = 0
    public let endpointCount: Int

    public init(endpointCount: Int) {
        self.endpointCount = max(1, endpointCount)
    }

    /// One step of the machine: the next state, and what to do. The table is design 6.2.
    public mutating func handle(_ event: ConnectionEvent, now: Date, jitter: Double = 0) -> [ConnectionEffect] {
        switch (event, state) {
        case (.start, .idle):
            return open()
        case (.start, _):
            return []
        case (.opened, .connecting):
            state = .online
            failures = 0
            return []
        case (.opened, _):
            return []
        case (.lost(let cause), .connecting), (.lost(let cause), .online):
            if cause.needsPerson {
                state = .blocked(cause)
                return [.close]
            }
            failures += 1
            // Another address of the same computer is tried at once, before any waiting.
            if endpointCount > 1, failures % endpointCount != 0, cause != .phoneOffline {
                endpoint = (endpoint + 1) % endpointCount
                state = .connecting(attempt: failures + 1)
                return [.close, .open(endpoint: endpoint)]
            }
            endpoint = 0
            if cause == .phoneOffline {
                state = .waiting(retryAt: .distantFuture, cause: .phoneOffline)
                return [.close]
            }
            let delay = Backoff.delay(attempt: max(1, failures / endpointCount), jitter: jitter)
            state = .waiting(retryAt: now.addingTimeInterval(delay), cause: cause)
            return [.close, .schedule(after: delay)]
        case (.lost, _):
            return []
        case (.retryDue, .waiting(_, let cause)) where cause != .phoneOffline:
            return open()
        case (.retryDue, _):
            return []
        case (.retryNow, .waiting), (.retryNow, .blocked):
            return [.cancelSchedule] + open()
        case (.retryNow, .idle):
            return open()
        case (.retryNow, _):
            return []
        case (.phoneOffline, .idle), (.phoneOffline, .blocked):
            return []
        case (.phoneOffline, _):
            state = .waiting(retryAt: .distantFuture, cause: .phoneOffline)
            return [.cancelSchedule, .close]
        case (.stop, _):
            state = .idle
            failures = 0
            endpoint = 0
            return [.cancelSchedule, .close]
        }
    }

    private mutating func open() -> [ConnectionEffect] {
        state = .connecting(attempt: failures + 1)
        return [.open(endpoint: endpoint)]
    }
}

/// Delays bad news. Rule: a change to online is shown at once; a change away from online is shown only when it still
/// holds 0.8 s later (`Motion.troubleDelay`); changes between two states that are not online are shown at once.
public struct TroubleDelay: Sendable, Equatable {
    public private(set) var shown = LinkState.idle
    private var pending: (state: LinkState, since: Date)?

    public init() {}

    public static func == (a: TroubleDelay, b: TroubleDelay) -> Bool { a.shown == b.shown }

    /// Call on every state change and once more 0.8 s after a change that was not shown. Returns what to show.
    public mutating func update(_ state: LinkState, now: Date) -> LinkState {
        if state.isOnline || shown == .idle || !shown.isOnline {
            shown = state
            pending = nil
        } else if let waiting = pending, now.timeIntervalSince(waiting.since) >= Motion.troubleDelay - 0.01 {
            shown = state
            pending = nil
        } else {
            pending = (state, pending?.since ?? now)
        }
        return shown
    }
}
