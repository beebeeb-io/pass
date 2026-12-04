import Foundation
import LocalAuthentication
import Security

/// Keychain home of the two sealed blobs, the email, the device id and the Face ID unlock secret.
/// Everything is data-protection keychain, this-device-only. The Face ID secret additionally sits behind
/// SecAccessControl `biometryCurrentSet`: re-enrolling a face invalidates it and the password takes over.
/// The secret is only ever the "password" of a second sealed master-key blob (`sealedBio`); the crypto
/// stays in the crates.
struct KeyStore {
    fileprivate static let service = "io.beebeeb.pass.vault"

    enum BioError: Error { case cancelled, failed, gone }

    /// Outcome of a Face ID prompt, from LAContext's own error code (PI-O51 / PI-O51b).
    /// `cancelled` = the user (or system/app) dismissed the prompt: neutral alert. `failed` = the face did not
    /// match: red alert. `unavailable` = no biometry, not enrolled, locked out, passcode unset: existing copy.
    enum FaceIdOutcome: Equatable { case matched, cancelled, failed, unavailable }

    static func faceIdOutcome(_ code: LAError.Code) -> FaceIdOutcome {
        switch code {
        case .userCancel, .systemCancel, .appCancel: return .cancelled
        case .authenticationFailed: return .failed
        default: return .unavailable
        }
    }

    /// Typed result of `localFaceIdSecretResult`.
    enum LocalFaceIdResult { case secret(Data), cancelled, failed, unavailable }

