import BeebeebContinue
import Security
import XCTest
@testable import Beebeeb_Pass

@MainActor
final class ContinueModelTests: XCTestCase {
    private let acct = DriveAccount(token: "drive-token", apiBase: URL(string: "https://api.beebeeb.io/api")!, userId: "u1")

    private func seam(key: DriveKeyResult = .key([1, 2, 3]), result: Result<ContinueResult, Error> = .success(.signedIn),
                      email: String = "noor@beebeeb.io", calls: CallLog = CallLog()) -> ContinueSeam {
        ContinueSeam(
            find: { nil },
            open: { _, _ in calls.asked += 1; return ContinueOpened(token: "kit-token", seal: Data([9]), secret: SecretBox(Data([4, 5, 6]))) },
            remove: { calls.removed.append($0.userId) },
            isOn: { calls.isOn.append($0); return true },
            detect: { _ in self.acct },
            email: { _ in email },
            unwrap: { _ in calls.unwrapped += 1; return key },
            continueCall: { _, base, account, o, _ in calls.host = (base, o.token, account, o.seal, o.secret.data); return try result.get() },
            faceIDAvailable: { true },
            persist: { _, e in calls.persisted = e },
            openVault: { calls.opened = true })
    }

    func testDetectSetsCard() async {
        let m = AppModel(); m.seam = seam()
        await m.detectAccount()
        XCTAssertEqual(m.driveCard, DriveCard(email: "noor@beebeeb.io", initial: "N", faceID: true, app: "Drive", userId: "u1", holder: nil))
    }

    func testDetectWithoutDriveClearsCard() async {
        let m = AppModel(); var s = seam(); s.detect = { _ in nil }; m.seam = s
        await m.detectAccount()
        XCTAssertNil(m.driveCard)
    }

    func testFirstLaunchOpensSignInOnce() async {
        let m = AppModel(); m.seam = seam()
        await m.detectAccount()
        XCTAssertTrue(m.showSignIn)
        m.showSignIn = false   // Back to the Welcome
        await m.detectAccount()
        XCTAssertFalse(m.showSignIn)
    }

    func testContinueSignedInUnlocks() async {
        let calls = CallLog()
        let m = AppModel(); m.seam = seam(calls: calls)
        await m.detectAccount()
        await m.continueAccount()
        XCTAssertEqual(m.stage, .unlocked)
        XCTAssertEqual(calls.persisted, "noor@beebeeb.io")
        XCTAssertEqual(calls.host?.1, "drive-token")
        XCTAssertEqual(calls.host?.2, "u1")
        XCTAssertNil(calls.host?.3, "an older Drive leaves the plain key")
        XCTAssertTrue(calls.opened)
        XCTAssertEqual(m.continueState, .idle)
        XCTAssertNil(m.driveCard)
    }

    func testPersistFailureRevokesOnceAndFails() async {
        let calls = CallLog()
        let m = AppModel(); var s = seam(calls: calls)
        s.persist = { _, _ in throw PassFfiError.Failed(message: "keychain") }
        s.revoke = { calls.revoked += 1 }
        m.seam = s
        await m.detectAccount()
        await m.continueAccount()
        XCTAssertEqual(calls.revoked, 1)
        XCTAssertEqual(m.continueState, .wentWrong)
        XCTAssertNotEqual(m.stage, .unlocked)
        XCTAssertFalse(m.session.isSignedIn())
        XCTAssertFalse(m.store.hasAccount)
        XCTAssertFalse(calls.opened)
    }

    func testCancelledAndFailedKeyMapToState() async {
        let m = AppModel(); m.seam = seam(key: .cancelled)
        await m.detectAccount()
        await m.continueAccount()
        XCTAssertEqual(m.continueState, .cancelled)
        XCTAssertNotEqual(m.stage, .unlocked)
        m.seam = seam(key: .failed)
        await m.continueAccount()
        XCTAssertEqual(m.continueState, .failed)
        m.seam = seam(key: .unavailable)
        await m.continueAccount()
        XCTAssertEqual(m.continueState, .wentWrong)
    }

