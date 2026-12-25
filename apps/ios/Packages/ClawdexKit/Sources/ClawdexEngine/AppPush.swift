import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct PushWork {}

/// Notifications: permission, registration, and what a tap does.
extension AppModel {
    /// A notification was tapped. In this order: wait until `launch` is no longer `.loading`; without a paired
    /// computer for `push.bridgeID`, or without a session id, show Sessions; when the session is not in that computer's
    /// index, wait up to 10 s for its next handshake and look again (still unknown: Sessions); open the session.
    /// With `push.action` allow or reject: set `pushAnswer` to `.waiting`; wait up to 10 s until the computer is
    /// online and the request is among its open requests; answer with the option id the notification carried, but only
    /// when `PushRules.mayAnswer` holds. Whenever an action was tapped and no answer went out (the rule forbids it, 10 s
    /// are over, the bridge refused), `pushAnswer.state` becomes
    /// `.failed("Not sent from the notification. Answer here.")`.
    public func open(_ push: PushEvent) async {}

    /// "Allow notifications" on the notifications question: asks the system, then registers with every computer
    /// that is online (`registerPush(with:)`).
    public func enableNotifications() async {}

    /// Shows the notifications question (UI spec 6.27) when it is due: the system says "not determined" and the
    /// question was never shown (`AppSettings.askedForNotifications`, set here). Called by the drain after the first
    /// message of this phone was taken by a computer.
    package func askAboutNotificationsIfDue() async {}

    /// Tells one computer where this phone's notifications go (`RegisterPush`), when its bridge offers push and it is
    /// online. With permission and at least one of the two switches on: the relay's token, traded for Apple's first
    /// when `PushRegistration.isCurrent` is false. Else without a token, which removes the registration. A failure
    /// is not shown: the next handshake sends it again. Called after every handshake, when the app comes to the
    /// front, and when a notification setting changes.
    package func registerPush(with store: ComputerStore) async {}
}
