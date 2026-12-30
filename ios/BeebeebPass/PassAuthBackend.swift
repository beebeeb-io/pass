import Foundation
import BeebeebAccountKit

/// The package's account screens (`SignInView`, `SecondFactorView`, `RecoverWordsView`, `SignUpFlowView`) over Pass's
/// uniffi calls. Sign-in, second factor and recovery run on the `AppModel` (its stage change moves the app on); the sign-up
/// steps run on the Turn on sync sheet's `UpgradeModel` (the account is made on this iPhone's key, so the master-key adopt,
/// Face ID and the upload stay Pass's). Every failure reaches the screen as an `AccountKitError` whose code is one of the
/// fixed names below, never core's or the server's text; nothing typed is kept here or logged.
/// `BeebeebAccountKit.SignInStep` is spelled out: Pass has a view of that name (the Turn on sync sheet's sign-in step).
final class PassAuthBackend: AuthBackend, @unchecked Sendable {
    private weak var app: AppModel?
    private weak var upgrade: UpgradeModel?
    private let lock = NSLock()
    private var code: Int
    private var min: Int

    /// Sign in, the two-step code (6 digits) and Trouble signing in.
    @MainActor init(app: AppModel) {
        self.app = app; code = 6; min = app.minPassword
    }

    /// The create-account steps: the email code's length and the password minimum come from the sign-up.
    @MainActor init(upgrade m: UpgradeModel) {
        upgrade = m; code = m.codeLength; min = m.minPassword
    }

    var codeLength: Int { lock.withLock { code } }
    var minLength: Int { lock.withLock { min } }

    private func needApp() throws -> AppModel {
        guard let app else { throw AccountKitError(code: "unavailable") }
        return app
    }

    private func needUpgrade() throws -> UpgradeModel {
        guard let upgrade else { throw AccountKitError(code: "unavailable") }
        return upgrade
    }

    // MARK: sign in

    func signIn(email: String, password: String) async throws -> BeebeebAccountKit.SignInStep {
        try await needApp().kitSignIn(email: email, password: password)
    }

    /// The sign-in's code has its own stage; without it the code belongs to the recovery on the sign-in screen.
    func verifySecondFactor(code: String) async throws {
        let app = try needApp()
        if await app.stage == .secondFactor { try await app.kitVerifySecondFactor(code) } else { try await app.kitRecoverCode(code) }
    }

    // MARK: Trouble signing in

    func recoverStart(email: String, words: [String]) async throws {
        let phrase = words.map { $0.trimmingCharacters(in: .whitespaces).lowercased() }.joined(separator: " ")
        try await needApp().kitRecoverStart(email: email, phrase: phrase)
    }

    func recoverFinish(newPassword: String) async throws {
        try await needApp().kitRecoverFinish(newPassword)
    }

    func recoverOpen() async { await app?.kitRecoverOpen() }

    func recoverCancel() async { await app?.kitRecoverCancel() }

    // MARK: create an account

    func signUpStart(email: String) async throws {
        let (c, m) = try await needUpgrade().kitSendCode(email)
        lock.withLock { code = c; min = m }
    }

    func verifyEmail(code: String) async throws {
        try await needUpgrade().kitCodeEntered(code)
    }

    func resendCode() async throws {
        try await needUpgrade().kitResend()
    }

    func acceptTerms() async throws {
        try await needUpgrade().kitTermsAccepted()
    }

    func setPassword(_ password: String) async throws {
        try await needUpgrade().kitSetPassword(password)
    }

    // MARK: errors

    /// Why the server makes no account; trying again does not change it. `SignUpFlowView.message` has the sentences.
    nonisolated static let signUpRefusals: Set<String> = ["region_unavailable", "disposable_email", "account_exists", "signup_web_only", "invalid_email"]

