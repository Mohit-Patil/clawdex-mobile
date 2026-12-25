import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct ImportWork {}

/// The one-time import of what the old app left on the phone.
extension AppModel {
    /// Runs the import when `import-v1.json` does not exist (design 6.8). `start()` calls it after the phone's own
    /// files were read and before any computer connects. In this order: read through `env.legacy`
    /// (`LegacyImport.read`); turn what was found into a plan (`LegacyImport.plan`); write the plan: the computers and
    /// their tokens, the settings, prompts, drafts and pins, into the stores and their files; write the record last.
    /// Returns the report when something was imported. Old data that cannot be read right now writes nothing, so
    /// the next launch tries again. Old settings without a pairing that could be read set `lostPairing` and write no
    /// record. No old data writes a record with zeros.
    package func importLegacyData() async -> ImportReport? {
        // Seam body. The import piece implements it.
        nil
    }
}
