import AuthenticationServices
import Foundation

/// po-i16: the passkeys of the vault, as credential identities in the system store, so QuickType offers Pass for a
/// relying party. Public fields only (relying party, user name, credential id, user handle, a record identifier):
/// the private key of a stored passkey is never decoded (`PassPasskey` has no such property), so it cannot reach the
/// store or a log. Compiled into the app and the AutoFill extension.
enum PasskeyIdentities {
    /// One identity per saved passkey of the given vault items.
    static func build(_ items: [VaultItem]) -> [ASPasskeyCredentialIdentity] {
        var out: [ASPasskeyCredentialIdentity] = []
        var skipped = 0
        for row in items {
            for p in row.item.passkeys {
                guard let cid = decode(p.credentialId), let handle = decode(p.userHandle) else { skipped += 1; continue }
                out.append(ASPasskeyCredentialIdentity(relyingPartyIdentifier: p.rpId, userName: p.userName, credentialID: cid,
                                                       userHandle: handle, recordIdentifier: "\(row.vaultId)/\(row.id)/\(p.id)"))
            }
        }
        #if DEBUG
        if skipped > 0 { debugLog("passkeys skipped=\(skipped) (credential id or user handle not decodable)") }   // a count, never a value
        #endif
        return out
    }

    /// One password identity per website of every login-bearing item (`PassItem.isLoginBearing`): `.domain` = the host
    /// (`Site.host(of:)`), the user name else the title (`identityLabel`, so QuickType never shows a bare site), record
    /// `"<vaultId>/<itemId>"`. `rank` is the ranking rule's (`LoginRank.quickTypeRank`, SiteMatch.swift): a login saved
    /// for a page above one saved for the bare host, then the last use on that host. Public fields only: the password is
    /// never read.
    /// iOS 26.2+: also one `.app` identity per App ID linked to a login (item key `apps`), ranked by the last use in that app,
    /// so QuickType offers the login inside the app; a pick of it fills that record.
    static func buildPasswords(_ items: [VaultItem], usage: [String: LoginUsage]) -> [ASPasswordCredentialIdentity] {
        var out: [ASPasswordCredentialIdentity] = sites(items, usage: usage).map { e in
            let id = ASPasswordCredentialIdentity(serviceIdentifier: ASCredentialServiceIdentifier(identifier: e.host, type: .domain),
                                                  user: e.row.item.identityLabel, recordIdentifier: "\(e.row.vaultId)/\(e.row.id)")
            id.rank = e.rank
            return id
        }
        if #available(iOS 26.2, *) {
            for row in items where row.item.isLoginBearing {
                for app in Set(row.item.apps.map(\.id)).sorted() {
                    let id = ASPasswordCredentialIdentity(serviceIdentifier: ASCredentialServiceIdentifier(identifier: app, type: .app),
                                                          user: row.item.identityLabel, recordIdentifier: "\(row.vaultId)/\(row.id)")
                    id.rank = LoginRank.quickTypeRank(savedURL: "", lastUsedHere: usage[row.vaultId]?.lastUsed(itemId: row.id, appId: app))
                    out.append(id)
                }
            }
        }
        return out
    }

    /// One one-time-code identity per website of every login with a TOTP field (iOS 18+): the host, the account name
    /// (the user name, else the title) and the record `"<vaultId>/<itemId>"`, ranked like the passwords. The TOTP secret
    /// is only tested for presence here: it never reaches an identity. The code is made after the unlock, at the pick.
    static func buildOneTimeCodes(_ items: [VaultItem], usage: [String: LoginUsage]) -> [ASOneTimeCodeCredentialIdentity] {
        sites(items.filter { $0.item.totp?.isEmpty == false }, usage: usage).map { e in
            let id = ASOneTimeCodeCredentialIdentity(serviceIdentifier: ASCredentialServiceIdentifier(identifier: e.host, type: .domain),
                                                     label: e.row.item.identityLabel,
                                                     recordIdentifier: "\(e.row.vaultId)/\(e.row.id)")
            id.rank = e.rank
            return id
        }
    }

    /// Each login-bearing item once per saved host, with the rank of its deepest saved path on that host.
    private static func sites(_ items: [VaultItem], usage: [String: LoginUsage]) -> [(row: VaultItem, host: String, rank: Int)] {
        var out: [(row: VaultItem, host: String, rank: Int)] = []
        for row in items where row.item.isLoginBearing {
            var at: [String: Int] = [:]
            for u in row.item.urls {
                guard let host = Site.host(of: u) else { continue }
                let rank = LoginRank.quickTypeRank(savedURL: u, lastUsedHere: usage[row.vaultId]?.lastUsed(itemId: row.id, host: host))
                if let i = at[host] { out[i].rank = max(out[i].rank, rank) } else { at[host] = out.count; out.append((row, host, rank)) }
            }
        }
        return out
    }

    /// Every identity of the given items (trashed and deleted ones are already gone: `Decode.items` drops them).
    static func all(_ items: [VaultItem], usage: [String: LoginUsage]) -> [any ASCredentialIdentity] {
        buildPasswords(items, usage: usage) + buildOneTimeCodes(items, usage: usage) + build(items)
    }

    /// Replaces the store's identities (passwords, one-time codes and passkeys, ONE write) with the unlocked vaults'. The
    /// extension calls it after it saved something and when a QuickType pick names a login that is gone. The vault list
    /// is read fresh each time, so a left vault's logins drop out, and every vault is pulled. The app uses `write` with
    /// the list it already loaded.
    static func sync(session s: PassSession) async {
        await write(session: s) {
            try await Task.detached(priority: .utility) {
                var all: [VaultItem] = []
                for v in try Decode.vaults(try s.listVaults()) {
                    all += try Decode.items(try s.pullItems(vaultId: v.id, since: 0), vault: v.id)
                }
                return all
            }.value
        }
    }

    /// The one write path of the identities. `read` gives the items of every vault of the session; the app calls this
    /// after every vault load (an item added, edited, trashed or deleted, a pull that brought changes, a vault left or
    /// revoked) and on every return to the foreground. Does nothing when Pass is not enabled in Settings, and `read` is
    /// not called then. A read that failed (vault list, pull, a lock mid-read) is dropped, never written as a partial
    /// set. A lock or sign-out after this call started voids the write. Never throws: a store failure only means
    /// QuickType shows no Pass suggestion.
    static func write(session s: PassSession, read: @escaping @Sendable () async throws -> [VaultItem]) async {
        let g = currentGeneration()
        guard await enabled() else { return }
        guard let items = try? await read() else { return }
        let ids: [any ASCredentialIdentity] = await Task.detached(priority: .utility) {
            var usage: [String: LoginUsage] = [:]
            for v in Set(items.map(\.vaultId)) { usage[v] = LoginUsage.load(session: s, vaultId: v) }
            return all(items, usage: usage)
        }.value
        await enqueue(ids, ifGeneration: g).value
    }

    /// Voids every sync that started before now. Synchronous, so `lock()` can call it before anything else.
    static func invalidate() { gate.lock(); generation += 1; gate.unlock() }

    /// Sign-out, hand-off, remove-vault and AutoFill switched off: nothing of the vault stays in the system store (every
    /// identity type: passwords, one-time codes, passkeys). Not on lock (Guus 2026-11-27).
    /// Returns after the clear is queued (synchronously), so any later write lands behind it; await the task to wait for it.
    @discardableResult static func startClear() -> Task<Void, Never> { enqueue([], ifGeneration: nil) }
    static func clear() async { await startClear().value }

    nonisolated(unsafe) static var isEnabled: () async -> Bool = {
        #if DEBUG
        if ProcessInfo.processInfo.environment["BB_DEBUG_IDENTITY_ENABLED"] == "1" { return true }
        #endif
        return await ASCredentialIdentityStore.shared.state().isEnabled
    }
    private static func enabled() async -> Bool { await isEnabled() }

    /// One write path. `startClear()` bumps `generation` at once; a sync that started earlier checks the generation inside the
    /// serial write queue and drops its write, so a sync still in flight at lock or sign-out can never put identities back.
    private static let gate = NSLock()
    nonisolated(unsafe) private static var generation = 0
    nonisolated(unsafe) private static var tail: Task<Void, Never>?
    /// The system-store write; a DEBUG check swaps it for a recorder.
    nonisolated(unsafe) static var writer: ([any ASCredentialIdentity]) async throws -> Void = {
        try await ASCredentialIdentityStore.shared.replaceCredentialIdentities($0)
    }

    private static func currentGeneration() -> Int { gate.lock(); defer { gate.unlock() }; return generation }

    /// Queues a write behind the earlier ones, synchronously. `ifGeneration` nil = unconditional (clear); else dropped when a
    /// clear or lock came since. The enabled check runs inside the queue.
    private static func enqueue(_ ids: [any ASCredentialIdentity], ifGeneration g: Int?) -> Task<Void, Never> {
        gate.lock()
        if g == nil { generation += 1 }
        let prev = tail
        let w = writer
        let t = Task {
            await prev?.value
            if let g, currentGeneration() != g { return }
            guard await enabled() else { return }
            try? await w(ids)
            #if DEBUG
            // Counts only, never a value, a host or a name. `unlabeled`: password identities QuickType would show without a user.
            let pw = ids.compactMap { $0 as? ASPasswordCredentialIdentity }
            debugLog("identities=\(ids.count) passwords=\(pw.count) unlabeled=\(pw.filter { $0.user.isEmpty }.count) passkeys=\(ids.filter { $0 is ASPasskeyCredentialIdentity }.count) codes=\(ids.filter { $0 is ASOneTimeCodeCredentialIdentity }.count)")
            #endif
        }
        tail = t
        gate.unlock()
        return t
    }

    static func decode(_ b64u: String) -> Data? {
        var s = b64u.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while s.count % 4 != 0 { s += "=" }
        return Data(base64Encoded: s)
    }