    /// Evaluates Face ID itself (so cancel and mismatch are told apart), then reads the local secret with the
    /// authenticated context. A changed biometric set or a missing item reads as `unavailable`.
    func localFaceIdSecretResult(reason: String) async -> LocalFaceIdResult {
        let q0 = base(Self.localBioAccount)
        #if DEBUG
        let sw = Self.whyBox
        #endif
        return await Task.detached { () -> LocalFaceIdResult in
            let ctx = LAContext()
            do {
                try await ctx.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason)
            } catch let e as LAError {
                #if DEBUG
                sw.text = "evaluate LAError \(e.code.rawValue)"
                #endif
                switch Self.faceIdOutcome(e.code) {
                case .cancelled: return .cancelled
                case .failed: return .failed
                default: return .unavailable
                }
            } catch {
                #if DEBUG
                sw.text = "evaluate other error"
                #endif
                return .unavailable
            }
            var q = q0
            q[kSecReturnData as String] = true
            q[kSecMatchLimit as String] = kSecMatchLimitOne
            q[kSecUseAuthenticationContext as String] = ctx
            var out: AnyObject?
            let st = SecItemCopyMatching(q as CFDictionary, &out)
            #if DEBUG
            sw.text = "keychain status \(st)"
            #endif
            guard st == errSecSuccess, let d = out as? Data else { return .unavailable }
            return .secret(d)
        }.value
    }

    #if DEBUG
    /// DEBUG only: why the last local Face ID read or open failed (shown on the hand-over screen, driver evidence).
    final class WhyBox: @unchecked Sendable { var text = "" }
    static let whyBox = WhyBox()
    /// DEBUG self-check: each LAError code maps to the right outcome. Returns "5/5" style text.
    static func faceIdSelfCheck() -> String {
        let cases: [(LAError.Code, FaceIdOutcome)] = [
            (.userCancel, .cancelled), (.systemCancel, .cancelled), (.appCancel, .cancelled),
            (.authenticationFailed, .failed), (.biometryLockout, .unavailable)]
        let ok = cases.filter { faceIdOutcome($0.0) == $0.1 }.count
        return "\(ok)/\(cases.count)"
    }
    #endif

    fileprivate func base(_ account: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: Self.service,
         kSecAttrAccount as String: account,
         kSecUseDataProtectionKeychain as String: true]
    }

    fileprivate func read(_ account: String) -> Data? {
        var q = base(account)
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: AnyObject?
        return SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess ? out as? Data : nil
    }

    fileprivate func put(_ account: String, _ data: Data) {
        SecItemDelete(base(account) as CFDictionary)
        var q = base(account)
        q[kSecValueData as String] = data
        q[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        SecItemAdd(q as CFDictionary, nil)
    }

    /// Replaces an item's value in place (`SecItemUpdate` is atomic: a crash leaves the old or the new value, never none).
    /// An item that does not exist is left missing. True when the keychain took the new value.
    @discardableResult
    fileprivate func replace(_ account: String, _ data: Data) -> Bool {
        SecItemUpdate(base(account) as CFDictionary, [kSecValueData as String: data] as CFDictionary) == errSecSuccess
    }

    /// Zeroes random bytes once they are copied out (the stack/array copy; `Data` copies are zeroed by their owner).
    fileprivate static func scrub(_ bytes: inout [UInt8]) {
        bytes.withUnsafeMutableBytes { _ = memset_s($0.baseAddress, $0.count, 0, $0.count) }
    }

    /// Zeroes a secret `Data` in its own buffer (memset_s, not optimised away). Release every other holder of the buffer
    /// first (a query dictionary that took the Data keeps a copy-on-write reference: wiping then wipes a copy and leaves
    /// the original). Owners call it as `defer { KeyStore.wipe(&secret) }`.
    static func wipe(_ d: inout Data) {
        d.withUnsafeMutableBytes { if let p = $0.baseAddress { _ = memset_s(p, $0.count, 0, $0.count) } }
    }

    /// SecItemAdd of a secret behind an access control. The query dictionary lives only inside this call, so it
    /// no longer holds the Data when the caller wipes it afterwards.
    fileprivate static func addSecret(_ query: [String: Any], _ secret: Data, _ ac: SecAccessControl) -> Bool {
        var q = query
        q[kSecValueData as String] = secret
        q[kSecAttrAccessControl as String] = ac
        let ok = SecItemAdd(q as CFDictionary, nil) == errSecSuccess
        q.removeAll()
        return ok
    }

    fileprivate func del(_ account: String) { SecItemDelete(base(account) as CFDictionary) }

    var sealed: Data? { read("sealed") }
    var sealedSession: Data? { read("sealed-session") }
    var sealedBio: Data? { read("sealed-bio") }
    /// The sealed peer pins (core's `peers_blob`, sealed under the master key); survives lock and relaunch, wiped on sign-out.
    var peers: Data? { read("peers") }
    func savePeers(_ d: Data) { put("peers", d) }
    /// Owner side: invite id -> the address it was typed for; kept across lock with the pins.
    var sentTo: [String: String] { read("sent-to").flatMap { try? JSONDecoder().decode([String: String].self, from: $0) } ?? [:] }
    func saveSentTo(_ m: [String: String]) { if let d = try? JSONEncoder().encode(m) { put("sent-to", d) } }
    var email: String? { read("email").flatMap { String(data: $0, encoding: .utf8) } }
    var deviceId: String {
        if let d = read("device-id"), let s = String(data: d, encoding: .utf8) { return s }
        let id = newId()
        put("device-id", Data(id.utf8))
        return id
    }

    func save(sealed: Data, session: Data, email: String) {
        put("sealed", sealed); put("sealed-session", session); put("email", Data(email.utf8))
    }

    // MARK: Face ID

    /// PI-01e: false when the device has no enrolled biometry (or the user denied it).
    static var biometryAvailable: Bool {
        var e: NSError?
        let c = LAContext()
        return c.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &e)
    }

    var faceIdEnabled: Bool {
        var q = base("bio-secret")
        q[kSecUseAuthenticationUI as String] = kSecUseAuthenticationUIFail
        q[kSecReturnAttributes as String] = true
        let s = SecItemCopyMatching(q as CFDictionary, nil)
        return (s == errSecSuccess || s == errSecInteractionNotAllowed) && sealedBio != nil
    }

    /// Stores a fresh random secret behind biometry and the matching sealed blob. `seal` gets the 32 secret bytes
    /// to seal the master key with (`sealMasterKeySecret`; it runs while the session is unlocked).
    func enableFaceID(seal: (Data) throws -> Data) throws {
        var rnd = [UInt8](repeating: 0, count: 32)
        defer { Self.scrub(&rnd) }
        guard SecRandomCopyBytes(kSecRandomDefault, rnd.count, &rnd) == errSecSuccess else { throw BioError.failed }
        var secret = Data(rnd)
        defer { Self.wipe(&secret) }
        let blob = try seal(secret)
        var cfErr: Unmanaged<CFError>?
        guard let ac = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly,
                                                       .biometryCurrentSet, &cfErr) else { throw BioError.failed }
        disableFaceID()
        guard Self.addSecret(base("bio-secret"), secret, ac) else { throw BioError.failed }
        put("sealed-bio", blob)
    }

    /// Prompts Face ID and returns the secret's 32 bytes. `.cancelled` = user/failed match (try again or password);
    /// `.gone` = the biometric set changed, the secret is invalid and was removed.
    func faceIdSecret(reason: String) async throws -> Data {
        let q0 = base("bio-secret")
        return try await Task.detached { () throws -> Data in
            let ctx = LAContext()
            ctx.localizedReason = reason
            // The match is asked for here, in code, and not left to the keychain's access control alone: the
            // simulator's keychain hands the item out without any biometry (pass-ios-launch 52), so the unlock
            // must not depend on it. The read below reuses this evaluated context (no second prompt on a device).
            do { try await ctx.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason) }
            catch let e as LAError {
                switch e.code {
                case .biometryNotEnrolled, .biometryNotAvailable, .passcodeNotSet: throw BioError.gone
                default: throw BioError.cancelled
                }
            } catch { throw BioError.cancelled }
            var q = q0
            q[kSecReturnData as String] = true
            q[kSecMatchLimit as String] = kSecMatchLimitOne
            q[kSecUseAuthenticationContext as String] = ctx
            var out: AnyObject?
            let s = SecItemCopyMatching(q as CFDictionary, &out)
            switch s {
            case errSecSuccess:
                guard let d = out as? Data else { throw BioError.failed }
                return d
            case errSecItemNotFound: throw BioError.gone
            default: throw BioError.cancelled
            }
        }.value
    }

    func disableFaceID() { del("bio-secret"); del("sealed-bio") }

    func wipe() {
        for a in ["sealed", "sealed-session", "email", "bio-secret", "sealed-bio", "peers", "sent-to", Self.localBioAccount, Self.linkedSecretAccount, Self.linkedBlobAccount] { del(a) }
    }

    // MARK: Offline vault (local root) Face ID secret

    private static let localBioAccount = "local-bio-secret"

    /// Fresh 32 random bytes behind biometryCurrentSet, this-device-only, in the app's shared keychain access
    /// group (the only group in the entitlements, so the default group; AutoFill reads it from there). Returns
    /// the secret for `local_add_secret("face-id", ..)`. Replaces any earlier local secret.
    func localFaceIdEnable() throws -> Data {
        var rnd = [UInt8](repeating: 0, count: 32)
        defer { Self.scrub(&rnd) }
        guard SecRandomCopyBytes(kSecRandomDefault, rnd.count, &rnd) == errSecSuccess else { throw BioError.failed }
        var secret = Data(rnd)   // returned: the caller zeroes it (`KeyStore.wipe`) once it has sealed with it
        var cfErr: Unmanaged<CFError>?
        guard let ac = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly,
                                                       .biometryCurrentSet, &cfErr) else { Self.wipe(&secret); throw BioError.failed }
        localFaceIdDisable()
        guard Self.addSecret(base(Self.localBioAccount), secret, ac) else { Self.wipe(&secret); throw BioError.failed }
        return secret
    }

    /// Prompts Face ID and returns the local secret. `.cancelled` = failed or cancelled match; `.gone` = not
    /// set, or the biometric set changed (the secret is invalid; the password takes over).
    func localFaceIdSecret(reason: String) async throws -> Data {
        let q0 = base(Self.localBioAccount)
        return try await Task.detached { () throws -> Data in
            let ctx = LAContext()
            ctx.localizedReason = reason
            do { try await ctx.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason) }
            catch let e as LAError {
                switch e.code {
                case .biometryNotEnrolled, .biometryNotAvailable, .passcodeNotSet: throw BioError.gone
                default: throw BioError.cancelled
                }
            } catch { throw BioError.cancelled }
            var q = q0
            q[kSecReturnData as String] = true
            q[kSecMatchLimit as String] = kSecMatchLimitOne
            q[kSecUseAuthenticationContext as String] = ctx
            var out: AnyObject?
            switch SecItemCopyMatching(q as CFDictionary, &out) {
            case errSecSuccess:
                guard let d = out as? Data else { throw BioError.failed }
                return d
            case errSecItemNotFound: throw BioError.gone
            default: throw BioError.cancelled
            }
        }.value
    }

    func localFaceIdDisable() { del(Self.localBioAccount) }
}

