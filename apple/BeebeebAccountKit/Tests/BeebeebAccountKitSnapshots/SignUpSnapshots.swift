import SwiftUI
import XCTest
@testable import BeebeebAccountKit

private struct SignUpFakeAuth: AuthBackend {
    var codeLength: Int { 6 }
    var minLength: Int { 12 }
    func signIn(email: String, password: String) async throws -> SignInStep { .done }
    func verifySecondFactor(code: String) async throws {}
    func signUpStart(email: String) async throws {}
    func verifyEmail(code: String) async throws {}
    func resendCode() async throws {}
    func acceptTerms() async throws {}
    func setPassword(_ password: String) async throws {}
    func recoverStart(email: String, words: [String]) async throws {}
    func recoverFinish(newPassword: String) async throws {}
}

@MainActor
final class SignUpSnapshots: XCTestCase {
    private func shot(_ name: String, _ s: SignUpFlowView.Start) {
        var s = s; s.autoFocus = false
        snap(SignUpFlowView(backend: SignUpFakeAuth(), onCreated: {}, start: s), name: name)
    }

    func testEmail() { shot("L02", .init(step: .email, email: "anna@northwind.studio")) }
    func testCode() { shot("L03", .init(step: .code, code: "4829", secondsLeft: 42)) }
    func testCodeWrong() { shot("L03b", .init(step: .code, code: "482916", codeError: true, secondsLeft: 42)) }
    func testTerms() { shot("L04", .init(step: .terms, agreed: true, understood: true)) }
    func testPassword() { shot("L05", .init(step: .password, password: "tW9$kQ2m-Zd8Nx!4cRv7")) }
    func testPasswordShort() { shot("L05b", .init(step: .password, ownPassword: true, password: "hunter22xyz", again: "hunter22xyz")) }

    func testStrengthAndMessages() {
        XCTAssertEqual(SignUpFlowView.strength("", min: 12), 0)
        XCTAssertEqual(SignUpFlowView.strength("short", min: 12), 1)
        XCTAssertGreaterThanOrEqual(SignUpFlowView.strength("tW9$kQ2m-Zd8Nx!4cRv7", min: 12), 3)
        XCTAssertEqual(SignUpFlowView.message(AccountKitError(code: "invalid_code")), SignUpFlowView.wrongCode)
        XCTAssertEqual(SignUpFlowView.generate().count, 24)
    }
}
