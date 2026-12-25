import ClawdexDomain
import ClawdexText
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct ChangesWork {}

/// What a Changes view does: reading the changed files and their patches, Git's actions, and the viewed marks.
extension AppModel {
    /// Carries out one action of a Changes view against the session's computer and writes the outcome into `store`.
    /// The table of what each action calls is in the design document (6.9 Changes). Rules that hold for all of them:
    /// - `.reload` and `.scope`: `.uncommitted` reads `LoadChanges(cwd)`; `.run(turn)` takes `Turn.files` from the feed and
    ///   needs no call. `store.files` keeps fold and viewed marks of files that are still there (`viewed.json`).
    /// - `.loadFile`: `.uncommitted` reads `LoadFileDiff`, `.run` reads `SessionFeed.patch`; the text goes through
    ///   `UnifiedDiff.parse`. A file above `ChangesRules.summaryAbove` is never read.
    /// - Git actions (`.commit`, `.push`, `.pull`, `.fetch`, `.switchBranch`, `.discard`): `RunGit`. A reply with `ok == false`
    ///   sets `lastFailure` to Git's words and stops; success sets `lastResult` and reloads.
    /// - Offline: `lastFailure` is the catalogue's sentence for `.offline`; nothing is queued.
    package func performChanges(_ action: ChangesAction, in store: ChangesStore) async {
        // Seam body. The Changes actions piece implements it.
    }

    /// Writes the viewed marks of `store` into `viewed.json`, 500 ms after the last change. Format (design 7): by
    /// "<computer>/<folder>", each path with "<additions>-<deletions>"; a mark holds while the file's counts are the same.
    /// At most 500 paths; the folder touched longest ago goes first.
    package func saveViewed(of store: ChangesStore) {
        // Seam body. The Changes actions piece implements it.
    }
}