    /// Core's error, or the fetch's, as a fixed code the package's screens read (`AuthIssue`, `SignUpFlowView.message`).
    nonisolated static func kitError(_ e: Error) -> AccountKitError {
        if let k = e as? AccountKitError { return k }
        switch e {
        case PassFfiError.MasterKeyMismatch: return AccountKitError(code: "wrong_words")
        case PassFfiError.Conflict: return AccountKitError(code: "conflict")
        case PassFfiError.Failed(let m): return AccountKitError(code: code(raw: m))
        case FetchError.Network: return AccountKitError(code: "network")
        default: return AccountKitError(code: code(raw: "\(e)"))
        }
    }

    nonisolated static func code(raw: String) -> String {
        let r = raw.lowercased()
        let core = r.hasPrefix("auth: ") ? String(r.dropFirst(6)) : r
        switch core {
        case "password_changed", "recovery_unsure", "second_factor_required", "password_breached", "partial_token_expired": return core
        case _ where signUpRefusals.contains(core): return core
        case "password_too_short": return "weak_password"
        case "breach_check_blocked", "breach_check_missing": return "breach_check_failed"
        case "phrase_not_accepted", "invalid_phrase": return "wrong_words"
        case _ where core.hasPrefix("wrong_words:"): return core   // the position of the word that is not on the list
        default: break
        }
        if AppModel.isWrongWords(PassFfiError.Failed(message: raw)) { return "wrong_words" }
        if r.contains("rate_limited") || r.contains("too many") || r.contains("429") { return "rate_limited" }
        if r.contains("network") || r.contains("offline") || r.contains("internet") || r.contains("connect") { return "network" }
        if r.contains("code") && (r.contains("invalid") || r.contains("expired") || r.contains("wrong")) { return "invalid_code" }
        if r.contains("wrong_password") || (r.contains("invalid") && r.contains("credential")) || r.contains("unauthorized") || r.contains("401") {
            return "wrong_password"
        }
        if r.contains("deleted") { return "account_deleted" }
        if r.contains("locked") { return "account_locked" }
        if r.contains("weak") || r.contains("too short") { return "weak_password" }
        if r.contains("pass_not_enabled") { return "pass_not_enabled" }
        return "failed"
    }
}

// MARK: forgot password with the 12 words (PI-K55..K57, A50)

extension AppModel {
    /// Sets the new password. Signed in: kept on this iPhone at once, while the screen still says "Password updated". A two-step
    /// account throws `second_factor_required`; the password waits for the code, as at sign-in.
    func kitRecoverFinish(_ pw: String) async throws {
        do { try await keepRecovered(pw) { try recoverFinish(newPassword: pw) } }
        catch let e as AccountKitError where e.code == "second_factor_required" { password = pw; throw e }
    }

    func kitRecoverCode(_ code: String) async throws {
        try await keepRecovered(password) { try recoverSecondFactor(code: code) }
    }

    private func keepRecovered(_ pw: String, _ recovered: @escaping @Sendable () throws -> PassSession) async throws {
        let device = store.deviceId
        let (s, sealed, sealedSession, same) = try await kitRun { () -> (PassSession, Data, Data, Bool) in
            let s = try recovered()
            // The password is changed by now: a failure here must not read as "not changed".
            do {
                let sealed = try s.sealMasterKey(password: pw)
                let sealedSession = try s.sealSession(deviceId: device)
                let same = AppModel.opensKeptRows(s)
                return (s, sealed, sealedSession, same)
            }
            catch { throw AccountKitError(code: "password_changed") }
        }
        session = s
        store.save(sealed: sealed, session: sealedSession, email: email, keyProved: same)
        copyPassword = (s, pw)
        password = ""
    }

    /// "Continue to Pass": the Face ID offer, as after a sign-in.
    func kitRecoverOpen() {
        showSignIn = false
        biometryAvailable = KeyStore.biometryAvailable
        stage = .faceIdOffer
    }

    func kitRecoverCancel() async {
        password = ""; typedWords = nil
        await Task.detached { recoverCancel() }.value
    }
}
