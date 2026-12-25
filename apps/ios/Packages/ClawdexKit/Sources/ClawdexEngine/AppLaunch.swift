import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct LaunchWork {}

/// Launch, and saving the phone's own files.
extension AppModel {
    /// Reads storage, imports the old app's data on the first launch (`importLegacyData()`), then connects every
    /// computer. From then on it listens to `env.reachability` (no path: every computer gets `.phoneOffline`; a path:
    /// `.retryNow`) and to `env.push?.taps()` (each tap goes to `open(_:)`).
    public func start() async {
        // Seam body. The launch piece implements the launch table of the design document (6.1).
        launch = computers.isEmpty ? .firstRun : .ready
        refreshHome()
    }

    /// Marks one of the phone's own files as changed. It is written 500 ms after the last change, and at once when the
    /// app leaves the front (`enteredBackground`). Format and caps: design 7.
    package func saveSoon(_ file: StoredFile) {
        // Seam body. The launch piece implements it.
    }

    /// Writes every file that `saveSoon` still holds back, now. `enteredBackground` calls it.
    package func saveNow() async {
        // Seam body. The launch piece implements it.
    }
}
