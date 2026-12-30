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

/// Frames include the status bar and home indicator; the host window has no safe area, so add the iPhone 16 Pro one.
@MainActor
private func snapPhone<V: View>(_ v: V, name: String) {
    snap(v.safeAreaPadding(.top, 59).safeAreaPadding(.bottom, 34), name: name)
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
        snapPhone(signIn(), name: "signin")
        snapPhone(signIn(continueAs: anna), name: "signin-continue-as")
        snapPhone(ContinueAsFaceIDView(who: anna, stage: .prompt, standIn: true), name: "continue-as-prompt")
        snapPhone(ContinueAsFaceIDView(who: anna, stage: .failed, standIn: true), name: "continue-as-failed")
        snapPhone(ContinueAsFaceIDView(who: anna, stage: .cancelled, standIn: true), name: "continue-as-cancelled")
        snapPhone(signIn(true, continueAs: anna), name: "signin-working")
        snapPhone(signIn(false, .mismatch, continueAs: anna), name: "signin-wrong-password")
        snapPhone(signIn(false, .offline, continueAs: anna), name: "signin-offline")
        snapPhone(signIn(false, .rateLimited, continueAs: anna), name: "signin-rate-limited")
        snapPhone(signIn(false, .locked, continueAs: anna), name: "signin-locked")
        snapPhone(signIn(false, .deleted), name: "signin-deleted")
    }

    func testSecondFactor() {
        func v(_ code: String, backup: Bool = false, issue: AuthIssue? = nil) -> SecondFactorView {
            SecondFactorView(backend: backend, onDone: {}, onBack: {}, code: code, backup: backup, issue: issue, autoFocus: false)
        }
        snapPhone(v("4820"), name: "second-factor")
        snapPhone(v("482016", issue: .mismatch), name: "second-factor-wrong")
        snapPhone(v("", backup: true), name: "second-factor-backup")
    }

    func testRecoverWords() {
        let some = ["harbor", "maple", "quiet", "lantern", "orbit", "", "", "", "", "", "", ""]
        let all = ["harbor", "maple", "quite", "lantern", "orbit", "copper", "meadow", "ribbon", "atlas", "velvet", "thunder", "pebble"]
        func v(_ stage: RecoverWordsView.Stage, _ words: [String] = Array(repeating: "", count: 12), _ issue: AuthIssue? = nil) -> RecoverWordsView {
            RecoverWordsView(backend: backend, onDone: {}, email: "anna@northwind.studio", onBack: {}, onOtherDevice: {}, stage: stage, words: words, issue: issue)
        }
        snapPhone(v(.options), name: "recover-options")
        snapPhone(v(.words, some), name: "recover-words")
        snapPhone(v(.words, all, .wrongWords(3)), name: "recover-wrong-words")
        func p(_ stage: RecoverWordsView.Stage, _ trouble: PasswordTrouble? = nil) -> RecoverWordsView {
            RecoverWordsView(backend: backend, onDone: {}, email: "", onBack: {}, onOtherDevice: nil, stage: stage, words: some, issue: nil,
                             trouble: trouble, password: stage == .password ? "Correcthorse1!" : "")
        }
        snapPhone(p(.password), name: "recover-new-password")
        snapPhone(p(.password, .offline), name: "recover-password-offline")
        snapPhone(p(.password, .breached), name: "recover-password-breached")
        snapPhone(p(.password, .unsure), name: "recover-password-unsure")
        snapPhone(p(.done), name: "recover-updated")
        snapPhone(p(.changed), name: "recover-updated-sign-in")
    }

    func testIssueMapping() {
        XCTAssertEqual(AuthIssue(AccountKitError(code: "rate_limited")), .rateLimited)
        XCTAssertEqual(AuthIssue(AccountKitError(code: "network")), .offline)
        XCTAssertEqual(AuthIssue(AccountKitError(code: "account_locked")), .locked)
        XCTAssertEqual(AuthIssue(AccountKitError(code: "wrong_words")), .wrongWords(nil))
        XCTAssertEqual(AuthIssue(AccountKitError(code: "partial_token_expired")), .expired)
    }
}
