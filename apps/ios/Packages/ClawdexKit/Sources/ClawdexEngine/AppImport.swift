import ClawdexDomain
import Foundation

/// What this file keeps between calls. Only this file adds fields to it and reads them.
struct ImportWork {
    /// The record whose question the person has not answered yet.
    var open: ImportReport?
}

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
        guard launchWork.unreadable.isEmpty, let legacy = env.legacy else { return nil }
        // A record that is there but cannot be read counts: an import that ran twice would double everything.
        do { guard try await env.files.read(Storage.importRecord) == nil else { return nil } } catch { return nil }
        let found: LegacySnapshot?
        do { found = try LegacyImport.read(legacy) } catch { return nil }
        guard var snapshot = found else {
            await record(ImportReport(importedAt: env.now()))
            return nil
        }
        // A computer was paired by hand after an import that found no pairing: the old pairings are not asked again.
        let isPaired = computers.contains { !$0.computer.isSample }
        if isPaired { snapshot.profiles = [] }
        let plan = LegacyImport.plan(snapshot, now: env.now(), newID: env.newID)
        do {
            for computer in plan.computers {
                for endpoint in computer.endpoints { try env.secrets.write(plan.tokens[computer.id], for: .token(computer.id, endpoint: endpoint.id)) }
            }
        } catch {
            forgetTokens(of: plan)
            lostPairing = true
            return nil
        }
        guard await take(plan) else {
            forgetTokens(of: plan)
            lostPairing = !isPaired
            return nil
        }
        if plan.computers.isEmpty, !isPaired {
            lostPairing = true
            return nil
        }
        if !plan.computers.isEmpty {
            for sample in computers.filter(\.computer.isSample) { await remove(sample.id) }
            computers += plan.computers.map { makeStore($0) }
            guard await write(Storage.computers) else {
                computers = []
                forgetTokens(of: plan)
                lostPairing = true
                return nil
            }
        }
        await record(plan.report)
        if plan.report.needsAccessChoice { importWork.open = plan.report }
        return plan.computers.isEmpty ? nil : plan.report
    }

    /// The report of an earlier launch whose question was never answered: the app was closed on the Import screen.
    func unansweredImport() async -> ImportReport? {
        guard !computers.isEmpty, settings.value.newSessionAccess == nil, let data = try? await env.files.read(Storage.importRecord),
              let report = try? Storage.decoder().decode(Stored<ImportReport>.self, from: data).data, report.needsAccessChoice else { return nil }
        importWork.open = report
        return report
    }

    /// The settings were saved: when they hold the answer to the Import screen's question, the record says so.
    func closeImportQuestion() {
        guard var report = importWork.open, settings.value.newSessionAccess != nil else { return }
        importWork.open = nil
        report.needsAccessChoice = false
        Task { await record(report) }
    }

    private func record(_ report: ImportReport) async {
        if let data = try? Storage.encoder().encode(Stored(report)) { _ = await put(data, to: Storage.importRecord) }
    }

    /// Takes over what does not depend on a pairing. Settings and prompts that this app has already saved stay, so a
    /// second try after a launch that could not finish loses nothing the person changed since.
    private func take(_ plan: ImportPlan) async -> Bool {
        do {
            if try await env.files.read(Storage.settings) == nil {
                settings.value = plan.settings
                guard await write(Storage.settings) else { return false }
            }
            if try await env.files.read(Storage.prompts) == nil {
                prompts.prompts = plan.prompts
                guard await write(Storage.prompts) else { return false }
            }
        } catch { return false }
        for (key, text) in plan.drafts where drafts.text(for: key).isEmpty { drafts.set(text, for: key) }
        if !plan.drafts.isEmpty { guard await write(Storage.drafts) else { return false } }
        if !plan.pins.isEmpty {
            pins.keys = Array((pins.keys + plan.pins.filter { !pins.keys.contains($0) }).prefix(PinStore.maxPins))
            guard await write(Storage.pins) else { return false }
        }
        return true
    }

    private func forgetTokens(of plan: ImportPlan) {
        for computer in plan.computers { for endpoint in computer.endpoints { try? env.secrets.write(nil, for: .token(computer.id, endpoint: endpoint.id)) } }
    }
}