#if DEBUG
    /// Numbers only. Also appended to the file named by `BB_DEBUG_IDENTITY_LOG` (the UI-test driver reads it).
    static func debugLog(_ line: String) {
        NSLog("%@", line)
        guard let path = ProcessInfo.processInfo.environment["BB_DEBUG_IDENTITY_LOG"], let d = (line + "\n").data(using: .utf8) else { return }
        if let h = FileHandle(forWritingAtPath: path) { h.seekToEndOfFile(); h.write(d); try? h.close() }
        else { FileManager.default.createFile(atPath: path, contents: d) }
    }

    /// pa-112 proof: a sync held open at lock must leave the store empty. Returns the identity count the store ends with.
    /// `broken` skips the generation check (the old behaviour) to show the check goes red.
    static func debugLockRaceCheck(broken: Bool = false) async -> Int {
        final class Box: @unchecked Sendable { var n = -1 }
        let box = Box(), oldW = writer, oldE = isEnabled
        defer { writer = oldW; isEnabled = oldE }
        isEnabled = { true }
        writer = { box.n = $0.count }
        let fake: [any ASCredentialIdentity] = [ASPasskeyCredentialIdentity(relyingPartyIdentifier: "x.test", userName: "u", credentialID: Data([1]),
                                                userHandle: Data([2]), recordIdentifier: "v/i/p")]
        let g = broken ? nil : currentGeneration()
        let held = Task { try? await Task.sleep(nanoseconds: 300_000_000); await enqueue(fake, ifGeneration: g).value }  // sync still fetching
        await clear()
        await held.value
        return box.n
    }
    // MARK: pass-ios-launch 06 proof (driver T06)

    /// Made-up TOTP secrets of the seed; the report checks that none of them is in the store.
    static let debugT06Secrets = ["GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", "MFRGGZDFMZTWQ2LKNNWG23TPOBYXE43U", "ONSWG4TFOQYTEMZUGU3DOOBZGAYDAMBQ"]

    /// The driver's 5 logins as a pull reply, read through `Decode.items` like a real vault: github.com,
    /// github.com/orgs/acme, gist.github.com, a second github.com (used most recently) and one trashed github.com.
    /// Titles are in the reverse of the expected order, so an alphabetical list fails the check.
    static func debugT06Seed() -> (items: [VaultItem], usage: LoginUsage) {
        func entry(_ id: String, _ title: String, _ user: String, _ url: String, totp: String? = nil, trashed: Bool = false) -> [String: Any] {
            var item: [String: Any] = ["type": "login", "title": title, "urls": [url], "created": 1, "updated": 1,
                                       "fields": [["id": "u", "name": "username", "kind": "text", "value": user]]]
            if let totp { item["totp"] = totp }
            if trashed { item["trashed"] = 2 }
            return ["id": id, "deleted": false, "item": item]
        }
        let reply: [String: Any] = ["items": [
            entry("t-host", "GitHub", "anna-visser", "https://github.com", totp: debugT06Secrets[0]),
            entry("t-page", "Work org SSO", "anna@acme.example", "https://github.com/orgs/acme", totp: debugT06Secrets[1]),
            entry("t-sub", "Gist", "anna-gists", "https://gist.github.com"),
            entry("t-recent", "Personal GitHub", "anna-home", "https://github.com"),
            entry("t-trash", "Old GitHub", "anna-old", "https://github.com", totp: debugT06Secrets[2], trashed: true),
        ]]
        let json = (try? JSONSerialization.data(withJSONObject: reply)).flatMap { String(data: $0, encoding: .utf8) } ?? "{}"
        var usage = LoginUsage(vaultId: "t06")
        usage.record(itemId: "t-recent", page: SitePage(host: "github.com", path: ""), at: .now.addingTimeInterval(-3600))
        return ((try? Decode.items(json, vault: "t06")) ?? [], usage)
    }

    /// Writes the seed's identities to the real system store, reads the one-time-code identities back and clears the
    /// store again. One line of counts; no secret, no code. "enabled=0" when Pass is not the AutoFill provider.
    static func debugT06StoreReport() async -> String {
        let store = ASCredentialIdentityStore.shared
        if await !store.state().isEnabled { _ = await ASSettingsHelper.requestToTurnOnCredentialProviderExtension() }
        guard await store.state().isEnabled else { return "store enabled=0" }
        let seed = debugT06Seed()
        let ids = all(seed.items, usage: [seed.usage.vaultId: seed.usage])
        let totpLogins = seed.items.filter { $0.item.totp?.isEmpty == false }.count
        do { try await store.replaceCredentialIdentities(ids) } catch { return "store enabled=1 write=failed" }
        let built = ids.compactMap { $0 as? ASOneTimeCodeCredentialIdentity }
        let builtRecords = Set(built.compactMap(\.recordIdentifier)).sorted().joined(separator: ",")
        // The store commits a write asynchronously: read until the identities are there, 8 seconds at most.
        var back: [any ASCredentialIdentity] = [], everything: [any ASCredentialIdentity] = []
        for _ in 0..<16 {
            back = await store.credentialIdentities(forService: nil, credentialIdentityTypes: .oneTimeCode)
            everything = await store.credentialIdentities(forService: nil, credentialIdentityTypes: [.password, .passkey, .oneTimeCode])
            if !back.isEmpty { break }
            try? await Task.sleep(nanoseconds: 500_000_000)
        }
        func text(_ i: any ASCredentialIdentity) -> String {
            [i.serviceIdentifier.identifier, i.user, i.recordIdentifier ?? "", (i as? ASOneTimeCodeCredentialIdentity)?.label ?? ""].joined(separator: " ")
        }
        let leaks = (everything + ids).filter { i in debugT06Secrets.contains { text(i).contains($0) } }.count
        let trashed = everything.filter { ($0.recordIdentifier ?? "").hasSuffix("/t-trash") }.count
        let records = Set(back.compactMap(\.recordIdentifier)).sorted().joined(separator: ",")
        try? await store.replaceCredentialIdentities([])
        return "store enabled=1 written=\(ids.count) builtCodes=\(built.count) builtRecords=\(builtRecords) codes=\(back.count) totpLogins=\(totpLogins) records=\(records) all=\(everything.count) trashed=\(trashed) secrets=\(leaks)"
    }
#endif
}
