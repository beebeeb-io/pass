import XCTest
@testable import Beebeeb_Pass

/// The Activity feed shows lines without a gap, and tells a change inside a named group.
@MainActor
final class ActivityFeedTests: XCTestCase {
    private func entry(_ item: String, _ at: Int64, _ id: String = UUID().uuidString) -> ActivityEntry {
        ActivityEntry(id: id, itemId: item, title: "Item", kind: "edited", detail: "Edited", at: at)
    }

    private func item(_ json: String) throws -> PassItem {
        try JSONDecoder().decode(PassItem.self, from: Data(json.utf8))
    }

    func testOnlyLinesWithoutAGapAreShown() {
        // Item A was asked; its old line is older than the newest change of B, which was not asked.
        let order: [(id: String, updated: Int64)] = [("a", 500), ("b", 1000)]
        let lines = [entry("a", 1500, "a-1"), entry("a", 400, "a-old"), entry("b", 1000, "b-first")]
        let shown = ActivityModel.shown(order: order, asked: 1, lines: lines)
        XCTAssertEqual(shown.map(\.id), ["a-1", "b-first"])
    }

    /// Seconds apart: two lines of one item within two seconds are one line.
    func testAllLinesWhenAllWereAsked() {
        let order: [(id: String, updated: Int64)] = [("a", 5_000), ("b", 10_000)]
        let lines = [entry("a", 15_000, "a-1"), entry("a", 4_000, "a-old"), entry("b", 10_000, "b-first")]
        let shown = ActivityModel.shown(order: order, asked: 2, lines: lines)
        XCTAssertEqual(shown.map(\.id), ["a-1", "b-first", "a-old"])
    }

    func testAChangeInANamedGroupIsTold() throws {
        let old = try item(#"{"type":"login","title":"Bank","created":1,"updated":1,"fields":[{"id":"u","name":"username","kind":"text","value":"anna"}],"sections":[{"id":"s1","name":"Extra","fields":[{"id":"f1","name":"Account number","kind":"text","value":"NL00"}]}]}"#)
        let new = try item(#"{"type":"login","title":"Bank","created":1,"updated":2,"fields":[{"id":"u","name":"username","kind":"text","value":"anna"}],"sections":[{"id":"s1","name":"Extra","fields":[{"id":"f1","name":"Account number","kind":"text","value":"NL99"}]}]}"#)
        let detail = ActivityModel.describe(new, old)
        XCTAssertTrue(detail.contains("Account number"), detail)
        XCTAssertFalse(detail.contains("NL99"), detail)
    }
}