    /// Back while the call still runs: its answer opens nothing and keeps nothing on this iPhone.
    func testBackWhileItWorksKeepsNothing() async {
        let calls = CallLog()
        let m = AppModel(); var s = seam(calls: calls)
        s.continueCall = { [unowned m] _, _, _, _, _ in await m.cancelContinue(); return .signedIn }
        m.seam = s
        await m.detectAccount()
        let old = m.session
        await m.continueAccount()
        XCTAssertFalse(m.session === old, "the call ends on its own session")
        XCTAssertNil(calls.persisted)
        XCTAssertFalse(calls.opened)
        XCTAssertEqual(m.continueState, .idle)
        XCTAssertNotEqual(m.stage, .unlocked)
        XCTAssertNotNil(m.driveCard, "the card can be tried again")
    }

    /// Every try has a session of its own, and what was typed for a sign-in is not kept beside it.
    func testATryStartsOnItsOwnSession() async {
        let m = AppModel(); m.seam = seam(key: .cancelled)
        await m.detectAccount()
        m.password = "typed"
        let old = m.session
        await m.continueAccount()
        XCTAssertFalse(m.session === old)
        XCTAssertEqual(m.password, "")
        XCTAssertEqual(m.continueState, .cancelled)
    }

    /// Back and Continue again while the first question still runs: its answer goes nowhere, the second question decides.
    func testTheAnswerOfAnEarlierQuestionIsNotUsed() async {
        for key in [DriveKeyResult.key([1, 2, 3]), .cancelled] {
            let calls = CallLog()
            let m = AppModel(); var s = seam(calls: calls)
            s.unwrap = { [unowned m] _ in
                await MainActor.run { m.cancelContinue(); m.continueTry += 1; m.continueState = .prompting }
                return key
            }
            m.seam = s
            await m.detectAccount()
            await m.continueAccount()
            XCTAssertNil(calls.host)
            XCTAssertEqual(m.continueState, .prompting)
        }
    }

    func testNotEnabled() async {
        let m = AppModel(); m.seam = seam(result: .success(.notEnabled))
        await m.detectAccount()
        await m.continueAccount()
        XCTAssertEqual(m.continueState, .notEnabled)
        XCTAssertNotEqual(m.stage, .unlocked)
    }

    func testOfflineAndWentWrong() async {
        let m = AppModel(); m.seam = seam(result: .failure(FetchError.Network(message: "The Internet connection appears to be offline")))
        await m.detectAccount()
        await m.continueAccount()
        XCTAssertEqual(m.continueState, .offline)
        m.seam = seam(result: .failure(PassFfiError.Failed(message: "boom")))
        await m.continueAccount()
        XCTAssertEqual(m.continueState, .wentWrong)
    }

    func testHostSignedOutClearsCard() async {
        let m = AppModel(); m.seam = seam(result: .failure(PassFfiError.Failed(message: "host_signed_out")))
        await m.detectAccount()
        XCTAssertNotNil(m.driveCard)
        await m.continueAccount()
        XCTAssertNil(m.driveCard)
        XCTAssertNotEqual(m.stage, .unlocked)
    }

    /// Each code of the call has its own state; the card stays for all but an app that is signed out.
    func testEachCodeGivesItsState() async {
        let codes: [(String, ContinueState)] = [
            ("host_signed_out", .gone), ("app_session_off", .notOffered), ("product_off", .notOffered), ("caller_not_proven", .notProven),
            ("account_suspended", .suspended), ("account_deleted", .deleted), ("rate_limited", .tooOften), ("offline", .offline),
            ("other_account", .wentWrong), ("wrong_key", .wentWrong), ("unexpected", .wentWrong),
        ]
        for (code, state) in codes {
            let m = AppModel(); m.seam = seam(result: .failure(PassFfiError.Failed(message: code)))
            await m.detectAccount()
            await m.continueAccount()
            XCTAssertEqual(m.continueState, state, code)
            XCTAssertEqual(m.driveCard == nil, state == .gone, code)
            XCTAssertEqual(m.continuing?.app, "Drive", code)
            XCTAssertNotEqual(m.stage, .unlocked, code)
        }
    }

