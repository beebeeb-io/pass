import XCTest
@testable import Beebeeb_Pass

/// A wrong merge silently loses a user's "recently used" history.
final class UsageMigrationTests: XCTestCase {
    // 3 items, 5 keys.
    private let local: LoginUsage.UsageMap = [
        "a": ["github.com": 100, "github.com/orgs/acme": 200],
        "b": ["github.com": 300, "example.com": 400],
        "c": ["example.com": 500],
    ]

    private func count(_ m: [(item: String, key: String, ms: Int64)]) -> Int { m.count }

    func testMergesIntoEmptyMap() {
        let r = LoginUsage.merge(local: local, into: [:])
        XCTAssertEqual(r.merged, local)
        XCTAssertEqual(count(r.push), 5)
    }

    func testNewestWinsPerKeyAgainstSyncedMap() {
        let synced: LoginUsage.UsageMap = [
            "a": ["github.com": 150, "github.com/orgs/acme": 50], // synced newer, synced older
            "b": ["github.com": 300],                              // equal: nothing to push
            "z": ["other.com": 900],                               // only synced: kept
        ]
        let r = LoginUsage.merge(local: local, into: synced)
        XCTAssertEqual(r.merged["a"], ["github.com": 150, "github.com/orgs/acme": 200])
        XCTAssertEqual(r.merged["b"], ["github.com": 300, "example.com": 400])
        XCTAssertEqual(r.merged["c"], ["example.com": 500])
        XCTAssertEqual(r.merged["z"], ["other.com": 900])
        let pushed = Set(r.push.map { "\($0.item)|\($0.key)|\($0.ms)" })
        XCTAssertEqual(pushed, ["a|github.com/orgs/acme|200", "b|example.com|400", "c|example.com|500"])
    }
}
