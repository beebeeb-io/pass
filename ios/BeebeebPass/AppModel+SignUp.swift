import Foundation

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
        s.lock()
        _ = try? await Task.detached { try localEraseFromDevice(storage: GroupStorage.shared) }.value
        session = PassSession.signedOut(fetch: fetch)
        localUnlocked = false; localWords = []
    }
}
