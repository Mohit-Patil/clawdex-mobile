import ClawdexKit
import Testing

@MainActor struct ThreadStoreTests {
    @Test func demoHasARunningThread() {
        #expect(ThreadStore.demo.threads.contains { $0.isRunning })
    }
}
