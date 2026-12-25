@testable import Clawdex
import ClawdexKit
import SwiftUI
import Testing

@MainActor struct AppTests {
    @Test func homeViewBuilds() {
        _ = HomeView().environment(ThreadStore.demo)
    }
}