// MARK: Drive-linked sign-in (Pass's own unlock copy)
// Items live under the same service, in Pass's own group (the first in the entitlements, so the default
// group); this file never names or touches `io.beebeeb.shared`.
extension KeyStore {
    enum SignInKind { case password, drive }
    enum LinkedSecretResult { case secret(Data), cancelled, failed, gone }

    fileprivate static let linkedSecretAccount = "linked-secret"
    fileprivate static let linkedBlobAccount = "sealed-linked"

    var signInKind: SignInKind { sealedLinked != nil ? .drive : .password }
    var sealedLinked: Data? { read(Self.linkedBlobAccount) }

    /// Fresh 32-byte secret behind `.userPresence` (Face ID or the device passcode), this-device-only, plus
    /// the matching sealed blob. `seal` gets the 32 secret bytes while the session is unlocked.
    func linkedEnable(seal: (Data) throws -> Data) throws {
        var rnd = [UInt8](repeating: 0, count: 32)
        defer { Self.scrub(&rnd) }
        guard SecRandomCopyBytes(kSecRandomDefault, rnd.count, &rnd) == errSecSuccess else { throw BioError.failed }
        var secret = Data(rnd)
        defer { Self.wipe(&secret) }
        let blob = try seal(secret)
        var cfErr: Unmanaged<CFError>?
        guard let ac = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly,
                                                       .userPresence, &cfErr) else { throw BioError.failed }
        del(Self.linkedSecretAccount); del(Self.linkedBlobAccount)
        guard Self.addSecret(base(Self.linkedSecretAccount), secret, ac) else { throw BioError.failed }
        put(Self.linkedBlobAccount, blob)
    }

    /// Prompts Face ID or the passcode and returns the secret's 32 bytes. `.cancelled` = dismissed, `.failed` =
    /// no match / unreadable, `.gone` = not set or invalidated.
    func linkedSecret(reason: String) async -> LinkedSecretResult {
        let q0 = base(Self.linkedSecretAccount)
        return await Task.detached { () -> LinkedSecretResult in
            let ctx = LAContext()
            do {
                try await ctx.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)
            } catch let e as LAError {
                switch Self.faceIdOutcome(e.code) {
                case .cancelled: return .cancelled
                case .failed: return .failed
                default: return .failed
                }
            } catch { return .failed }
            var q = q0
            q[kSecReturnData as String] = true
            q[kSecMatchLimit as String] = kSecMatchLimitOne
            q[kSecUseAuthenticationContext as String] = ctx
            var out: AnyObject?
            switch SecItemCopyMatching(q as CFDictionary, &out) {
            case errSecSuccess:
                guard let d = out as? Data else { return .failed }
                return .secret(d)
            case errSecItemNotFound: return .gone
            case errSecUserCanceled: return .cancelled
            default: return .failed
            }
        }.value
    }

    func saveLinked(session: Data, email: String) {
        put("sealed-session", session); put("email", Data(email.utf8))
    }

    var hasAccount: Bool { sealed != nil || sealedLinked != nil }
}

