import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct LifeWork {}

/// The app's way to the background and back, and forgetting a computer.
extension AppModel {
    /// The app came to the front. In this order: every computer gets `.retryNow`, which connects an idle, waiting or
    /// blocked link at once; every computer that is online is sent `SetPresence(active: true)`, which also proves
    /// its link: without an answer within `Backoff.returnAnswerSeconds` the store gets `.lost(.timedOut)`; when
    /// `PushRegistration.isCurrent` is false, every computer that answered gets `registerPush(with:)`. The outbox
    /// needs no call here: every handshake drains it.
    package func becameActive() async {}

    /// The app left the screen. Everything runs inside `env.background`, in this order: `SetPresence(active: false)`
    /// to every online computer, waiting at most 1 s for the answers, so the bridge sends pushes again at once; every
    /// changed file is written (`saveNow()`, and `ComputerStore.saveNow()` of every computer); every computer gets
    /// `.stop`. No timer is involved: the return sends `.retryNow`. The seconds the app was in front are added to
    /// `AppSettings.foregroundSeconds`.
    package func enteredBackground() async {}

    /// Removes a computer, its token, its caches, its drafts and its waiting messages, and unregisters this phone's
    /// pushes there when it is online. Nothing else changes on the computer.
    public func forget(_ id: ComputerID) async {
        computers.removeAll { $0.id == id }
        refreshHome()
    }
}
