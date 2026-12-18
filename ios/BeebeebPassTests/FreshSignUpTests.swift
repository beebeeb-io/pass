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
}