// MARK: Opening a blob sealed under a device secret

extension KeyStore {
    /// Which of the two secret-sealed blobs a secret opens.
    enum SecretSlot { case bio, linked }

    /// A blob in the old (password) format fails `unlockSecret` with `wrong_format`.
    nonisolated static func isWrongFormat(_ e: Error) -> Bool {
        if case PassFfiError.Failed(let m) = e { return m.contains("wrong_format") }
        return "\(e)".contains("wrong_format")
    }

    /// Unlocks the account session with the Face ID or linked secret, without Argon2id (`unlockSecret`). An enrolment
    /// made before the secret seal holds a password-format blob (`wrong_format`). In the app (`passwordFallback`) it opens
    /// once with `unlockPassword` (the secret's base64 was its password) and is resealed at once in the new format, so it
    /// is the last time; a failed seal or keychain update keeps the old blob, which still opens. The AutoFill extension
    /// passes `false`: it never runs the password KDF, `wrong_format` is thrown and it hands over to the app.
    /// Call it off the main actor; it blocks.
    /// `seal` and `update` are test seams (a failing seal, a failing keychain update); the app leaves them nil.
    func unlockWithSecret(_ s: PassSession, slot: SecretSlot, sealed: Data, secret: Data, sealedSession: Data, deviceId: String,
                          passwordFallback: Bool = true, seal: (() throws -> Data)? = nil,
                          update: ((String, Data) -> Bool)? = nil) throws {
        do { try s.unlockSecret(sealed: sealed, secret: secret, sealedSession: sealedSession, deviceId: deviceId) }
        catch where passwordFallback && Self.isWrongFormat(error) {
            try Self.openLegacy(s, secret: secret, sealed: sealed, sealedSession: sealedSession, deviceId: deviceId)
            resealLegacy(slot: slot, seal: seal ?? { try s.sealMasterKeySecret(secret: secret) }, update: update)
        }
    }

