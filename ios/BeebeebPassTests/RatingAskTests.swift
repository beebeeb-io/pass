import XCTest
@testable import Beebeeb_Pass

/// The rating question of marketing P29: each "never" and the one moment it is due.
final class RatingAskTests: XCTestCase {
    private let version = "1.3.0"
    private let installed = Date(timeIntervalSince1970: 1_800_000_000)
    private let day: TimeInterval = 86_400

    private func after(_ seconds: TimeInterval) -> Date { installed.addingTimeInterval(seconds) }

    func testNeverInTheFirstThreeDays() {
        XCTAssertFalse(RatingAsk.due(now: installed, installed: installed, last: nil, version: version, clean: true))
        XCTAssertFalse(RatingAsk.due(now: after(day), installed: installed, last: nil, version: version, clean: true))
        XCTAssertFalse(RatingAsk.due(now: after(2 * day), installed: installed, last: nil, version: version, clean: true))
        XCTAssertFalse(RatingAsk.due(now: after(3 * day - 1), installed: installed, last: nil, version: version, clean: true))
        // An installed date in the future is never three days ago.
        XCTAssertFalse(RatingAsk.due(now: installed, installed: after(day), last: nil, version: version, clean: true))
    }

    func testDueOnTheFourthDay() {
        XCTAssertTrue(RatingAsk.due(now: after(3 * day), installed: installed, last: nil, version: version, clean: true))
        XCTAssertTrue(RatingAsk.due(now: after(10 * day), installed: installed, last: nil, version: version, clean: true))
    }

    func testNeverTwiceForTheSameVersion() {
        XCTAssertFalse(RatingAsk.due(now: after(10 * day), installed: installed, last: version, version: version, clean: true))
        // Another version asked before does not stop this one.
        XCTAssertTrue(RatingAsk.due(now: after(10 * day), installed: installed, last: "1.2.1", version: version, clean: true))
    }

    func testNeverWhenNotClean() {
        XCTAssertFalse(RatingAsk.due(now: after(10 * day), installed: installed, last: nil, version: version, clean: false))
        XCTAssertFalse(RatingAsk.due(now: after(10 * day), installed: installed, last: "1.2.1", version: version, clean: false))
    }

    func testDateAndVersionStayInTheAppsOwnDefaults() {
        let suite = "RatingAskTests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }

        let first = RatingAsk.installedDate(defaults: defaults, now: installed)
        XCTAssertEqual(first, installed)
        // A later call reads the same day back and does not move it.
        let later = RatingAsk.installedDate(defaults: defaults, now: after(5 * day))
        XCTAssertEqual(later, installed)

        // Fresh date stored: not due in the first three days, due after.
        XCTAssertFalse(RatingAsk.due(now: after(2 * day), defaults: defaults, version: version, clean: true))
        XCTAssertTrue(RatingAsk.due(now: after(4 * day), defaults: defaults, version: version, clean: true))

        // Asked for this version: never again in it.
        RatingAsk.markAsked(version: version, defaults: defaults)
        XCTAssertEqual(defaults.string(forKey: RatingAsk.askedKey), version)
        XCTAssertFalse(RatingAsk.due(now: after(20 * day), defaults: defaults, version: version, clean: true))
        // The next version is asked again after a clean import.
        XCTAssertTrue(RatingAsk.due(now: after(20 * day), defaults: defaults, version: "1.4.0", clean: true))
    }
}
