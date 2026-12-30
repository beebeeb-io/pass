import BeebeebWide
import Foundation
import LocalAuthentication
import Security

// Read-only view of the Beebeeb Drive account kept in the shared keychain group.
// SOURCE OF TRUTH for every constant below: Drive's
// repos/mobile/modules/beebeeb-crypto/ios/Shared/BeebeebKeychainCore.swift (Drive lead owns it).
// Pass never adds, updates or deletes anything in this group.

struct DriveAccount { let token: String; let apiBase: URL; let userId: String }

enum DriveKeyResult { case key([UInt8]), cancelled, failed, unavailable }

enum DriveKeychain {
    static let group = "R8352WDJJR.io.beebeeb.shared"
    static let seKeyTag = "io.beebeeb.sekey"                       // kSecClassKey, Secure Enclave token
    static let wrappedService = "io.beebeeb.masterkey"             // generic password: the wrapped blob
    static let wrappedAccount = "io.beebeeb.master-key"
    static let algorithm = "eciesEncryptionCofactorVariableIVX963SHA256AESGCM"
    static let stringsService = "io.beebeeb.string-storage"
    static let tokenAccount = "io.beebeeb.sessionToken"
    static let apiBaseAccount = "io.beebeeb.apiBaseUrl"
    static let userIdAccount = "io.beebeeb.session-user-id"
    static let ownerAccount = "io.beebeeb.master-key-owner"
    #if DEBUG
    static let simulatorRawService = "io.beebeeb.masterkey.simulator-software"   // DEBUG + simulator only
    #endif

    // MARK: - Reads (every query names `group`; nothing here adds, updates or deletes)

