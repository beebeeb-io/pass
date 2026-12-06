import Combine
import XCTest
@testable import Beebeeb_Pass

/// pass-ios-items-autofill 23: after a relaunch the password unlock hung on its spinner, the main thread at 100 %. Home is
/// built under the lock screen during the unlock; its `.onReceive(app.$stage)` got the replayed `.locked` on every
/// resubscription and called `RecentUse.clear()`, whose empty write still published, which re-ran Home's body, which
/// resubscribed. These pin both halves of that loop.
@MainActor
final class RenderLoopTests: XCTestCase {
    func testClearOnEmptyRecentUsePublishesNothing() {
        let r = RecentUse()
        var fired = 0
        let c = r.objectWillChange.sink { fired += 1 }
        r.clear(); r.clear(); r.clear()
        XCTAssertEqual(fired, 0, "an empty clear must not publish: Home observes RecentUse")
        r.touch("a")
        XCTAssertEqual(fired, 1)
        r.clear()
        XCTAssertEqual(fired, 2)
        XCTAssertTrue(r.used.isEmpty)
        r.clear()
        XCTAssertEqual(fired, 2)
        c.cancel()
    }

    func testLoopCheckTripsOnABodyStormOnly() {
        #if DEBUG
        let keep = Perf.loopTripped
        var tripped: [String] = []
        Perf.loopTripped = { tripped.append($0) }
        defer { Perf.loopTripped = keep }
        // A normal unlock: some dozens of body runs, spread out.
        for i in 0..<100 { Perf.loopCheck("calm", now: 1_000_000_000_000 + UInt64(i) * 20_000_000) }
        XCTAssertTrue(tripped.isEmpty)
        // The loop: hundreds of runs inside one second trip once.
        for i in 0..<1000 { Perf.loopCheck("storm", now: 2_000_000_000_000 + UInt64(i) * 100_000) }
        XCTAssertEqual(tripped, ["storm"])
        #endif
    }
}
