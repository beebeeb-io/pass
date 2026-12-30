import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 117: the first-run "Create a Beebeeb account" makes a vault with the one password, then the account on
/// its key. A failure before the account exists erases only that vault; once the account exists nothing is erased.
final class FreshSignUpTests: XCTestCase {
    func testOnlyAVaultThisSignUpMadeAndNoAccountHoldsIsDropped() {
        XCTAssertTrue(UpgradeModel.shouldDropFreshVault(fresh: true, localMade: true, signedIn: false))
        XCTAssertFalse(UpgradeModel.shouldDropFreshVault(fresh: true, localMade: true, signedIn: true), "the account holds it")
        XCTAssertFalse(UpgradeModel.shouldDropFreshVault(fresh: true, localMade: false, signedIn: false), "not made here")
        XCTAssertFalse(UpgradeModel.shouldDropFreshVault(fresh: false, localMade: true, signedIn: false), "Turn on sync: an offline vault")
    }

    func testAfterAFailedCreate() {
        // No plan yet: the account exists, the words and the Face ID offer come before the paywall.
        XCTAssertEqual(UpgradeModel.freshAfterFailure(needsPlan: true, signedIn: true, wrongCode: false, faceDone: false), .words)
        XCTAssertEqual(UpgradeModel.freshAfterFailure(needsPlan: true, signedIn: true, wrongCode: false, faceDone: true), .failed)
        XCTAssertEqual(UpgradeModel.freshAfterFailure(needsPlan: false, signedIn: true, wrongCode: false, faceDone: false), .failed)
        // No account: back to the code, or to the password with the error.
        XCTAssertEqual(UpgradeModel.freshAfterFailure(needsPlan: false, signedIn: false, wrongCode: true, faceDone: false), .createVerify)
        XCTAssertEqual(UpgradeModel.freshAfterFailure(needsPlan: false, signedIn: false, wrongCode: false, faceDone: false), .createPassword)
    }

    /// A refusal came before the account; a lost answer or a fault says nothing, so a sign-in is asked first.
    func testOnlyARefusalMeansThatNoAccountWasMade() {
        let refusals = PassAuthBackend.signUpRefusals.union(["invalid_code", "password_breached", "weak_password", "breach_check_failed", "rate_limited"])
        for code in refusals { XCTAssertFalse(UpgradeModel.accountMayExist(after: code), code) }
        for code in ["network", "failed"] { XCTAssertTrue(UpgradeModel.accountMayExist(after: code), code) }
    }

    /// The package's screens get a fixed code, never core's or the server's text (it can carry an address or a word).
    func testThePackageSeesOnlyFixedCodes() {
        XCTAssertEqual(PassAuthBackend.kitError(PassFfiError.MasterKeyMismatch).code, "wrong_words")
        XCTAssertEqual(PassAuthBackend.code(raw: "invalid recovery phrase"), "wrong_words")
        XCTAssertEqual(PassAuthBackend.code(raw: "email code invalid or expired"), "invalid_code")
        XCTAssertEqual(PassAuthBackend.code(raw: "wrong_password"), "wrong_password")
        XCTAssertEqual(PassAuthBackend.code(raw: "rate_limited"), "rate_limited")
        XCTAssertEqual(PassAuthBackend.code(raw: "auth: partial_token_expired"), "partial_token_expired")
        XCTAssertEqual(PassAuthBackend.code(raw: "auth: region_unavailable"), "region_unavailable")
        XCTAssertEqual(PassAuthBackend.code(raw: "http 500: {\"detail\":\"anna@northwind.studio\"}"), "failed")
    }
}
