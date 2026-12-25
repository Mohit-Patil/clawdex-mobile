import ClawdexKit
#if canImport(LocalAuthentication)
import LocalAuthentication
#endif

/// Asks for Face ID, Touch ID or the passcode. Why not SwiftUI alone: SwiftUI has no such question.
nonisolated struct DeviceAuthenticator: DeviceAuth {
    func confirm(reason: String) async -> Bool {
        #if canImport(LocalAuthentication)
        let context = LAContext()
        var problem: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &problem) else {
            // A phone without a passcode has nothing to ask for.
            return problem?.domain == LAError.errorDomain && problem?.code == LAError.Code.passcodeNotSet.rawValue
        }
        return (try? await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)) ?? false
        #else
        return true
        #endif
    }
}
