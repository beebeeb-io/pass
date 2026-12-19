import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 102: the last-fill record expires after 3 minutes, matches the site and is cleared.
final class LastFillTests: XCTestCase {
    private func suite() -> UserDefaults {
        let d = UserDefaults(suiteName: "lastfill-test")!
        d.removePersistentDomain(forName: "lastfill-test")
        return d
    }

    func testRecordIsReturnedForTheSameSiteUnderThreeMinutes() {
        let d = suite(), t = Date(timeIntervalSince1970: 1_000_000)
        LastFill.record(itemId: "i1", vaultId: "v1", host: "Localhost", now: t, in: d)
        XCTAssertEqual(LastFill.current(host: "localhost", now: t.addingTimeInterval(179), in: d)?.itemId, "i1")
        XCTAssertEqual(LastFill.current(host: "", now: t.addingTimeInterval(10), in: d)?.itemId, "i1", "a plain text field matches")
        XCTAssertNil(LastFill.current(host: "evil.com", now: t.addingTimeInterval(10), in: d))
    }

    func testRecordExpiresAfterThreeMinutesAndIsRemoved() {
        let d = suite(), t = Date(timeIntervalSince1970: 1_000_000)
        LastFill.record(itemId: "i1", vaultId: "v1", host: "localhost", now: t, in: d)
        XCTAssertNil(LastFill.current(host: "localhost", now: t.addingTimeInterval(180), in: d))
        XCTAssertNil(d.data(forKey: LastFill.key), "expired record is deleted")
    }

    func testClearRemovesTheRecordAndItHoldsNoSecret() throws {
        let d = suite()
        LastFill.record(itemId: "i1", vaultId: "v1", host: "localhost", in: d)
        let json = String(data: try XCTUnwrap(d.data(forKey: LastFill.key)), encoding: .utf8) ?? ""
        XCTAssertEqual(Set(try XCTUnwrap(JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any]).keys),
                       ["itemId", "vaultId", "host", "at"])
        LastFill.clear(in: d)
        XCTAssertNil(LastFill.current(host: "localhost", in: d))
    }

    func testNoRecordWithoutAHost() {
        let d = suite()
        LastFill.record(itemId: "i1", vaultId: "v1", host: "", in: d)
        XCTAssertNil(d.data(forKey: LastFill.key))
    }
}