    /// The old blob's password was the secret's base64. It is built in a byte buffer, turned into the one String the
    /// FFI call takes, and both are wiped (the String's own storage, in place) when the call returns.
    private static func openLegacy(_ s: PassSession, secret: Data, sealed: Data, sealedSession: Data, deviceId: String) throws {
        var b64 = [UInt8](secret.base64EncodedData())
        defer { scrub(&b64) }
        var password = String(unsafeUninitializedCapacity: b64.count) { buf in
            _ = buf.initialize(from: b64)
            return b64.count
        }
        defer {
            password.withUTF8 { _ = memset_s(UnsafeMutableRawPointer(mutating: $0.baseAddress), $0.count, 0, $0.count) }
        }
        try s.unlockPassword(sealed: sealed, password: password, sealedSession: sealedSession, deviceId: deviceId)
    }

    /// Seals the unlocked master key in the new format (`seal`) and updates the keychain item in place. True when the
    /// item holds the new blob; a failed seal or a failed `SecItemUpdate` leaves the old blob, which still opens.
    @discardableResult
    func resealLegacy(slot: SecretSlot, seal: () throws -> Data, update: ((String, Data) -> Bool)? = nil) -> Bool {
        guard let fresh = try? seal() else { return false }
        let account = slot == .bio ? "sealed-bio" : Self.linkedBlobAccount
        return (update ?? { self.replace($0, $1) })(account, fresh)
    }
}

#if DEBUG
extension KeyStore {
    /// Simulator proof only: overwrites the sealed Face ID blob (the item must exist).
    func proofSetBio(_ d: Data) -> Bool { replace("sealed-bio", d) }
}
#endif
