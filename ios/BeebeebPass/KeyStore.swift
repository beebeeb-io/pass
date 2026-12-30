import Foundation
import LocalAuthentication
import Security

/// Keychain home of the two sealed blobs, the email, the device id and the Face ID unlock secret.
/// Everything is data-protection keychain, this-device-only. The Face ID secrets (account and offline) additionally sit
/// behind SecAccessControl `.userPresence`, as the Drive-linked secret does: Face ID, or the iPhone passcode when Face ID
/// fails or is not set up (pass-ios-launch 73). Items made before 73 are biometrics-only (`biometryCurrentSet`); they
/// move to user presence at the next successful unlock (`presenceRead`).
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

    /// Asks for Face ID, or the iPhone passcode (the system offers it when Face ID fails or is not set up), so cancel and
    /// mismatch are told apart, then reads the local secret with the authenticated context. A missing item, or no
    /// passcode on the iPhone, reads as `unavailable`.
    func localFaceIdSecretResult(reason: String) async -> LocalFaceIdResult {
        switch await Self.presenceRead(base(Self.localBioAccount), reason: reason) {
        case .secret(let d): return .secret(d)
        case .cancelled: return .cancelled
        case .failed: return .failed
        case .unavailable, .notFound: return .unavailable
        }
    }

    /// Outcome of `presenceRead`. `unavailable`: the prompt could not run (no passcode set, or another LAError).
    fileprivate enum PresenceRead { case secret(Data), cancelled, failed, unavailable, notFound }

    /// Marks a Face ID secret stored behind `.userPresence` (73). An item without it was made biometrics-only.
    fileprivate static let presenceLabel = "user-presence"

    /// Face ID or the device passcode, this-device-only, only while a passcode is set.
    fileprivate static func presenceAccess() -> SecAccessControl? {
        SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, .userPresence, nil)
    }

    /// The one read of the account and offline Face ID secrets. Evaluates `.deviceOwnerAuthentication` in code (Face ID,
    /// with the passcode as the system's fallback) and not through the keychain's access control alone: the simulator's
    /// keychain hands the item out without any authentication (pass-ios-launch 52). The read reuses the evaluated context.
    /// An item still in the old biometrics-only class is re-stored behind user presence with the same bytes, under the same
    /// account (`moveToPresence`), so the sealed blob it opens does not change.
    fileprivate static func presenceRead(_ q0: [String: Any], reason: String) async -> PresenceRead {
        #if DEBUG
        let sw = whyBox
        #endif
        return await Task.detached { () -> PresenceRead in
            let ctx = LAContext()
            ctx.localizedReason = reason
            do {
                try await ctx.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)
            } catch let e as LAError {
                #if DEBUG
                sw.text = "evaluate LAError \(e.code.rawValue)"
                #endif
                switch faceIdOutcome(e.code) {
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
            q[kSecReturnAttributes as String] = true
            q[kSecMatchLimit as String] = kSecMatchLimitOne
            q[kSecUseAuthenticationContext as String] = ctx
            var out: AnyObject?
            let st = SecItemCopyMatching(q as CFDictionary, &out)
            #if DEBUG
            sw.text = "keychain status \(st)"
            #endif
            switch st {
            case errSecSuccess:
                guard let attrs = out as? [String: Any], let d = attrs[kSecValueData as String] as? Data else { return .failed }
                if attrs[kSecAttrLabel as String] as? String != presenceLabel { moveToPresence(q0, d) }
                return .secret(d)
            case errSecItemNotFound: return .notFound
            case errSecUserCanceled: return .cancelled
            case errSecAuthFailed: return .failed
            default: return .unavailable
            }
        }.value
    }

    /// Re-stores a biometrics-only Face ID secret behind user presence: same account, same bytes, nowhere else. When the
    /// new item cannot be added, the old class is put back; if that fails too, Face ID is off and the password unlocks.
    fileprivate static func moveToPresence(_ q0: [String: Any], _ secret: Data) {
        guard let ac = presenceAccess() else { return }
        SecItemDelete(q0 as CFDictionary)
        var q = q0
        q[kSecAttrLabel as String] = presenceLabel
        if addSecret(q, secret, ac) { return }
        #if DEBUG
        whyBox.text = "presence move failed, old class restored"
        #endif
        if let old = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, .biometryCurrentSet, nil) {
            _ = addSecret(q0, secret, old)
        }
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

    /// `keyProved`: the kept account's own key opened this session, so its Face ID blob still fits. Without that, and with
    /// no address known for the kept account, the blob may hold another account's key: it goes.
    func save(sealed: Data, session: Data, email: String, keyProved: Bool = false) {
        if !keyProved, (self.email ?? "").isEmpty { disableFaceID() }
        if !keyProved { replacesAccount(with: email) }
        put("sealed", sealed); put("sealed-session", session); put("email", Data(email.utf8))
        del(Self.linkedSecretAccount); del(Self.linkedBlobAccount)   // signed in again with a password: one way in
        clearSessionEnded()
    }

    // MARK: ended session (pass-ios-launch 146)

    private static let endedAccount = "session-ended"

    /// The server ended the stored session (30 days after the sign-in, or ended elsewhere). The sealed key and the copies
    /// stay: the vault opens read-only until a new sign-in writes a new session (`save`, `saveLinked`). Holds no secret.
    var sessionEnded: Bool { read(Self.endedAccount) != nil }
    /// The card for our other apps goes first, then the mark is written.
    func markSessionEnded() { Self.accountGone?(); put(Self.endedAccount, Data([1])) }
    func clearSessionEnded() { del(Self.endedAccount) }

    /// The kept account ended, was wiped or became another one. The app sets it once (`AppModel.init`); nil in AutoFill.
    static var accountGone: (@Sendable () -> Void)?

    /// A sign-in that failed half-way takes back what it wrote, but never the account kept behind an ended session.
    func wipeFailedSignIn() { if !sessionEnded { wipe() } }

    /// Before a sign-in is written over a kept account. Another address: that account's sealed copies, Face ID blob and
    /// pins go. An address nobody knows (another device approved the sign-in): the copies go, they are pulled again
    /// (Face ID: see `save`).
    private func replacesAccount(with email: String) {
        guard let before = self.email, before.caseInsensitiveCompare(email) != .orderedSame || email.isEmpty else { return }
        ItemCache.clear(); VaultRowsCache.clear()
        Self.accountGone?()
        if !before.isEmpty, !email.isEmpty { disableFaceID(); del("peers"); del("sent-to") }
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

    /// Pass itself opens with Face ID or the passcode of this iPhone here, not only with the password or the 12 words.
    var opensWithDevice: Bool { faceIdEnabled || sealedLinked != nil }

    /// Stores a fresh random secret behind user presence (Face ID or the passcode) and the matching sealed blob. `seal`
    /// gets the 32 secret bytes to seal the master key with (`sealMasterKeySecret`; it runs while the session is unlocked).
    func enableFaceID(seal: (Data) throws -> Data) throws {
        var rnd = [UInt8](repeating: 0, count: 32)
        defer { Self.scrub(&rnd) }
        guard SecRandomCopyBytes(kSecRandomDefault, rnd.count, &rnd) == errSecSuccess else { throw BioError.failed }
        var secret = Data(rnd)
        defer { Self.wipe(&secret) }
        let blob = try seal(secret)
        guard let ac = Self.presenceAccess() else { throw BioError.failed }
        disableFaceID()
        var q = base("bio-secret")
        q[kSecAttrLabel as String] = Self.presenceLabel
        guard Self.addSecret(q, secret, ac) else { throw BioError.failed }
        put("sealed-bio", blob)
    }

    /// Prompts Face ID (the system offers the passcode when Face ID fails or is not set up) and returns the secret's 32
    /// bytes. `.cancelled` = dismissed or no match (try again or password); `.gone` = the secret is missing, or the
    /// iPhone has no passcode (the item went with it).
    func faceIdSecret(reason: String) async throws -> Data {
        switch await Self.presenceRead(base("bio-secret"), reason: reason) {
        case .secret(let d): return d
        case .notFound: throw BioError.gone
        case .unavailable:
            // No passcode set: the keychain dropped the item (WhenPasscodeSet); any other LAError is a retry.
            var e: NSError?
            if !LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: &e),
               LAError.Code(rawValue: e?.code ?? 0) == .passcodeNotSet { throw BioError.gone }
            throw BioError.cancelled
        case .cancelled, .failed: throw BioError.cancelled
        }
    }

    func disableFaceID() { del("bio-secret"); del("sealed-bio") }

    func wipe() {
        Self.accountGone?()   // first, as in `markSessionEnded`
        for a in ["sealed", "sealed-session", "email", "bio-secret", "sealed-bio", "peers", "sent-to", Self.localBioAccount, Self.linkedSecretAccount, Self.linkedBlobAccount, Self.endedAccount] { del(a) }
    }

    // MARK: Offline vault (local root) Face ID secret

    private static let localBioAccount = "local-bio-secret"

    /// Fresh 32 random bytes behind user presence (Face ID or the passcode), this-device-only, in the app's shared keychain access
    /// group (the only group in the entitlements, so the default group; AutoFill reads it from there). Returns
    /// the secret for `local_add_secret("face-id", ..)`. Replaces any earlier local secret.
    func localFaceIdEnable() throws -> Data {
        var rnd = [UInt8](repeating: 0, count: 32)
        defer { Self.scrub(&rnd) }
        guard SecRandomCopyBytes(kSecRandomDefault, rnd.count, &rnd) == errSecSuccess else { throw BioError.failed }
        var secret = Data(rnd)   // returned: the caller zeroes it (`KeyStore.wipe`) once it has sealed with it
        guard let ac = Self.presenceAccess() else { Self.wipe(&secret); throw BioError.failed }
        localFaceIdDisable()
        var q = base(Self.localBioAccount)
        q[kSecAttrLabel as String] = Self.presenceLabel
        guard Self.addSecret(q, secret, ac) else { Self.wipe(&secret); throw BioError.failed }
        return secret
    }

    /// Prompts Face ID (or the passcode) and returns the local secret. `.cancelled` = failed or cancelled match; `.gone` =
    /// not set, or the prompt cannot run (the password takes over).
    func localFaceIdSecret(reason: String) async throws -> Data {
        switch await localFaceIdSecretResult(reason: reason) {
        case .secret(let d): return d
        case .cancelled, .failed: throw BioError.cancelled
        case .unavailable: throw BioError.gone
        }
    }

    func localFaceIdDisable() { del(Self.localBioAccount) }
}

