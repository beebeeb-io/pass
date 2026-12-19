import XCTest
import UIKit
@testable import Beebeeb_Pass

/// pass-ios-otp 01: code identities follow a sync; the code is copied after a password fill; codes only on the saved host.
@MainActor
final class OneTimeCodeTests: XCTestCase {
    func testSyncThatMovedRewritesIdentitiesAndAnIdleOneDoesNot() async {
        let m = AppModel()
        var runs = 0
        let old = PushSync.shared.afterSync
        defer { PushSync.shared.afterSync = old }
        PushSync.shared.afterSync = { _ in runs += 1 }
        let none = await PushSync.shared.finishSync(moved: false, model: m)
        XCTAssertEqual(none, .noData); XCTAssertEqual(runs, 0)
        let moved = await PushSync.shared.finishSync(moved: true, model: m)
        XCTAssertEqual(moved, .newData); XCTAssertEqual(runs, 1)
    }

    #if DEBUG
    func testCodeIdentitiesExistOnlyForLoginsWithATotp() {
        let seed = PasskeyIdentities.debugT06Seed()
        let ids = PasskeyIdentities.buildOneTimeCodes(seed.items, usage: [seed.usage.vaultId: seed.usage])
        XCTAssertEqual(Set(ids.compactMap(\.recordIdentifier)), ["t06/t-host", "t06/t-page"])
    }

    /// 108: the app's full write keeps the login just filled first for 3 minutes, then item order again.
    func testFilledLoginsCodeIsStoredFirstThenItemOrder() {
        let seed = PasskeyIdentities.debugT06Seed(), usage = [seed.usage.vaultId: seed.usage]
        func order(_ last: LastFill?) -> [String] { PasskeyIdentities.buildOneTimeCodes(seed.items, usage: usage, last: last).compactMap(\.recordIdentifier) }
        let plain = order(nil), filled = plain.last ?? ""
        XCTAssertEqual(plain.count, 2)
        let last = LastFill(itemId: String(filled.split(separator: "/")[1]), vaultId: "t06", host: "github.com", at: 0)
        XCTAssertEqual(order(last), [filled] + plain.dropLast())
    }
    #endif

    func testCodesOnlyOnSavedHostAndSubdomains() {
        XCTAssertTrue(Site.offersCode(saved: "https://bank.co.at", onHost: "bank.co.at"))
        XCTAssertTrue(Site.offersCode(saved: "bank.co.at", onHost: "login.bank.co.at"))
        XCTAssertTrue(Site.offersCode(saved: "www.github.com/orgs/x", onHost: "github.com"))
        XCTAssertFalse(Site.offersCode(saved: "https://bank.co.at", onHost: "evil.co.at"))
        XCTAssertFalse(Site.offersCode(saved: "https://bank.co.at", onHost: "notbank.co.at"))
        XCTAssertFalse(Site.offersCode(saved: "https://login.bank.com", onHost: "bank.com"), "a sibling parent is not offered")
        XCTAssertFalse(Site.offersCode(saved: "https://bank.co.at", onHost: ""))
    }

    func testCopyCodeIsLocalOnlyAndExpires() {
        let board = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: board.name) }
        let now = Date()
        AutoFillModel.copyCode(secret: "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", now: now, board: board)
        let code = board.string ?? ""
        XCTAssertEqual(code.count, 6); XCTAssertTrue(code.allSatisfy(\.isNumber))
        AutoFillModel.copyCode(secret: "", now: now, board: board)
        XCTAssertEqual(board.string, code, "an empty secret copies nothing")
        let o = AutoFillModel.codeOptions(now: now)
        XCTAssertEqual(o[.localOnly] as? Bool, true)
        XCTAssertEqual(o[.expirationDate] as? Date, now.addingTimeInterval(60))
    }

    func testCodeCopiedOnlyWhenAnOfferingSiteMatchesThePageHost() {
        let s = "GEZDGNBVGY3TQOJQ"
        XCTAssertEqual(AutoFillModel.codeSecret(totp: s, urls: ["https://login.bank.com"], host: "login.bank.com"), s)
        XCTAssertNil(AutoFillModel.codeSecret(totp: s, urls: ["https://login.bank.com"], host: "evil.bank.com"))
        XCTAssertNil(AutoFillModel.codeSecret(totp: s, urls: ["https://bank.com"], host: ""))
        XCTAssertNil(AutoFillModel.codeSecret(totp: nil, urls: ["https://bank.com"], host: "bank.com"))
        XCTAssertNil(AutoFillModel.codeSecret(totp: s, urls: [], host: "bank.com"))
    }

    func testSingleLabelSavedHostOffersCodeOnlyOnItself() {
        XCTAssertTrue(Site.offersCode(saved: "http://localhost", onHost: "localhost"))
        XCTAssertFalse(Site.offersCode(saved: "http://localhost", onHost: "evil.localhost"))
    }

    func testDropUnlockedClearsPendingCodeAndPrompt() {
        let m = AutoFillModel(host: "", pick: { _, _ in }, cancel: {})
        m.fillTotp = "X"
        m.dropUnlocked()
        XCTAssertNil(m.fillTotp)
    }
}
