import XCTest
@testable import Beebeeb_Pass

final class ScanSignInTests: XCTestCase {
    func testWrongCodeAndSilentDeviceGetTheirOwnCopy() {
        XCTAssertTrue(ApproveModel.approveError("confirmation_failed").contains("doesn't match"))
        XCTAssertTrue(ApproveModel.approveError("link_waiting").contains("did not answer"))
        let v = AnonReviewed.parse(#"{"device_name":"Firefox on Linux","short_code":"482913"}"#)
        XCTAssertEqual(v?.deviceName, "Firefox on Linux")
        XCTAssertEqual(v?.spaced, "482 913")
        XCTAssertNil(AnonReviewed.parse(#"{"device_name":"x","short_code":""}"#))
    }
    func testRequestShowsDeviceAndPlace() {
        let r = LinkRequest.parse(#"{"link_id":"l1","device_name":"Firefox on Mac","device_kind":"extension","country":"NL","created_at":1,"expires_at":9999999999,"status":"pending"}"#)
        XCTAssertEqual(r?.name, "Firefox on Mac")
        XCTAssertNotNil(r?.countryName)
    }
}