/// A device secret that more than one closure of an unlock reads: they share this box, so `wipe` zeroes the only copy.
final class SecretBox: @unchecked Sendable {
    private(set) var data: Data
    init(_ d: Data) { data = d }
    func wipe() { KeyStore.wipe(&data) }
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
                return Self.linkedOutcome(e.code)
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

    /// What a prompt that did not succeed means for a linked account. With no passcode on the iPhone the secret is gone
    /// (the keychain drops `WhenPasscodeSet` items with the passcode) and only a new sign-in helps.
    static func linkedOutcome(_ code: LAError.Code) -> LinkedSecretResult {
        if code == .passcodeNotSet { return .gone }
        return faceIdOutcome(code) == .cancelled ? .cancelled : .failed
    }

    func saveLinked(session: Data, email: String, keepCopies: Bool = false) {
        if !keepCopies { replacesAccount(with: email) }
        put("sealed-session", session); put("email", Data(email.utf8))
        del("sealed"); disableFaceID()   // signed in again without a password: the old one's blobs hold the old session's way in
        clearSessionEnded()
    }

    var hasAccount: Bool { sealed != nil || sealedLinked != nil }

    /// The keychain says that no account is here. Not the opposite of `hasAccount`: on a locked iPhone (a launch in the
    /// background) the items cannot be read, and that is no answer.
    var accountMissing: Bool {
        ["sealed", Self.linkedBlobAccount].allSatisfy { SecItemCopyMatching(base($0).merging([kSecReturnData as String: true]) { $1 } as CFDictionary, nil) == errSecItemNotFound }
    }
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
