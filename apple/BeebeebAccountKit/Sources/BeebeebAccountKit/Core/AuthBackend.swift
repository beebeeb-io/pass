import Foundation

public enum SignInStep: Equatable, Sendable { case done, secondFactor }

/// What the sign-in, sign-up and recovery screens need from core. Errors are `AccountKitError`.
public protocol AuthBackend: Sendable {
    func signIn(email: String, password: String) async throws -> SignInStep
    func verifySecondFactor(code: String) async throws
    func signUpStart(email: String) async throws
    func verifyEmail(code: String) async throws
    func resendCode() async throws
    func acceptTerms() async throws
    var codeLength: Int { get }
    var minLength: Int { get }
    func setPassword(_ password: String) async throws
    func recoverStart(email: String, words: [String]) async throws
    /// Sets the new password. An error means it is not changed, except `second_factor_required` (changed; `verifySecondFactor`
    /// goes on), `password_changed` (changed; sign in with it) and `recovery_unsure` (no answer: call again, same password).
    func recoverFinish(newPassword: String) async throws
    /// The person read "Password updated": opens the app.
    func recoverOpen() async
    /// The person left a recovery after its words were accepted.
    func recoverCancel() async
}

public extension AuthBackend {
    func recoverOpen() async {}
    func recoverCancel() async {}
}
