import Foundation
import LocalAuthentication
import Security

/// Keychain home of the two sealed blobs, the email, the device id and the Face ID unlock secret.
/// Everything is data-protection keychain, this-device-only. The Face ID secret additionally sits behind
/// SecAccessControl `biometryCurrentSet`: re-enrolling a face invalidates it and the password takes over.
/// The secret is only ever the "password" of a second sealed master-key blob (`sealedBio`); the crypto
/// stays in the crates.
struct KeyStore {
    private static let service = "io.beebeeb.pass.vault"

    enum BioError: Error { case cancelled, failed, gone }

    private func base(_ account: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: Self.service,
         kSecAttrAccount as String: account,
         kSecUseDataProtectionKeychain as String: true]
    }

    private func read(_ account: String) -> Data? {
        var q = base(account)
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: AnyObject?
        return SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess ? out as? Data : nil
    }

    private func put(_ account: String, _ data: Data) {
        SecItemDelete(base(account) as CFDictionary)
        var q = base(account)
        q[kSecValueData as String] = data
        q[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        SecItemAdd(q as CFDictionary, nil)
    }

    private func del(_ account: String) { SecItemDelete(base(account) as CFDictionary) }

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

    /// Stores a fresh random secret behind biometry and the matching sealed blob. Returns the secret to
    /// seal the master key with (`seal` runs while the session is unlocked).
    func enableFaceID(seal: (String) throws -> Data) throws {
        var rnd = [UInt8](repeating: 0, count: 32)
        guard SecRandomCopyBytes(kSecRandomDefault, rnd.count, &rnd) == errSecSuccess else { throw BioError.failed }
        let secret = Data(rnd)
        let blob = try seal(secret.base64EncodedString())
        var cfErr: Unmanaged<CFError>?
        guard let ac = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly,
                                                       .biometryCurrentSet, &cfErr) else { throw BioError.failed }
        disableFaceID()
        var q = base("bio-secret")
        q[kSecValueData as String] = secret
        q[kSecAttrAccessControl as String] = ac
        guard SecItemAdd(q as CFDictionary, nil) == errSecSuccess else { throw BioError.failed }
        put("sealed-bio", blob)
    }

    /// Prompts Face ID and returns the secret. `.cancelled` = user/failed match (try again or password);
    /// `.gone` = the biometric set changed, the secret is invalid and was removed.
    func faceIdSecret(reason: String) async throws -> String {
        let q0 = base("bio-secret")
        return try await Task.detached { () throws -> String in
            let ctx = LAContext()
            ctx.localizedReason = reason
            var q = q0
            q[kSecReturnData as String] = true
            q[kSecMatchLimit as String] = kSecMatchLimitOne
            q[kSecUseAuthenticationContext as String] = ctx
            var out: AnyObject?
            let s = SecItemCopyMatching(q as CFDictionary, &out)
            switch s {
            case errSecSuccess:
                guard let d = out as? Data else { throw BioError.failed }
                return d.base64EncodedString()
            case errSecItemNotFound: throw BioError.gone
            default: throw BioError.cancelled
            }
        }.value
    }

    func disableFaceID() { del("bio-secret"); del("sealed-bio") }

    func wipe() {
        for a in ["sealed", "sealed-session", "email", "bio-secret", "sealed-bio", "peers", "sent-to"] { del(a) }
    }
}
