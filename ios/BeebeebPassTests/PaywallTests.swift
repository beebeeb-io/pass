import StoreKit
import StoreKitTest
import SwiftUI
import XCTest
@testable import Beebeeb_Pass

/// The plans sheet (pass-ios-launch 126, design F): storage per plan, the yearly saving and the buy button's text from
/// StoreKit's prices (BeebeebPass.storekit). With BB_PAYWALL_SHOTS set (xcodebuild: TEST_RUNNER_BB_PAYWALL_SHOTS=<dir>)
/// it also renders the sheet for every plan and period, light, Accessibility XL and Plan active, into that folder.
private final class ShotServer: PlanServer, @unchecked Sendable {
    let token = UUID().uuidString
    private let lock = NSLock()
    private var _submitted = 0
    var submitted: Int { lock.lock(); defer { lock.unlock() }; return _submitted }
    func accountToken() throws -> String { token }
    func submit(jws: String) throws { lock.lock(); _submitted += 1; lock.unlock() }
}

@MainActor
final class PaywallTests: XCTestCase {
    private var session: SKTestSession!
    private var server: ShotServer!
    private var store: StoreModel!

    override func setUp() async throws {
        let url = try XCTUnwrap(Bundle(for: PaywallTests.self).url(forResource: "BeebeebPass", withExtension: "storekit"))
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("storekit-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let copy = dir.appendingPathComponent("BeebeebPass.storekit")
        try FileManager.default.copyItem(at: url, to: copy)
        session = try SKTestSession(contentsOf: copy)
        session.resetToDefaultState()
        session.clearTransactions()
        session.disableDialogs = true
        server = ShotServer()
        let s = server!
        store = StoreModel(server: { s })
        await store.loadProducts()
    }

    override func tearDown() async throws {
        for await result in Transaction.unfinished { if case .verified(let t) = result { await t.finish() } }
        session.clearTransactions()
    }

    func testStoragePerPlanAndProductIdsUnchanged() {
        XCTAssertEqual(PassPlans.storageText("starter"), "100 GB")
        XCTAssertEqual(PassPlans.storageText("basic"), "200 GB")
        XCTAssertEqual(PassPlans.storageText("pro"), "1 TB")
        XCTAssertEqual(PassPlans.defaultPlan, "basic")
        XCTAssertEqual(PassPlans.productIDs, ["io.beebeeb.pass.starter.monthly", "io.beebeeb.pass.starter.yearly",
                                              "io.beebeeb.pass.basic.monthly", "io.beebeeb.pass.basic.yearly",
                                              "io.beebeeb.pass.pro.monthly", "io.beebeeb.pass.pro.yearly"])
    }

    func testSavingsFromTheTwoPrices() {
        XCTAssertEqual(PassPlans.savingsPercent(monthly: Decimal(string: "4.99")!, yearly: Decimal(string: "46.99")!), 22)
        XCTAssertEqual(PassPlans.savingsPercent(monthly: Decimal(string: "2.49")!, yearly: Decimal(string: "23.99")!), 20)
        XCTAssertEqual(PassPlans.savingsPercent(monthly: Decimal(string: "12.99")!, yearly: Decimal(string: "129.99")!), 17)
        XCTAssertNil(PassPlans.savingsPercent(monthly: 5, yearly: 60), "not cheaper: no badge")
        XCTAssertNil(PassPlans.savingsPercent(monthly: 5, yearly: 70))
        XCTAssertNil(PassPlans.savingsPercent(monthly: 0, yearly: 10))
    }

    /// The button says what is charged: the trial and the product's own StoreKit price and period, for all six.
    func testButtonTextMatchesEachProduct() throws {
        XCTAssertEqual(store.products.count, 6)
        for p in store.products {
            let yearly = p.id.hasSuffix(".yearly")
            let per = yearly ? "per year" : "per month"
            let trial = PaywallStep.cta(product: p, trialDays: store.trialDays[p.id])
            XCTAssertEqual(trial.title, "Try 14 days free", p.id)
            XCTAssertEqual(trial.sub, "then \(p.displayPrice) \(per)", p.id)
            let plain = PaywallStep.cta(product: p, trialDays: nil)
            XCTAssertEqual(plain.title, "Subscribe", p.id)
            XCTAssertEqual(plain.sub, "\(p.displayPrice) \(per)", p.id)
        }
        XCTAssertEqual(PaywallStep.cta(product: nil, trialDays: nil).title, "Choose a plan")
    }

    // MARK: shots (only with BB_PAYWALL_SHOTS)

    private var shotDir: URL? { ProcessInfo.processInfo.environment["BB_PAYWALL_SHOTS"].map { URL(fileURLWithPath: $0, isDirectory: true) } }

    private func show(_ plan: String, _ period: String, dark: Bool = true, size: DynamicTypeSize = .large) -> UIWindow {
        let app = AppModel()
        let m = UpgradeModel(app: app)
        m.refusedWrite = true
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first!
        let window = UIWindow(windowScene: scene)
        window.windowLevel = .alert + 1
        window.overrideUserInterfaceStyle = dark ? .dark : .light
        let st: StoreModel = store
        let root = Themed {
            NavigationStack {
                PaywallStep(m: m, store: st, close: {}, initialPlan: plan, initialPeriod: period)
                    .padding(.horizontal, 20).padding(.bottom, 12)
            }
        }
        .environmentObject(app)
        .environment(\.dynamicTypeSize, size)
        window.rootViewController = UIHostingController(rootView: root)
        window.makeKeyAndVisible()
        return window
    }

    private func shoot(_ window: UIWindow, _ name: String) async throws {
        try await Task.sleep(for: .seconds(1.2))
        let format = UIGraphicsImageRendererFormat()
        format.preferredRange = .standard   // sRGB, as the design file is
        let img = UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { _ in window.drawHierarchy(in: window.bounds, afterScreenUpdates: true) }
        let dir = try XCTUnwrap(shotDir)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try XCTUnwrap(img.pngData()).write(to: dir.appendingPathComponent("\(name).png"))
    }

    func testShotsEveryPlanAndPeriod() async throws {
        try XCTSkipIf(shotDir == nil, "set BB_PAYWALL_SHOTS to render the sheet")
        for plan in PassPlans.plans { for period in PassPlans.periods {
            let w = show(plan, period)
            try await shoot(w, "\(plan)-\(period)-dark")
            w.isHidden = true
        } }
        for period in PassPlans.periods {
            let w = show("basic", period, dark: false)
            try await shoot(w, "basic-\(period)-light")
            w.isHidden = true
        }
        let ax = show("basic", "yearly", size: .accessibility3)
        try await shoot(ax, "basic-yearly-axxl")
        ax.isHidden = true
        let axl = show("basic", "yearly", dark: false, size: .accessibility3)
        try await shoot(axl, "basic-yearly-axxl-light")
        axl.isHidden = true
    }

    /// Buy through StoreKit (test session): the server gets the JWS and the sheet turns into Plan active.
    func testShotBuyEndsInPlanActive() async throws {
        try XCTSkipIf(shotDir == nil, "set BB_PAYWALL_SHOTS to render the sheet")
        for dark in [true, false] {
            session.clearTransactions()
            let w = show("basic", "yearly", dark: dark)
            try await Task.sleep(for: .seconds(1))
            let p = try XCTUnwrap(store.products.first { $0.id == "io.beebeeb.pass.basic.yearly" })
            await store.purchase(p)
            XCTAssertEqual(store.outcome, .active("Basic"))
            try await shoot(w, "plan-active-\(dark ? "dark" : "light")")
            w.isHidden = true
        }
        XCTAssertEqual(server.submitted, 2)
    }
}
