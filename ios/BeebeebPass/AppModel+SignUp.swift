import Foundation
import LocalAuthentication
import Security
import SwiftUI

enum SignUpStep: Int { case email = 1, verify, terms, password, phrase, device, creating, done }

extension AppModel {
    // MARK: create account (PI-A31..A44)

    func startSignUp() { error = nil; signUp = nil; finished = nil; termsDone = false; signUpStep = .email; stage = .signUp }

    func cancelSignUp() {
        signUp = nil; finished = nil; termsDone = false; recoveryPhrase = []; challenge = []; password = ""; error = nil
        stage = .signedOut
    }

    /// Back past a completed core step (password/phrase): the core flow is forward-only, so start over cleanly.
    func restartSignUp(message: String) {
        guard finished == nil else { return }
        signUp = nil; termsDone = false; recoveryPhrase = []; challenge = []; password = ""
        signUpStep = .email
        error = message
    }

    func signUpEmail(_ email: String) async {
        let f = fetch
        guard let su = await run({ try signUpStart(fetch: f, email: email) }) else { return }
        signUp = su; self.email = email
        codeLength = Int((try? su.codeLength()) ?? 6)
        minPassword = Int((try? su.minLength()) ?? 12)
        resent = false
        signUpStep = .verify
    }

    func signUpVerify(_ code: String) async {
        guard let su = signUp else { return }
        guard await run({ try su.verifyEmail(code: code) }) != nil else { return }
        signUpStep = .terms
    }

    func signUpResend() async {
        guard let su = signUp else { return }
        resent = await run({ try su.resendCode() }) != nil
    }

    func signUpAcceptTerms() {
        if !termsDone {
            do { try signUp?.acceptTerms() } catch { self.error = Self.message(error); return }
            termsDone = true
        }
        error = nil; signUpStep = .password
    }

    func signUpPassword(_ pw: String) async {
        guard let su = signUp else { return }
        let r: String? = await run { try su.setPassword(password: pw); return try su.phrase() }
        guard let phrase = r else { return }
        password = pw
        recoveryPhrase = phrase.split(separator: " ").map(String.init)
        challenge = ((try? su.challengePositions()) ?? []).map(Int.init)
        signUpStep = .phrase
    }

    /// Same rule as offline: the checkbox is the only step; core's confirm is fed the words it made.
    func signUpPhraseSaved() async {
        guard let su = signUp else { return }
        let a = challenge.map { $0 >= 1 && $0 <= recoveryPhrase.count ? recoveryPhrase[$0 - 1] : "" }
        guard await run({ try su.confirmWords(words: a) }) != nil else { return }
        signUpStep = .device
    }

    func signUpFinish(deviceName: String) async {
        guard finished != nil || signUp != nil else { return }
        signUpStep = .creating
        let pw = password, device = store.deviceId
        let su = signUp
        let already = finished
        // finish runs once. If sealing then fails, the finished session is kept and only the seal is retried.
        let box = FinishBox()
        let r: (PassSession, Data, Data)? = await run {
            let s: PassSession
            if let already { s = already } else { s = try su!.finish(deviceName: deviceName); box.session = s }
            return (s, try s.sealMasterKey(password: pw), try s.sealSession(deviceId: device))
        }
        if let kept = box.session { finished = kept }
        guard let (s, sealed, sealedSession) = r else { signUpStep = .device; return }
        session = s
        store.save(sealed: sealed, session: sealedSession, email: email)
        signUp = nil; finished = nil; termsDone = false; recoveryPhrase = []; challenge = []; password = ""
        biometryAvailable = KeyStore.biometryAvailable
        signUpStep = .done
    }

    /// PI-A44 "You're in": on to the Face ID offer.
    func signUpDone() { stage = .faceIdOffer }
}

final class FinishBox: @unchecked Sendable { var session: PassSession? }
