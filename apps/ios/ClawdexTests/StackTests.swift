import Testing
#if canImport(Darwin)
import Darwin

/// The main thread of a phone has 1 MB of stack, the simulator's has more. The project gives the simulator build the
/// phone's size, so that a screen that needs more crashes in the UI tests and not first on a phone.
@MainActor @Suite struct StackTests {
    @Test func theSimulatorHasNoMoreStackThanAPhone() {
        #expect(pthread_get_stacksize_np(pthread_self()) <= 1 << 20)
    }
}
#endif
