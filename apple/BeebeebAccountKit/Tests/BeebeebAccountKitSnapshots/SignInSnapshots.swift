import SwiftUI
import XCTest
@testable import BeebeebAccountKit

/// A backend that answers every call with `result`; nothing is stored.
struct FakeAuth: AuthBackend {
    var failure: AccountKitError?
    var codeLength: Int { 6 }
    var minLength: Int { 10 }
    func signIn(email: String, password: String) async throws -> SignInStep { if let failure { throw failure }; return .done }
    func verifySecondFactor(code: String) async throws { if let failure { throw failure } }
    func signUpStart(email: String) async throws {}
    func verifyEmail(code: String) async throws {}
    func resendCode() async throws {}
    func acceptTerms() async throws {}
    func setPassword(_ password: String) async throws {}
    func recoverStart(email: String, words: [String]) async throws { if let failure { throw failure } }
    func recoverFinish(newPassword: String) async throws { if let failure { throw failure } }
}

@MainActor
final class SignInSnapshots: XCTestCase {
    private let backend = FakeAuth()
    private let anna = SignInView.ContinueAs(name: "Anna Visser", email: "anna@northwind.studio", signedInTo: "Drive")
    private func signIn(_ working: Bool = false, _ issue: AuthIssue? = nil, password: String = "correcthorse1", continueAs: SignInView.ContinueAs? = nil) -> SignInView {
        SignInView(backend: backend, onDone: {}, onTrouble: {}, appName: "Pass", onOtherDevice: {}, onCreateAccount: {}, onSecondFactor: nil,
                   preview: .init(email: "anna@northwind.studio", password: password, working: working, issue: issue, continueAs: continueAs, passkey: true))
    }

    func testSignInStates() {
        snap(signIn(), name: "signin")
        snap(signIn(continueAs: anna), name: "signin-continue-as")
        snap(ContinueAsFaceIDView(who: anna, stage: .prompt, standIn: true), name: "continue-as-prompt")
        snap(ContinueAsFaceIDView(who: anna, stage: .failed, standIn: true), name: "continue-as-failed")
        snap(ContinueAsFaceIDView(who: anna, stage: .cancelled, standIn: true), name: "continue-as-cancelled")
        snap(signIn(true), name: "signin-working")
        snap(signIn(false, .mismatch), name: "signin-wrong-password")
        snap(signIn(false, .offline), name: "signin-offline")
        snap(signIn(false, .rateLimited), name: "signin-rate-limited")
        snap(signIn(false, .locked), name: "signin-locked")
        snap(signIn(false, .deleted), name: "signin-deleted")
    }

    func testSecondFactor() {
        func v(_ code: String, backup: Bool = false, issue: AuthIssue? = nil) -> SecondFactorView {
            SecondFactorView(backend: backend, onDone: {}, onBack: {}, code: code, backup: backup, issue: issue, autoFocus: false)
        }
        snap(v("4820"), name: "second-factor")
        snap(v("482016", issue: .mismatch), name: "second-factor-wrong")
        snap(v("", backup: true), name: "second-factor-backup")
    }

    func testRecoverWords() {
        let some = ["harbor", "maple", "quiet", "lantern", "orbit", "", "", "", "", "", "", ""]
        let all = ["harbor", "maple", "quite", "lantern", "orbit", "copper", "meadow", "ribbon", "atlas", "velvet", "thunder", "pebble"]
        func v(_ stage: RecoverWordsView.Stage, _ words: [String] = Array(repeating: "", count: 12), _ issue: AuthIssue? = nil) -> RecoverWordsView {
            RecoverWordsView(backend: backend, onDone: {}, email: "anna@northwind.studio", onBack: {}, onOtherDevice: {}, stage: stage, words: words, issue: issue)
        }
        snap(v(.options), name: "recover-options")
        snap(v(.words, some), name: "recover-words")
        snap(v(.words, all, .wrongWords(3)), name: "recover-wrong-words")
        snap(v(.password), name: "recover-new-password")
    }

    func testIssueMapping() {
        XCTAssertEqual(AuthIssue(AccountKitError(code: "rate_limited")), .rateLimited)
        XCTAssertEqual(AuthIssue(AccountKitError(code: "network")), .offline)
        XCTAssertEqual(AuthIssue(AccountKitError(code: "account_locked")), .locked)
        XCTAssertEqual(AuthIssue(AccountKitError(code: "wrong_words")), .wrongWords(nil))
    }
}
