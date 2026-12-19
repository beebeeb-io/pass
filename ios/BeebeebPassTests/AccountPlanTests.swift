import XCTest
@testable import Beebeeb_Pass

final class AccountPlanTests: XCTestCase {
    func testAppleStateShowsRenewalAndOtherPlansOfTheSamePeriod() {
        let s = PlanState.parse(#"{"plan":"basic","billing_source":"apple","apple_product_id":"io.beebeeb.pass.basic.yearly","renews":true,"expires_at":"2027-01-05T00:00:00Z"}"#)
        XCTAssertEqual(s?.source, .apple)
        XCTAssertEqual(s?.planName, "Basic")
        XCTAssertEqual(s?.renews, true)
        XCTAssertNotNil(s?.expires)
        XCTAssertEqual(s?.otherProductIDs, ["io.beebeeb.pass.starter.yearly", "io.beebeeb.pass.pro.yearly"])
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
        XCTAssertEqual(s?.otherProductIDs, [])
        XCTAssertEqual(s?.detail(), "Managed on the web")
    }

    func testNoPlanAndUnknownSourceAreNone() {
        XCTAssertEqual(PlanState.parse(#"{"plan":"none","billing_source":"none"}"#)?.source, PlanState.Source.none)
        XCTAssertEqual(PlanState.parse(#"{"plan":"none","billing_source":"stripe"}"#)?.source, PlanState.Source.none)
        XCTAssertEqual(PlanState.parse(#"{"plan":"none"}"#)?.planName, "No plan")
        XCTAssertNil(PlanState.parse("{}"))
    }
}
