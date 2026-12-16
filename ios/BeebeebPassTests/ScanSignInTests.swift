import XCTest
@testable import Beebeeb_Pass

final class ScanSignInTests: XCTestCase {
    func testWrongCodeAndSilentDeviceGetTheirOwnCopy() {
        XCTAssertTrue(ApproveModel.approveError("confirmation_failed").contains("doesn't match"))
        XCTAssertTrue(ApproveModel.approveError("link_waiting").contains("did not answer"))
    }
    func testRequestShowsDeviceAndPlace() {
        let r = LinkRequest.parse(#"{"link_id":"l1","device_name":"Firefox on Mac","device_kind":"extension","country":"NL","created_at":1,"expires_at":9999999999,"status":"pending"}"#)
        XCTAssertEqual(r?.name, "Firefox on Mac")
        XCTAssertNotNil(r?.countryName)
    }
}
