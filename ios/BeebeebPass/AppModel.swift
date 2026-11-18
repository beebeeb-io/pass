import Foundation
import SwiftUI

enum Stage: Equatable {
    case signedOut
    case secondFactor
    case recovery      // signed in on this device, master key not here yet
    case locked
    case unlocked
}

/// All logic goes through the uniffi session (crypto, OPAQUE, sync). This only holds screen state and
/// the sealed blobs the session hands out; the blobs are ciphertext, wiped on sign-out.
@MainActor
final class AppModel: ObservableObject {
    @Published var stage: Stage = .signedOut
    @Published var busy = false
    @Published var error: String?
    @Published var email = ""
    @Published var items: [VaultItem] = []
    @Published var vaults: [VaultInfo] = []
    @Published var selected: VaultInfo?
    @Published var unlockWait: Date?

    private let session: PassSession
    private let fetch: URLSessionFetch
    private var password = ""
    private let store = SealedStore()

    nonisolated static var apiBase: String {
        ProcessInfo.processInfo.environment["BB_API_BASE"]
            ?? (Bundle.main.object(forInfoDictionaryKey: "BBApiBase") as? String) ?? "https://api.beebeeb.io/api"
    }

    init() {
        fetch = URLSessionFetch(base: Self.apiBase)
        session = PassSession.signedOut(fetch: fetch)
        if store.sealed != nil { email = store.email ?? ""; stage = .locked }
    }

    private func run<T>(_ work: @escaping @Sendable () throws -> T) async -> T? {
        busy = true; error = nil
        defer { busy = false }
        do { return try await Task.detached(priority: .userInitiated, operation: work).value }
        catch { self.error = Self.message(error); return nil }
    }

    nonisolated static func message(_ e: Error) -> String {
        let raw: String
        switch e {
        case PassFfiError.Failed(let m): raw = m
        case PassFfiError.Conflict: raw = "conflict"
        case FetchError.Network(let m): raw = m
        default: raw = "\(e)"
        }
        if raw.contains("wrong_password") || raw.contains("invalid") && raw.contains("credential") {
            return "Wrong email or password."
        }
        if raw.contains("network") || raw.contains("offline") || raw.contains("Internet") || raw.contains("connect") {
            return "You're offline. Check your connection and try again."
        }
        if raw.contains("rate_limited") { return "Too many tries. Wait a moment and try again." }
        return raw.isEmpty ? "Something went wrong." : raw
    }

    // MARK: sign-in

    func signIn(email: String, password: String) async {
        let s = session
        guard let r = await run({ try s.signIn(email: email, password: password) }) else { return }
        self.email = email; self.password = password
        stage = (r == .secondFactor) ? .secondFactor : .recovery
    }

    func verifySecondFactor(_ code: String) async {
        let s = session
        guard await run({ try s.verifySecondFactor(code: code) }) != nil else { return }
        stage = .recovery
    }

    /// First sign-in on this device: the recovery phrase opens the master key; the password then seals it
    /// (with the session) for the next unlock.
    func finishWithPhrase(_ phrase: String) async {
        let s = session, pw = password, device = store.deviceId
        let ok: (Data, Data)? = await run {
            try s.unlockWithRecoveryPhrase(phrase: phrase.trimmingCharacters(in: .whitespacesAndNewlines).lowercased())
            return (try s.sealMasterKey(password: pw), try s.sealSession(deviceId: device))
        }
        guard let (sealed, sealedSession) = ok else { return }
        store.save(sealed: sealed, session: sealedSession, email: email)
        password = ""
        stage = .unlocked
        await loadVaults()
    }

    // MARK: lock

    func lock() {
        session.lock(); items = []; vaults = []; selected = nil
        stage = .locked
    }

    func unlock(password: String) async {
        guard let sealed = store.sealed, let sealedSession = store.sealedSession else { stage = .signedOut; return }
        let s = session, device = store.deviceId
        let ok: Bool? = await run {
            try s.unlockPassword(sealed: sealed, password: password, sealedSession: sealedSession, deviceId: device)
            return true
        }
        guard ok != nil else {
            let a = session.attemptState()
            if a.waitUntilMs > 0 { unlockWait = Date(timeIntervalSince1970: Double(a.waitUntilMs) / 1000) }
            if session.lockState() == "vault_closed" { await signOut() }
            return
        }
        unlockWait = nil
        stage = .unlocked
        await loadVaults()
    }

    // MARK: vault

    func loadVaults() async {
        let s = session
        guard let json = await run({ try s.listVaults() }), let list = try? Decode.vaults(json) else { return }
        vaults = list
        if selected == nil { selected = list.first }
        await loadItems()
    }

    func loadItems() async {
        guard let v = selected else { items = []; return }
        let s = session
        guard let json = await run({ try s.pullItems(vaultId: v.id, since: 0) }),
              let list = try? Decode.items(json, vault: v.id) else { return }
        items = list.sorted { $0.item.title.localizedCaseInsensitiveCompare($1.item.title) == .orderedAscending }
    }

    func totp(_ secret: String) -> TotpState? {
        try? totpState(secretOrUri: secret, unixSecs: UInt64(Date().timeIntervalSince1970))
    }

    // MARK: sign-out

    func signOut() async {
        let f = fetch
        _ = await run({ f.revoke(); return true })
        session.signOut()
        store.wipe()
        items = []; vaults = []; selected = nil; password = ""; email = ""
        stage = .signedOut
    }
}

/// The two sealed blobs and the device id, in Application Support (Keychain comes with the Face ID task).
struct SealedStore {
    private let dir: URL = {
        let d = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        try? FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        return d
    }()
    private func url(_ n: String) -> URL { dir.appendingPathComponent(n) }
    var sealed: Data? { try? Data(contentsOf: url("sealed.bin")) }
    var sealedSession: Data? { try? Data(contentsOf: url("sealed-session.bin")) }
    var email: String? { try? String(contentsOf: url("email.txt"), encoding: .utf8) }
    var deviceId: String {
        if let s = try? String(contentsOf: url("device-id.txt"), encoding: .utf8) { return s }
        let id = newId()
        try? id.write(to: url("device-id.txt"), atomically: true, encoding: .utf8)
        return id
    }
    func save(sealed: Data, session: Data, email: String) {
        try? sealed.write(to: url("sealed.bin"), options: .completeFileProtection)
        try? session.write(to: url("sealed-session.bin"), options: .completeFileProtection)
        try? email.write(to: url("email.txt"), atomically: true, encoding: .utf8)
    }
    func wipe() {
        for n in ["sealed.bin", "sealed-session.bin", "email.txt"] { try? FileManager.default.removeItem(at: url(n)) }
    }
}