    func testWhatTheQuestionEndedIn() {
        XCTAssertEqual(ContinueState.unopened(ContinueDoorError.cancelled), .cancelled)
        XCTAssertEqual(ContinueState.unopened(CancellationError()), .cancelled)
        XCTAssertEqual(ContinueState.unopened(ContinueDoorError.notConfirmed), .failed)
        XCTAssertEqual(ContinueState.unopened(ContinueDoorError.gone), .gone)
        XCTAssertEqual(ContinueState.unopened(ContinueDoorError.older), .notOffered)
        XCTAssertEqual(ContinueState.unopened(ContinueDoorError.store), .wentWrong)
    }

    func testNoCardWhenTheServerDoesNotOfferIt() async {
        let calls = CallLog()
        let m = AppModel(); var s = seam(calls: calls); s.isOn = { calls.isOn.append($0); return false }; m.seam = s
        await m.detectAccount()
        XCTAssertNil(m.driveCard)
        XCTAssertEqual(calls.isOn, ["u1"])
    }

    /// The card another app left goes before the older Drive, and the call is about the account of that card.
    func testTheCardOfTheKitGoesFirst() async throws {
        let calls = CallLog(), who = try holder()
        let m = AppModel(); var s = seam(calls: calls); s.find = { who }; m.seam = s
        await m.detectAccount()
        XCTAssertEqual(m.driveCard, DriveCard(email: "mail@beebeeb.io", initial: "M", faceID: true, app: "Mail", userId: "u2", holder: who))
        await m.continueAccount()
        XCTAssertEqual(calls.isOn, ["u2"])
        XCTAssertEqual(calls.asked, 1)
        XCTAssertEqual(calls.unwrapped, 0)
        XCTAssertEqual(calls.host?.0, AppModel.apiBase)
        XCTAssertEqual(calls.host?.1, "kit-token")
        XCTAssertEqual(calls.host?.2, "u2")
        XCTAssertEqual(calls.host?.3, Data([9]))
        XCTAssertEqual(calls.host?.4, Data([4, 5, 6]))
        XCTAssertEqual(calls.persisted, "mail@beebeeb.io")
        XCTAssertEqual(m.stage, .unlocked)
    }

    func testAnAppThatIsGoneLosesItsCardAndAnOlderOneKeepsIt() async throws {
        let who = try holder()
        let ends: [(ContinueDoorError, [String])] = [(.gone, ["u2"]), (.older, [])]
        for (error, removed) in ends {
            let calls = CallLog()
            let m = AppModel(); var s = seam(calls: calls); s.find = { who }; s.open = { _, _ in throw error }; m.seam = s
            await m.detectAccount()
            await m.continueAccount()
            XCTAssertEqual(calls.removed, removed)
            XCTAssertEqual(m.driveCard == nil, !removed.isEmpty)
            XCTAssertNil(calls.host)
        }
    }

    func testADriveThatChangedAccountSignsNobodyIn() async {
        let calls = CallLog()
        let m = AppModel(); m.seam = seam(calls: calls)
        await m.detectAccount()
        m.seam.detect = { _ in DriveAccount(token: "other", apiBase: self.acct.apiBase, userId: "u9") }
        await m.continueAccount()
        XCTAssertNil(m.driveCard)
        XCTAssertEqual(m.continueState, .idle)
        XCTAssertEqual(calls.unwrapped, 0)
        XCTAssertNil(calls.host)
        XCTAssertNotEqual(m.stage, .unlocked)
    }

    /// The address that is stored is the one the person pressed on.
    func testACardThatChangesDuringTheQuestionChangesNothing() async {
        let calls = CallLog()
        let m = AppModel(); var s = seam(calls: calls)
        s.unwrap = { [unowned m] _ in
            await MainActor.run {
                m.driveCard = DriveCard(email: "eva@beebeeb.io", initial: "E", faceID: true, app: "Drive", userId: "u9", holder: nil)
            }
            return .key([1, 2, 3])
        }
        m.seam = s
        await m.detectAccount()
        await m.continueAccount()
        XCTAssertEqual(calls.persisted, "noor@beebeeb.io")
        XCTAssertEqual(calls.host?.2, "u1")
        XCTAssertEqual(m.email, "noor@beebeeb.io")
    }

