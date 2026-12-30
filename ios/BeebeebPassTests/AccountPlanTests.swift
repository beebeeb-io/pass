import BeebeebAccountKit
import XCTest
@testable import Beebeeb_Pass

final class AccountPlanTests: XCTestCase {
    private static func plan(_ id: String, _ order: Int) -> OfferPlan {
        OfferPlan(id: id, name: id.capitalized, storageBytes: 0, storageAmount: "1", storageUnit: "GB", sortOrder: order,
                  periods: ["monthly", "yearly"].map { OfferPeriod(period: $0, productID: "io.beebeeb.pass.\(id).\($0)") })
    }
    private static let offers = Offers(plans: [plan("starter", 1), plan("basic", 2), plan("pro", 3)])

    func testAppleStateShowsRenewalAndOtherPlansOfTheSamePeriod() {
        let s = PlanState.parse(#"{"plan":"basic","billing_source":"apple","apple_product_id":"io.beebeeb.pass.basic.yearly","renews":true,"expires_at":"2027-01-05T00:00:00Z"}"#)
        XCTAssertEqual(s?.source, .apple)
        XCTAssertEqual(s?.planName, "Basic")
        XCTAssertEqual(s?.renews, true)
        XCTAssertNotNil(s?.expires)
        XCTAssertEqual(s?.otherProductIDs(in: Self.offers), ["io.beebeeb.pass.starter.yearly", "io.beebeeb.pass.pro.yearly"])
        XCTAssertEqual(s?.detail(format: { _ in "5 Jan" }), "Renews 5 Jan")
    }

    func testAppleStateThatDoesNotRenewSaysEnds() {
        let s = PlanState.parse(#"{"plan":"starter","billing_source":"apple","apple_product_id":"io.beebeeb.pass.starter.monthly","renews":false,"expires_at":"2027-01-05T00:00:00Z"}"#)
        XCTAssertEqual(s?.detail(format: { _ in "5 Jan" }), "Ends 5 Jan")
    }

    func testWebStateHasNoPurchaseOffer() {
        let s = PlanState.parse(#"{"plan":"pro","billing_source":"web"}"#)
        XCTAssertEqual(s?.source, .web)
        XCTAssertEqual(s?.planName, "Pro")
        XCTAssertEqual(s?.otherProductIDs(in: Self.offers), [])
        XCTAssertEqual(s?.detail(), "Managed on the web")
    }

    func testGooglePlayPlanSaysWhereItIsPaid() {
        let s = PlanState.parse(#"{"plan":"pro","billing_source":"google_play","renews":true,"expires_at":"2027-01-05T00:00:00Z"}"#)
        XCTAssertEqual(s?.source, .google)
        XCTAssertEqual(s?.planName, "Pro")
        XCTAssertEqual(s?.detail(format: { _ in "5 Jan" }), "Renews 5 Jan")
        let held = s?.held
        XCTAssertEqual(held?.planID, "pro")
        XCTAssertEqual(held?.name, "Pro")
        XCTAssertEqual(held?.note, "This plan is paid through Google Play. Change or cancel it in your Google Play subscriptions.")
        XCTAssertEqual(held?.manageURL, URL(string: "https://play.google.com/store/account/subscriptions"))
        XCTAssertEqual(held?.hasSync, true)
        XCTAssertEqual(s?.otherProductIDs(in: Self.offers), [])
        XCTAssertEqual(s?.boughtInPass, false)
    }

    func testNoPlanAndUnknownSource() {
        XCTAssertEqual(PlanState.parse(#"{"plan":"none","billing_source":"none"}"#)?.source, PlanState.Source.none)
        XCTAssertEqual(PlanState.parse(#"{"plan":"none","billing_source":"stripe"}"#)?.source, PlanState.Source.unknown)
        XCTAssertEqual(PlanState.parse(#"{"plan":"none"}"#)?.planName, "No plan")
        XCTAssertNil(PlanState.parse("{}"))
    }
}
