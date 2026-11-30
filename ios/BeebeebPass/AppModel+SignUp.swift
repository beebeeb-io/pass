import Foundation

/// Kept for `AppModel.signUpStep`; the old in-app sign-up (phrase, confirm, device name) is gone.
enum SignUpStep: Int { case email = 1, verify, terms, password, phrase, device, creating, done }

extension AppModel {
    /// "Create an account": an account starts from a vault on this iPhone (its key becomes the account's master key).
    func startSignUp() { error = nil; startLocalSetup() }

    func cancelSignUp() { error = nil; stage = .signedOut }
}
