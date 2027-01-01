import XCTest
@testable import Beebeeb_Pass

final class AutoFillCardTests: XCTestCase {
    func testShowsWhenOffWithLoginsAndNotPutAway() {
        XCTAssertTrue(AutoFillCard.show(isOn: false, logins: 1, putAway: false, planLine: false))
        XCTAssertTrue(AutoFillCard.show(isOn: false, logins: 12, putAway: false, planLine: false))
    }

    func testHiddenWhenOn() {
        XCTAssertFalse(AutoFillCard.show(isOn: true, logins: 5, putAway: false, planLine: false))
    }

    func testHiddenWithoutLogins() {
        XCTAssertFalse(AutoFillCard.show(isOn: false, logins: 0, putAway: false, planLine: false))
    }

    func testHiddenWhenPutAway() {
        XCTAssertFalse(AutoFillCard.show(isOn: false, logins: 5, putAway: true, planLine: false))
    }

    func testPlanLineGoesFirst() {
        XCTAssertFalse(AutoFillCard.show(isOn: false, logins: 5, putAway: false, planLine: true))
        XCTAssertFalse(AutoFillCard.show(isOn: true, logins: 0, putAway: true, planLine: true))
    }
}
