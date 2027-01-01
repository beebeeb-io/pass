import CryptoKit
import XCTest
@testable import Beebeeb_Pass

final class ReviewFixesAuthTests: XCTestCase {
    /// The Pass-made password is never stored: that account entry opens with the device secret (Face ID or passcode).
    func testGeneratedPasswordSealsLinked() {
        XCTAssertEqual(AppModel.sealPlan(faceOn: true, generated: true), .linked)
        XCTAssertEqual(AppModel.sealPlan(faceOn: false, generated: true), .linked)
    }

    /// A typed password keeps the offline vault's Face ID: without it the first lock leaves only the password.
    func testTypedPasswordCarriesFaceId() {
        XCTAssertEqual(AppModel.sealPlan(faceOn: true, generated: false), .passwordAndFaceId)
        XCTAssertEqual(AppModel.sealPlan(faceOn: false, generated: false), .password)
    }

    func testPassNotEnabledSaysPlanNoPriceNoLink() {
        let m = UpgradeModel.calm(code: "pass_not_enabled")
        XCTAssertEqual(m, AppModel.syncNeedsPlanCopy)
        XCTAssertTrue(m?.contains("Sync comes with a Beebeeb plan") == true)
        let low = (m ?? "").lowercased()
        XCTAssertFalse(low.contains("http") || low.contains("€") || low.contains("buy"))
        XCTAssertEqual(AppModel.message(PassFfiError.Failed(message: "http 403: pass_not_enabled")), AppModel.syncNeedsPlanCopy)
    }

    func testKeyBindingMissingAsksForPasswordSignIn() {
        let m = AppModel.message(PassFfiError.Failed(message: "key_binding_missing"))
        XCTAssertTrue(m.contains("Sign in with your password once"))
    }

    func testApproveLookupErrorsAreHonest() {
        let forbidden = ApproveModel.findError(PassFfiError.Failed(message: "http 403: forbidden"))
        XCTAssertNotEqual(forbidden, ApproveModel.noMatchCopy)
        XCTAssertTrue(forbidden.contains("password once"))
        XCTAssertEqual(ApproveModel.findError(PassFfiError.Failed(message: "http 404: not_found")), ApproveModel.noMatchCopy)
        XCTAssertFalse(ApproveModel.approveError("confirmation_failed").contains("confirmation_failed"))
    }

    func testTheProtectedEntryIsExplained() {
        XCTAssertEqual(AppModel.message(PassFfiError.Failed(message: "key_entry_protected")),
                       "The entry with your 12 words can't be shared, moved or deleted, and neither can the vault it is in.")
    }

    func testRawWordsNeverReachTheScreen() {
        func said(_ raw: String) -> String { AppModel.message(PassFfiError.Failed(message: raw)) }
        XCTAssertEqual(said("auth: invalid master key"), "That didn't open your vault. Check what you typed and try again.")
        XCTAssertEqual(said("locked"), "Pass is locked. Unlock it and try again.")
        XCTAssertEqual(said("auth: something_new"), "Something went wrong. Nothing was changed. Try again in a moment.")
    }

    // MARK: the lock screen of a signed-in iPhone

    /// The app after a relaunch on an account whose password was `old password 1234` at the sign-in. Simulator only: it writes
    /// and wipes the Pass keychain items.
    @MainActor private func lockedAccount(_ server: FakePassServer) throws -> AppModel {
        #if !targetEnvironment(simulator)
        throw XCTSkip("simulator only: this test writes and wipes the Pass keychain items")
        #endif
        let store = KeyStore()
        store.wipe()
        let enabled = PasskeyIdentities.isEnabled
        PasskeyIdentities.isEnabled = { false }
        addTeardownBlock { PasskeyIdentities.isEnabled = enabled; KeyStore().wipe() }
        let master = Data((0..<32).map { _ in UInt8.random(in: 0...255) })
        let signedIn = try PassSession.withMasterKey(fetch: server, masterKey: master)
        // The session seal, as in SessionOfflineTests.
        let key = HKDF<SHA256>.deriveKey(inputKeyMaterial: SymmetricKey(data: master), salt: Data(),
                                         info: Data("beebeeb/pass/web-session/v1".utf8), outputByteCount: 32)
        let session = try AES.GCM.seal(Data("token-1".utf8), using: key, authenticating: Data(store.deviceId.utf8)).combined!
        store.save(sealed: try signedIn.sealMasterKey(password: "old password 1234"), session: session, email: "anna@beebeeb.io")
        let m = AppModel()
        m.session = PassSession.signedOut(fetch: server)
        m.unlockFetch = server
        m.seam.detect = { _ in nil }
        return m
    }

    @MainActor func testAWrongPasswordOnTheLockScreenAsksTheServerAndSaysSo() async throws {
        let server = FakePassServer()
        let m = try lockedAccount(server)
        await m.unlock(password: "new password 1234")
        XCTAssertEqual(m.stage, .locked)
        // FakePassServer has no sign-in routes: the server says 404 on the first leg, which core reads as refused credentials.
        XCTAssertEqual(m.error, "That password isn't right. Try again.")
        XCTAssertTrue(server.log.contains("POST /v1/opaque/login-start"), "the new password is checked with the server")
        XCTAssertTrue(KeyStore().hasAccount, "nothing leaves this iPhone")
    }

    @MainActor func testANewPasswordWithNoLineSaysItCouldNotCheck() async throws {
        let server = FakePassServer()
        let m = try lockedAccount(server)
        server.mode = .offline
        await m.unlock(password: "new password 1234")
        XCTAssertEqual(m.stage, .locked)
        XCTAssertEqual(m.error, AppModel.unlockUncheckedCopy)
        XCTAssertEqual(m.error, "That password doesn't open Pass on this iPhone, and Beebeeb can't be reached to check it.")
        XCTAssertTrue(KeyStore().hasAccount, "nothing leaves this iPhone")
    }

    @MainActor func testSignedOutFromAnotherDeviceLeadsToTheSignInThatSaysSo() async throws {
        let server = FakePassServer()
        let m = try lockedAccount(server)
        server.mode = .refused(#"{"error":"device_revoked"}"#)
        await m.unlock(password: "old password 1234")
        XCTAssertEqual(m.stage, .signedOut)
        XCTAssertTrue(m.showSignIn)
        XCTAssertEqual(m.error, "You were signed out")
        XCTAssertFalse(KeyStore().hasAccount)
    }

    @MainActor func testBackDuringASignInEndsIt() async throws {
        let server = FakePassServer()
        let m = try lockedAccount(server)
        m.session = try PassSession.withMasterKey(fetch: server, masterKey: Data(repeating: 7, count: 32))
        m.leaveSignIn()
        XCTAssertEqual(m.stage, .locked)
        for _ in 0..<40 where !server.log.contains("POST /v1/auth/logout") { try await Task.sleep(for: .milliseconds(50)) }
        XCTAssertTrue(server.log.contains("POST /v1/auth/logout"))
        XCTAssertTrue(KeyStore().hasAccount, "Back keeps the account on this iPhone")
    }
}
