import ClawdexKit
import SwiftUI

@main
struct ClawdexApp: App {
    // `-ClawdexDemo YES` on the command line lands in UserDefaults' argument domain.
    @State private var store = UserDefaults.standard.bool(forKey: "ClawdexDemo") ? ThreadStore.demo : ThreadStore()

    var body: some Scene {
        WindowGroup {
            HomeView().environment(store)
        }
    }
}

struct HomeView: View {
    @Environment(ThreadStore.self) private var store
    @State private var draft = ""

    var body: some View {
        NavigationStack {
            List(store.threads) { thread in
                Label(thread.title, systemImage: thread.isRunning ? "circle.fill" : "circle")
            }
            .overlay {
                if store.threads.isEmpty {
                    ContentUnavailableView("No sessions", systemImage: "terminal")
                }
            }
            .navigationTitle("Clawdex")
            .toolbar { Button("New session", systemImage: "square.and.pencil") {} }
            .safeAreaBar(edge: .bottom) {
                TextField("Message", text: $draft, axis: .vertical)
                    .lineLimit(1...6)
                    .padding(12)
                    .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 22))
                    .padding(.horizontal)
            }
        }
    }
}

#Preview {
    HomeView().environment(ThreadStore.demo)
}
