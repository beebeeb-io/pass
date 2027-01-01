import Foundation
import BeebeebAccountKit

/// Kept for `AppModel.signUpStep`; the old in-app sign-up (phrase, confirm, device name) is gone.
enum SignUpStep: Int { case email = 1, verify, terms, password, phrase, device, creating, done }

extension AppModel {
    /// "Create a Beebeeb account" (Guus 12-18): the account is made at the password step of the sign-up screens
    /// (`UpgradeModel.startFresh`), with that one password. "Use offline (no account)" is the only path to a vault alone.
    func startSignUp() { error = nil; showSignIn = false; stage = .signUp }

    func cancelSignUp() { error = nil; localWords = []; stage = .signedOut }

    /// The fresh sign-up made the vault the account is created on: the session is it, its words wait for the words step.
    func adoptFreshVault(_ s: PassSession, words: String) {
        session = s; localUnlocked = true; upgradeResume = false
        localWords = words.split(separator: " ").map(String.init)
        biometryAvailable = KeyStore.biometryAvailable
    }

    /// The fresh sign-up failed before any account existed: the vault it made (nothing in it but its key entry) is erased,
    /// so the next try makes a new one with the password then typed. `error` is kept for the step that shows it.
    func dropFreshVault() async {
        let s = session
        TrashSweep.shared.stop(); TrashWatchFile.forget([.offline])
        s.lock()
        _ = try? await Task.detached { try localEraseFromDevice(storage: GroupStorage.shared) }.value
        session = PassSession.signedOut(fetch: fetch)
        localUnlocked = false; localWords = []
    }

    // MARK: the package's sign-in screens (PassAuthBackend)

    /// `signIn` for the package's screen: a failure throws (the screen shows it) instead of setting `error`.
    func kitSignIn(email: String, password: String) async throws -> BeebeebAccountKit.SignInStep {
        let s = session
        let r = try await kitRun { try s.signIn(email: email, password: password) }
        guard session === s else { return .done }   // went back meanwhile
        self.email = email; self.password = password
        if r == .secondFactor { stage = .secondFactor; return .secondFactor }
        await enterRecovery()
        return .done
    }

    func kitVerifySecondFactor(_ code: String) async throws {
        let s = session, unlock = unlockSignIn
        try await kitRun { try s.verifySecondFactor(code: code) }
        guard session === s else { return }   // went back meanwhile
        if let pw = unlock {
            // The code of a sign-in begun on the lock screen: the sign-in finishes as there, not into a new vault.
            guard stage == .secondFactor, unlockSignIn == pw else { dropRunningSignIn(); return }
            await finishUnlockSignIn(pw: pw, kept: email)
            return
        }
        if wantsLink { wantsLink = false; stage = .signedOut; await beginLink(); return }
        await enterRecovery()
    }

    /// Trouble signing in (PI-K53/K50): the words are proved with `recoverStart`; nothing changes until `kitRecoverFinish`.
    func kitRecoverStart(email em: String, phrase: String) async throws {
        let f = fetch
        try await kitRun { try recoverStart(fetch: f, email: em, phrase: phrase) }
        email = em
        typedWords = phrase.lowercased().split(whereSeparator: \.isWhitespace).joined(separator: " ")   // for the entry Beebeeb Pass, once a vault is open
    }

    /// `run` that throws the package's error instead of setting `error` (the screen owns the message).
    @discardableResult
    func kitRun<T>(_ work: @escaping @Sendable () throws -> T) async throws -> T {
        let s = session
        busy = true; error = nil
        defer { if session === s { busy = false } }
        do { return try await Task.detached(priority: .userInitiated, operation: work).value }
        catch { throw PassAuthBackend.kitError(error) }
    }
}
