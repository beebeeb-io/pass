import SwiftUI
import XCTest
@testable import BeebeebAccountKit

private struct FakePlanBackend: PlanBackend {
    func catalog() async throws -> String { "{}" }
    func defaultCatalog() -> String { "{}" }
    func merge(catalogJSON: String, source: String, app: String, products: [StoreProductInfo]) throws -> Offers { Offers() }
    func accountToken() async throws -> String { "" }
    func submit(jws: String) async throws {}
    func heldPlan() async throws -> HeldPlan? { nil }
}

/// The fixed Offers sample: Starter 100 GB, Basic 200 GB, Pro 1 TB; Basic yearly is 22 % under twelve months.
@MainActor
private func sampleOffers(trial: Int? = 14, price: Bool = true) -> Offers {
    func plan(_ id: String, _ name: String, _ amount: String, _ unit: String, _ order: Int, _ mo: String, _ yr: String, _ pm: String, _ save: Int) -> OfferPlan {
        OfferPlan(id: id, name: name, storageBytes: 0, storageAmount: amount, storageUnit: unit, sortOrder: order, available: true, savingsPercent: save,
                  periods: [OfferPeriod(period: "monthly", productID: "io.beebeeb.\(id).monthly", displayPrice: price ? mo : nil, trialDays: trial),
                            OfferPeriod(period: "yearly", productID: "io.beebeeb.\(id).yearly", displayPrice: price ? yr : nil, perMonth: pm, trialDays: trial)])
    }
    return Offers(defaultPlan: "basic", plans: [
        plan("starter", "Starter", "100", "GB", 1, "€ 2,49", "€ 23,99", "2.00", 20),
        plan("basic", "Basic", "200", "GB", 2, "€ 4,99", "€ 46,99", "3.92", 22),
        plan("pro", "Pro", "1", "TB", 3, "€ 12,99", "€ 119,99", "10.00", 23),
    ])
}

@MainActor
private func paywall(trial: Int? = 14, price: Bool = true, locale: Locale = Locale(identifier: "nl_NL"), _ setup: @escaping @MainActor (StoreClient) -> Void) -> some View {
    let s = StoreClient(backend: FakePlanBackend(), app: "pass")
    s.offers = sampleOffers(trial: trial, price: price)
    s.load = .ready
    // Core sends the bare decimal; the tile shows it in the store's format (what StoreClient.remerge does with a Product).
    let style = Decimal.FormatStyle.Currency(code: "EUR", locale: locale)
    for p in s.offers.plans.flatMap(\.periods) {
        if let bare = p.perMonth, let f = StoreClient.formatPerMonth(bare, style: style) { s.perMonth[p.productID] = f }
    }
    setup(s)
    // The paywall clears any outcome when it opens; re-apply the state once it has appeared so the snapshot shows it.
    // The design frames are device captures: white page, status bar above and home indicator below.
    return PaywallView(store: s, onClose: {}, onSignInElsewhere: {})
        .task { try? await Task.sleep(nanoseconds: 100_000_000); setup(s) }
        .padding(.top, 36).padding(.bottom, 32)
        .background(Color(.systemBackground).ignoresSafeArea())
}

@MainActor
final class PaywallSnapshots: XCTestCase {
    /// PI-SAP01: the idle buy state, "Try 14 days free / then € 46,99 per year", before any tap.
    func testBuyIdle() { snap(paywall { _ in }, name: "paywall-buy-idle") }
    func testBuyingBasicYearly() { snap(paywall { $0.buying = "io.beebeeb.basic.yearly" }, name: "paywall-buying-basic-yearly") }
    func testLoading() { snap(paywall { $0.load = .loading }, name: "paywall-loading") }
    func testFailed() { snap(paywall { $0.load = .failed }, name: "paywall-failed") }
    func testActive() { snap(paywall { $0.outcome = .active("Basic") }, name: "paywall-active") }
    func testPending() { snap(paywall { $0.outcome = .pending }, name: "paywall-pending") }
    func testChargedNotDelivered() { snap(paywall { $0.message = "Your purchase went through, but it isn't on your account yet. Tap Restore Purchases to finish it." }, name: "paywall-charged") }
    /// No trial: the buy button reads "Subscribe" over "€ 46,99 per year".
    func testNoTrial() { snap(paywall(trial: nil) { _ in }, name: "paywall-no-trial") }
    /// A product StoreKit gave no price for: tiles show "–", the button reads "Choose a plan" and is disabled.
    func testMissingPrice() { snap(paywall(price: false) { _ in }, name: "paywall-missing-price") }
    func testPerMonthIsStoreFormatted() {
        XCTAssertEqual(StoreClient.formatPerMonth("3.92", style: .init(code: "EUR", locale: Locale(identifier: "nl_NL"))), "€\u{00A0}3,92")
        XCTAssertEqual(StoreClient.formatPerMonth("3.92", style: .init(code: "USD", locale: Locale(identifier: "en_US"))), "$3.92")
        XCTAssertNil(StoreClient.formatPerMonth("€ 3,92", style: .init(code: "EUR", locale: Locale(identifier: "nl_NL"))))
    }
    func testBuyIdleEnUS() { snap(paywall(locale: Locale(identifier: "en_US")) { _ in }, name: "paywall-buy-idle-en-US") }
    func testCtaTexts() {
        XCTAssertEqual(PaywallView.cta(OfferPeriod(period: "yearly", productID: "x", displayPrice: nil, trialDays: nil)).title, "Choose a plan")
        XCTAssertEqual(PaywallView.cta(OfferPeriod(period: "yearly", productID: "x", displayPrice: "€ 1", trialDays: nil)).title, "Subscribe")
    }
    func testOtherAccountMasked() { snap(paywall { $0.outcome = .otherAccount; $0.ownerMasked = "m•••@beebeeb.io" }, name: "paywall-other-masked") }
    func testOtherAccount() { snap(paywall { $0.outcome = .otherAccount }, name: "paywall-other") }
}
