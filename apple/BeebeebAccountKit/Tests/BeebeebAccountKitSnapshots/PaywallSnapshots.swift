import SwiftUI
import XCTest
@testable import BeebeebAccountKit

private struct FakePlanBackend: PlanBackend {
    func catalog() async throws -> String { "{}" }
    func defaultCatalog() -> String { "{}" }
    func merge(catalogJSON: String, source: String, app: String, products: [StoreProductInfo]) throws -> Offers { Offers() }
    func accountToken() async throws -> String { "" }
    func submit(jws: String) async throws {}
}

/// The fixed Offers sample: Starter 100 GB, Basic 200 GB, Pro 1 TB; Basic yearly is 22 % under twelve months.
@MainActor
private func sampleOffers() -> Offers {
    func plan(_ id: String, _ name: String, _ amount: String, _ unit: String, _ order: Int, _ mo: String, _ yr: String, _ pm: String, _ save: Int) -> OfferPlan {
        OfferPlan(id: id, name: name, storageBytes: 0, storageAmount: amount, storageUnit: unit, sortOrder: order, available: true, savingsPercent: save,
                  periods: [OfferPeriod(period: "monthly", productID: "io.beebeeb.\(id).monthly", displayPrice: mo, trialDays: 14),
                            OfferPeriod(period: "yearly", productID: "io.beebeeb.\(id).yearly", displayPrice: yr, perMonth: pm, trialDays: 14)])
    }
    return Offers(defaultPlan: "basic", plans: [
        plan("starter", "Starter", "100", "GB", 1, "€ 2,49", "€ 23,99", "€ 2,00", 20),
        plan("basic", "Basic", "200", "GB", 2, "€ 4,99", "€ 46,99", "€ 3,92", 22),
        plan("pro", "Pro", "1", "TB", 3, "€ 12,99", "€ 119,99", "€ 10,00", 23),
    ])
}

@MainActor
private func paywall(_ setup: (StoreClient) -> Void) -> some View {
    let s = StoreClient(backend: FakePlanBackend(), app: "pass")
    s.offers = sampleOffers()
    s.load = .ready
    setup(s)
    return PaywallView(store: s, onClose: {}, onSignInElsewhere: {}).environment(\.paywallStaticLayout, true)
}

@MainActor
final class PaywallSnapshots: XCTestCase {
    func testBuyingBasicYearly() { snap(paywall { $0.buying = "io.beebeeb.basic.yearly" }, name: "paywall-buying-basic-yearly") }
    func testLoading() { snap(paywall { $0.load = .loading }, name: "paywall-loading") }
    func testFailed() { snap(paywall { $0.load = .failed }, name: "paywall-failed") }
    func testActive() { snap(paywall { $0.outcome = .active("Basic") }, name: "paywall-active") }
    func testPending() { snap(paywall { $0.outcome = .pending }, name: "paywall-pending") }
    func testChargedNotDelivered() { snap(paywall { $0.message = "Your purchase went through, but it isn't on your account yet. Tap Restore Purchases to finish it." }, name: "paywall-charged") }
    func testOtherAccount() { snap(paywall { $0.outcome = .otherAccount }, name: "paywall-other") }
}