    private static func string(_ account: String) -> String? {
        let q: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword, kSecAttrService: stringsService, kSecAttrAccount: account,
            kSecAttrAccessGroup: group, kSecReturnData: true, kSecMatchLimit: kSecMatchLimitOne,
        ]
        var r: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &r) == errSecSuccess, let d = r as? Data,
              let s = String(data: d, encoding: .utf8), !s.isEmpty else { return nil }
        return s
    }

    /// Attributes only: the blob's bytes are not read here.
    private static func blobPresent(service: String) -> Bool {
        let q: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: wrappedAccount,
            kSecAttrAccessGroup: group, kSecReturnAttributes: true, kSecMatchLimit: kSecMatchLimitOne,
            kSecUseAuthenticationContext: noUIContext(),
        ]
        var r: CFTypeRef?
        let st = SecItemCopyMatching(q as CFDictionary, &r)
        return st == errSecSuccess || st == errSecInteractionNotAllowed
    }

    private static func noUIContext() -> LAContext {
        let c = LAContext()
        c.interactionNotAllowed = true
        return c
    }

    private static func seKey(_ ctx: LAContext?) -> SecKey? {
        var q: [CFString: Any] = [
            kSecClass: kSecClassKey, kSecAttrKeyType: kSecAttrKeyTypeECSECPrimeRandom,
            kSecAttrApplicationTag: Data(seKeyTag.utf8), kSecAttrTokenID: kSecAttrTokenIDSecureEnclave,
            kSecAttrAccessGroup: group, kSecReturnRef: true,
        ]
        if let ctx { q[kSecUseAuthenticationContext] = ctx }
        var r: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &r) == errSecSuccess, let o = r else { return nil }
        return (o as! SecKey)
    }

    private static func blob(service: String, ctx: LAContext?) -> Data? {
        var q: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: wrappedAccount,
            kSecAttrAccessGroup: group, kSecReturnData: true, kSecMatchLimit: kSecMatchLimitOne,
        ]
        if let ctx { q[kSecUseAuthenticationContext] = ctx }
        var r: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &r) == errSecSuccess else { return nil }
        return r as? Data
    }

    private static func keyMaterialPresent() -> Bool {
        #if DEBUG && targetEnvironment(simulator)
        return blobPresent(service: simulatorRawService)
        #else
        return seKey(noUIContext()) != nil && blobPresent(service: wrappedService)
        #endif
    }

    private static func sameOrigin(_ a: URL, _ b: URL) -> Bool {
        func port(_ u: URL) -> Int? { u.port ?? (u.scheme?.lowercased() == "https" ? 443 : u.scheme?.lowercased() == "http" ? 80 : nil) }
        return a.scheme?.lowercased() == b.scheme?.lowercased() && a.host?.lowercased() == b.host?.lowercased()
            && port(a) == port(b) && a.host != nil
    }

    /// No prompt. nil = no usable Drive account here.
    static func detect(passApiBase: URL) -> DriveAccount? {
        guard let token = string(tokenAccount), let base = string(apiBaseAccount),
              let userId = string(userIdAccount), let owner = string(ownerAccount),
              owner == userId, let apiBase = URL(string: base), sameOrigin(apiBase, passApiBase),
              keyMaterialPresent() else { return nil }
        return DriveAccount(token: token, apiBase: apiRoot(apiBase), userId: userId)
    }

    /// The address as `URLSessionFetch` needs it. The one Drive leaves has no path; the API is under `/api`.
    static func apiRoot(_ u: URL) -> URL { u.path.isEmpty || u.path == "/" ? u.appending(path: "api") : u }

    /// The one system prompt comes from the Secure Enclave key's own access control.
    static func unwrapMasterKey(reason: String) async -> DriveKeyResult {
        await Task.detached(priority: .userInitiated) { unwrapBlocking(reason: reason) }.value
    }

    private static func unwrapBlocking(reason: String) -> DriveKeyResult {
        let ctx = LAContext()
        ctx.localizedReason = reason
        ctx.localizedFallbackTitle = "Use \(BBDevice.word) passcode"
        #if DEBUG && targetEnvironment(simulator)
        guard var raw = blob(service: simulatorRawService, ctx: nil) else { return .unavailable }
        defer { raw.resetBytes(in: raw.startIndex..<raw.endIndex) }
        return raw.count == 32 ? .key([UInt8](raw)) : .failed
        #else
        guard let key = seKey(ctx), var wrapped = blob(service: wrappedService, ctx: nil) else { return .unavailable }
        defer { wrapped.resetBytes(in: wrapped.startIndex..<wrapped.endIndex) }
        let algo = SecKeyAlgorithm(rawValue: algorithm as CFString)
        let delays: [UInt32] = [300_000, 500_000, 800_000, 1_200_000, 1_800_000]   // µs, as Drive's retry
        for attempt in 0...delays.count {
            var err: Unmanaged<CFError>?
            if let plain = SecKeyCreateDecryptedData(key, algo, wrapped as CFData, &err) {
                var data = plain as Data
                defer { data.resetBytes(in: data.startIndex..<data.endIndex) }
                return data.count == 32 ? .key([UInt8](data)) : .failed
            }
            switch classify(err) {
            case .notWarm:
                if attempt < delays.count { usleep(delays[attempt]); continue }
                return .failed
            case .cancelled: return .cancelled
            case .failed: return .failed
            case .unavailable: return .unavailable
            }
        }
        return .failed
        #endif
    }

    private enum Reason { case notWarm, cancelled, failed, unavailable }

    /// Drive's `classifyDecryptError` mapping (LAError raw values), reduced to our result cases.
    private static func classify(_ error: Unmanaged<CFError>?) -> Reason {
        guard let e = error?.takeRetainedValue() else { return .notWarm }
        let code = CFErrorGetCode(e)
        if (CFErrorGetDomain(e) as String?) == "com.apple.LocalAuthentication" {
            switch code {
            case -1, -8: return .failed
            case -2, -3, -4, -9: return .cancelled
            case -5, -6, -7, -10, -1004: return .unavailable
            default: return .notWarm
            }
        }
        return code == -128 ? .cancelled : .notWarm
    }

    #if DEBUG
    /// Yes/no facts for the DEBUG probe; no values.
    static func probeFacts(passApiBase: URL) -> [(String, Bool)] {
        let token = string(tokenAccount), base = string(apiBaseAccount)
        let uid = string(userIdAccount), owner = string(ownerAccount)
        let groupReadable = [token, base, uid, owner].contains { $0 != nil }
        #if DEBUG && targetEnvironment(simulator)
        let seRef = false
        let blobOk = blobPresent(service: simulatorRawService)
        #else
        let seRef = seKey(noUIContext()) != nil
        let blobOk = blobPresent(service: wrappedService)
        #endif
        return [
            ("group readable", groupReadable), ("token present", token != nil),
            ("Drive API host", base.flatMap(URL.init(string:)).map { sameOrigin($0, passApiBase) } ?? false),
            ("owner == user id", owner != nil && owner == uid), ("SE key ref", seRef), ("blob present", blobOk),
        ]
    }
    #endif
}