    /// The app becomes active again right after the face question: that look changes nothing.
    func testNoSecondLookWhileATryRuns() async {
        let calls = CallLog()
        let m = AppModel(); m.seam = seam(calls: calls)
        await m.detectAccount()
        for state in [ContinueState.prompting, .working] {
            m.continueState = state
            m.seam.detect = { _ in nil }
            await m.detectAccount()
            XCTAssertNotNil(m.driveCard)
        }
    }

    func testTheAddressOfAnOlderDriveGetsTheApiRoot() {
        for (from, to) in [("https://api.beebeeb.io", "https://api.beebeeb.io/api"), ("https://api.beebeeb.io/", "https://api.beebeeb.io/api"),
                           ("http://localhost:3001/api", "http://localhost:3001/api")] {
            XCTAssertEqual(DriveKeychain.apiRoot(URL(string: from)!).absoluteString, to)
        }
    }

    /// An ended session, another account and a wipe each take away what Pass left for the other apps.
    func testLeavingTakesTheCardAway() throws {
        try simulatorOnly()
        let store = KeyStore(), calls = CallLog(), before = KeyStore.accountGone
        store.wipe()
        KeyStore.accountGone = { calls.gone += 1 }
        defer { KeyStore.accountGone = nil; store.wipe(); KeyStore.accountGone = before }
        store.save(sealed: Data([1]), session: Data([2]), email: "noor@beebeeb.io")
        store.save(sealed: Data([1]), session: Data([3]), email: "noor@beebeeb.io")
        XCTAssertEqual(calls.gone, 0, "the same account again")
        store.markSessionEnded()
        XCTAssertEqual(calls.gone, 1)
        store.save(sealed: Data([1]), session: Data([4]), email: "eva@beebeeb.io")
        XCTAssertEqual(calls.gone, 2)
        store.wipe()
        XCTAssertEqual(calls.gone, 3)
    }

    /// The keychain of a real iPhone holds the real accounts.
    private func simulatorOnly() throws {
        #if !targetEnvironment(simulator)
        throw XCTSkip("simulator only: writes and deletes keychain items")
        #endif
    }

    /// Mail on this iPhone: the card as the kit stores it, read back through the kit (nobody else can make a `ContinueAccount`).
    private func holder() throws -> ContinueAccount {
        try simulatorOnly()
        let item: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: "io.beebeeb.account.offer",
                                     kSecAttrAccount: "io.beebeeb.test.mail", kSecAttrAccessGroup: DriveKeychain.group]
        let card: [String: Any] = ["app": "io.beebeeb.test.mail", "name": "Mail", "origin": "https://api.beebeeb.io:443", "userId": "u2",
                                   "email": "mail@beebeeb.io", "stamp": UUID().uuidString, "at": 0]
        SecItemDelete(item as CFDictionary)
        addTeardownBlock { SecItemDelete(item as CFDictionary) }
        var new = item
        new[kSecValueData] = try JSONSerialization.data(withJSONObject: card)
        new[kSecAttrAccessible] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        XCTAssertEqual(SecItemAdd(new as CFDictionary, nil), errSecSuccess)
        return try XCTUnwrap(ContinueDoor.others(apiOrigin: "https://api.beebeeb.io/api", userId: "u2").first?.who)
    }

    /// Drive's token goes to the host side only; Pass's app fetch (the one `signOut` revokes with) is not used for it.
    func testHostSideNeverUsesAppFetch() async {
        let m = AppModel()
        var s = seam()
        let appFetch = m.appFetch
        s.continueCall = { _, base, _, o, _ in
            XCTAssertEqual(o.token, "drive-token")
            XCTAssertNotNil(URL(string: base))
            return .signedIn
        }
        m.seam = s
        await m.detectAccount()
        await m.continueAccount()
        // the app fetch never saw a token, so revoke() has nothing of Drive's to send
        XCTAssertTrue(appFetch === m.appFetch)
    }
}

final class CallLog: @unchecked Sendable {
    var unwrapped = 0
    var asked = 0
    var isOn: [String] = []
    var removed: [String] = []
    var gone = 0
    /// base, token, account, seal, key or secret
    var host: (String, String, String, Data?, Data)?
    var persisted: String?
    var opened = false
    var revoked = 0
}
