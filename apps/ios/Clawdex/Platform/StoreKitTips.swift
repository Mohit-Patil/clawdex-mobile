import ClawdexKit
#if canImport(StoreKit)
import StoreKit

/// The tip jar. Why not SwiftUI alone: products and purchases are StoreKit's. Tips unlock nothing, so nothing is restored.
nonisolated final class StoreKitTips: TipStore {
    static var service: (any TipStore)? { StoreKitTips() }
    /// The products of the tip jar in App Store Connect. None yet: the tip row stays hidden.
    private static let productIDs: [String] = []

    init() {
        // A purchase that somebody has to approve first completes later, perhaps in another launch.
        Task.detached {
            for await result in StoreKit.Transaction.updates { if case .verified(let purchase) = result { await purchase.finish() } }
        }
    }

    func products() async -> [TipProduct] {
        guard !StoreKitTips.productIDs.isEmpty else { return [] }
        let found = (try? await Product.products(for: StoreKitTips.productIDs)) ?? []
        return found.sorted { $0.price < $1.price }.map { TipProduct(id: $0.id, name: $0.displayName, price: $0.displayPrice) }
    }

    func buy(_ id: String) async -> TipOutcome {
        do {
            guard let product = try await Product.products(for: [id]).first else { return .failed("This tip is not available right now.") }
            switch try await product.purchase() {
            case .success(.verified(let purchase)):
                await purchase.finish()
                return .thanked
            case .success(.unverified): return .failed("The App Store could not confirm this purchase.")
            case .userCancelled: return .cancelled
            case .pending: return .pending
            @unknown default: return .pending
            }
        } catch {
            return .failed(error.localizedDescription)
        }
    }
}
#else
enum StoreKitTips {
    static var service: (any TipStore)? { nil }
}
#endif
