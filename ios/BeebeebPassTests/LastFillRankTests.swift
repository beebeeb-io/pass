import XCTest
import AuthenticationServices
@testable import Beebeeb_Pass

/// pass-ios-launch 105: after a password fill the QuickType identities of the filled login rank first (password and
/// one-time code), the login raised before drops back, and 3 minutes / lock / sign-out lower it again.
final class LastFillRankTests: XCTestCase {
    private var saved: [[any ASCredentialIdentity]] = []
    private var oldSaver: (([any ASCredentialIdentity]) async throws -> Void)!
    private var oldEnabled: (() async -> Bool)!

    override func setUp() {
        saved = []
        oldSaver = RankBoost.saver; oldEnabled = RankBoost.isEnabled
        RankBoost.isEnabled = { true }
        RankBoost.saver = { [unowned self] ids in self.saved.append(ids) }
    }
    override func tearDown() { RankBoost.saver = oldSaver; RankBoost.isEnabled = oldEnabled }

    private func suite() -> UserDefaults {
        let d = UserDefaults(suiteName: "lastfillrank-test")!
        d.removePersistentDomain(forName: "lastfillrank-test")
        return d
    }
    private let t = Date(timeIntervalSince1970: 1_800_000_000)
    private let urls = ["https://app.beebeeb.io/login"]

    private func ranks(_ ids: [any ASCredentialIdentity]) -> (pw: [String: Int], code: [String: Int]) {
        var pw: [String: Int] = [:], code: [String: Int] = [:]
        for i in ids {
            if let p = i as? ASPasswordCredentialIdentity { pw[p.recordIdentifier ?? ""] = p.rank }
            if let c = i as? ASOneTimeCodeCredentialIdentity { code[c.recordIdentifier ?? ""] = c.rank }
        }
        return (pw, code)
    }

    func testRaiseWritesPasswordAndCodeIdentityAboveEveryNormalRank() async {
        let d = suite()
        await RankBoost.raise(record: "v/a", label: "a@x", code: true, urls: urls, host: "app.beebeeb.io", now: t, in: d)
        let r = ranks(saved[0])
        let normal = LoginRank.quickTypeRank(savedURL: "https://x.io/1/2/3/4/5/6/7", lastUsedHere: t.addingTimeInterval(1e8))
        XCTAssertGreaterThan(r.pw["v/a"] ?? 0, normal)
        XCTAssertGreaterThan(r.code["v/a"] ?? 0, normal)
        XCTAssertNotNil(RankBoost.load(in: d))
    }

    func testPasswordOnlyLoginGetsNoCodeIdentity() async {
        let d = suite()
        await RankBoost.raise(record: "v/a", label: "a@x", code: false, urls: urls, host: "app.beebeeb.io", now: t, in: d)
        XCTAssertTrue(ranks(saved[0]).code.isEmpty)
    }

    func testSecondLoginTakesOverAndTheFirstIsLoweredInTheSameWrite() async {
        let d = suite()
        await RankBoost.raise(record: "v/a", label: "a@x", code: true, urls: urls, host: "app.beebeeb.io", now: t, in: d)
        await RankBoost.raise(record: "v/b", label: "b@x", code: true, urls: urls, host: "app.beebeeb.io", now: t.addingTimeInterval(20), in: d)
        let r = ranks(saved[1])
        XCTAssertLessThan(r.code["v/a"] ?? .max, RankBoost.bit, "the first login is back to its normal rank")
        XCTAssertGreaterThanOrEqual(r.code["v/b"] ?? 0, RankBoost.bit)
        XCTAssertEqual(RankBoost.load(in: d)?.entries.map(\.record), ["v/b"])
    }

    func testLowerPutsTheRanksBackAndForgets() async {
        let d = suite()
        await RankBoost.raise(record: "v/a", label: "a@x", code: true, urls: urls, host: "app.beebeeb.io", now: t, in: d)
        await RankBoost.lower(in: d)
        let r = ranks(saved[1])
        XCTAssertLessThan(r.pw["v/a"] ?? .max, RankBoost.bit)
        XCTAssertLessThan(r.code["v/a"] ?? .max, RankBoost.bit)
        XCTAssertNil(RankBoost.load(in: d))
        await RankBoost.lower(in: d)
        XCTAssertEqual(saved.count, 2, "nothing raised, nothing written")
    }

    func testLowerIfExpiredWaitsForThreeMinutes() async {
        let d = suite()
        await RankBoost.raise(record: "v/a", label: "a@x", code: true, urls: urls, host: "app.beebeeb.io", now: t, in: d)
        await RankBoost.lowerIfExpired(now: t.addingTimeInterval(179), in: d)
        XCTAssertEqual(saved.count, 1); XCTAssertNotNil(RankBoost.load(in: d))
        await RankBoost.lowerIfExpired(now: t.addingTimeInterval(181), in: d)
        XCTAssertEqual(saved.count, 2); XCTAssertNil(RankBoost.load(in: d))
    }

    func testForgetDropsTheRecordWithoutWriting() async {
        let d = suite()
        await RankBoost.raise(record: "v/a", label: "a@x", code: true, urls: urls, host: "app.beebeeb.io", now: t, in: d)
        RankBoost.forget(in: d)
        XCTAssertNil(RankBoost.load(in: d))
        XCTAssertEqual(saved.count, 1)
    }

    func testNoWriteWhenAutoFillIsOffOrHostUnrelated() async {
        let d = suite()
        await RankBoost.raise(record: "v/a", label: "a@x", code: true, urls: urls, host: "evil.com", now: t, in: d)
        XCTAssertTrue(saved.isEmpty); XCTAssertNil(RankBoost.load(in: d), "no saved website matches the asking host")
        RankBoost.isEnabled = { false }
        await RankBoost.raise(record: "v/a", label: "a@x", code: true, urls: urls, host: "app.beebeeb.io", now: t, in: d)
        XCTAssertTrue(saved.isEmpty)
    }

    func testHostMatchIsDomainNotUrlAndCoversSubdomains() {
        XCTAssertEqual(RankBoost.entries(record: "v/a", label: "l", code: true, urls: ["https://app.beebeeb.io/x"], host: "app.beebeeb.io", now: t).map(\.host), ["app.beebeeb.io"])
        XCTAssertEqual(RankBoost.entries(record: "v/a", label: "l", code: true, urls: ["https://beebeeb.io"], host: "app.beebeeb.io", now: t).map(\.host), ["beebeeb.io"],
                       "the identity keeps its saved host so the write replaces it")
        XCTAssertTrue(RankBoost.related("beebeeb.io", "APP.beebeeb.io"))
        XCTAssertFalse(RankBoost.related("beebeeb.io", "notbeebeeb.io"))
        XCTAssertFalse(RankBoost.related("", "beebeeb.io"))
    }
}
