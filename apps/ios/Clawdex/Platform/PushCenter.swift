import ClawdexKit
import Foundation
#if canImport(UserNotifications) && canImport(UIKit)
import UIKit
import UserNotifications

/// Notifications of this phone. Why not SwiftUI alone: Apple hands the device token only to the app delegate, and
/// categories and taps need the notification centre.
nonisolated struct PushCenter: PushService {
    static var service: (any PushService)? { PushCenter() }

    func authorization() async -> PushAuthorization {
        switch await UNUserNotificationCenter.current().notificationSettings().authorizationStatus {
        case .notDetermined: .notDetermined
        case .denied: .denied
        default: .allowed
        }
    }

    func requestAuthorization() async -> PushAuthorization {
        _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
        return await authorization()
    }

    func deviceToken() async throws -> Data { try await DeviceToken.shared.value() }

    /// The stream keeps what arrives before it is read, also the tap that launched the app.
    func taps() -> AsyncStream<PushEvent> { AppDelegate.taps.stream }

    func removeDelivered(requests: [RequestID], sessions: [SessionID]) async {
        UNUserNotificationCenter.current().getDeliveredNotifications { delivered in
            let done = delivered.filter { note in
                guard let push = PushPayload.parse(note.request.content.userInfo) else { return false }
                return push.request.map(requests.contains) == true || push.session.map(sessions.contains) == true
            }
            UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: done.map(\.request.identifier))
        }
    }
}

/// Apple's token for this phone. Everybody who waits gets the same answer.
private final class DeviceToken {
    static let shared = DeviceToken()
    private var waiting: [CheckedContinuation<Data, any Error>] = []
    private var round = 0

    func value() async throws -> Data {
        try await withCheckedThrowingContinuation { waiter in
            waiting.append(waiter)
            guard waiting.count == 1 else { return }
            round += 1
            let mine = round
            UIApplication.shared.registerForRemoteNotifications()
            // Without a network the system may answer only much later.
            Task {
                try? await Task.sleep(for: .seconds(30))
                if round == mine { end(.failure(BridgeError(.timeout))) }
            }
        }
    }

    func end(_ result: Result<Data, any Error>) {
        round += 1
        let all = waiting
        waiting = []
        for waiter in all { waiter.resume(with: result) }
    }
}

/// Receives what the system tells only a delegate. The methods take a completion handler and call it on the main thread:
/// the async forms may finish elsewhere, and then UIKit aborts.
final class AppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    nonisolated static let taps = AsyncStream<PushEvent>.makeStream()

    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        let center = UNUserNotificationCenter.current()
        // Both actions need the phone unlocked and open the app; whether they then answer is decided there.
        center.setNotificationCategories([UNNotificationCategory(identifier: PushPayload.approvalCategory, actions: [
            UNNotificationAction(identifier: PushPayload.allowAction, title: "Allow once", options: [.authenticationRequired, .foreground]),
            UNNotificationAction(identifier: PushPayload.rejectAction, title: "Reject", options: [.authenticationRequired, .foreground, .destructive]),
        ], intentIdentifiers: [])])
        center.delegate = self
        return true
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data) { DeviceToken.shared.end(.success(token)) }
    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: any Error) { DeviceToken.shared.end(.failure(error)) }

    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse, withCompletionHandler done: @escaping () -> Void) {
        let push = PushPayload.parse(response.notification.request.content.userInfo, actionID: response.actionIdentifier)
        if let push { AppDelegate.taps.continuation.yield(push) }
        done()
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification,
                                withCompletionHandler done: @escaping (UNNotificationPresentationOptions) -> Void) {
        let push = PushPayload.parse(notification.request.content.userInfo)
        let isOnScreen = push?.session != nil && push?.session == SessionOnScreen.current()
        done(isOnScreen ? [] : [.banner, .list, .sound])
    }
}
#else
enum PushCenter {
    static var service: (any PushService)? { nil }
}
#endif

/// The session whose thread is on screen now: its notifications are not shown over it. The app sets how to ask.
enum SessionOnScreen {
    static var current: () -> SessionID? = { nil }
}
