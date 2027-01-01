import AuthenticationServices
import Foundation

/// po-i16: the passkeys of the vault, as credential identities in the system store, so QuickType offers Pass for a
/// relying party. Public fields only (relying party, user name, credential id, user handle, a record identifier):
/// the private key of a stored passkey is never decoded (`PassPasskey` has no such property), so it cannot reach the
/// store or a log. Compiled into the app and the AutoFill extension.
enum PasskeyIdentities {
    /// One identity per saved passkey of the given vault items.
    static func build(_ items: [VaultItem]) -> [ASPasskeyCredentialIdentity] {
        var out: [(made: Int64, id: ASPasskeyCredentialIdentity)] = []
        var skipped = 0
        for row in items {
            for p in row.item.passkeys {
                guard let cid = decode(p.credentialId), let handle = decode(p.userHandle) else { skipped += 1; continue }
                out.append((p.created, ASPasskeyCredentialIdentity(relyingPartyIdentifier: p.rpId, userName: p.userName, credentialID: cid,
                                                                   userHandle: handle, recordIdentifier: "\(row.vaultId)/\(row.id)/\(p.id)")))
            }
        }
        #if DEBUG
        if skipped > 0 { debugLog("passkeys skipped=\(skipped) (credential id or user handle not decodable)") }   // a count, never a value
        #endif
        // Two for the same site and user name (a try the site never took leaves one): the older one goes last and ranks lower.
        // The newest keeps rank 0 like every other passkey: iOS compares ranks over all user names of a site.
        out.sort { $0.made > $1.made }
        var seen: Set<String> = []
        for e in out where !seen.insert(e.id.relyingPartyIdentifier + "\n" + e.id.userName).inserted { e.id.rank = -1 }
        return out.map(\.id)
    }

    /// One password identity per website of every login-bearing item (`PassItem.isLoginBearing`): `.domain` = the host
    /// (`Site.host(of:)`), the user name else the title (`identityLabel`, so QuickType never shows a bare site), record
    /// `"<vaultId>/<itemId>"`. `rank` is the ranking rule's (`LoginRank.quickTypeRank`, SiteMatch.swift): a login saved
    /// for a page above one saved for the bare host, then the last use on that host. Public fields only: the password is
    /// never read.
    /// iOS 26.2+: also one `.app` identity per App ID linked to a login (item key `apps`), ranked by the last use in that app,
    /// so QuickType offers the login inside the app; a pick of it fills that record.
    static func buildPasswords(_ items: [VaultItem], usage: [String: LoginUsage], last: LastFill? = nil) -> [ASPasswordCredentialIdentity] {
        var out: [ASPasswordCredentialIdentity] = sites(items, usage: usage, last: last).map { e in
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
    static func buildOneTimeCodes(_ items: [VaultItem], usage: [String: LoginUsage], last: LastFill? = nil) -> [ASOneTimeCodeCredentialIdentity] {
        // iOS offers the code stored first for a website and ignores `rank` (108): the login just filled goes first, the rest in item order.
        let codes = sites(items.filter { $0.item.totp?.isEmpty == false }, usage: usage, last: last)
        return CodeOrder.filledFirst(codes) { $0.rank & RankBoost.bit != 0 }.map { e in
            let id = ASOneTimeCodeCredentialIdentity(serviceIdentifier: ASCredentialServiceIdentifier(identifier: e.host, type: .domain),
                                                     label: e.row.item.identityLabel,
                                                     recordIdentifier: "\(e.row.vaultId)/\(e.row.id)")
            id.rank = e.rank
            return id
        }
    }

    /// The code identities of `host`'s website in item order, for `RankBoost`'s record: lock and the 3 minutes store them again.
    private static func codeEntries(_ items: [VaultItem], usage: [String: LoginUsage], host: String) -> [RankBoost.Entry] {
        sites(items.filter { $0.item.totp?.isEmpty == false }, usage: usage).filter { RankBoost.related($0.host, host) }.map {
            RankBoost.Entry(host: $0.host, record: "\($0.row.vaultId)/\($0.row.id)", label: $0.row.item.identityLabel, code: true, base: $0.rank)
        }
    }

    /// Each login-bearing item once per saved host, with the rank of its deepest saved path on that host.
    /// `last` (pass-ios-launch 105): the login filled in the last 3 minutes ranks above every other login of that site, in the
    /// password and the one-time-code identities alike, so the QuickType bar offers its code on the 2FA page.
    private static func sites(_ items: [VaultItem], usage: [String: LoginUsage], last: LastFill? = nil) -> [(row: VaultItem, host: String, rank: Int)] {
        var out: [(row: VaultItem, host: String, rank: Int)] = []
        for row in items where row.item.isLoginBearing {
            var at: [String: Int] = [:]
            for u in row.item.urls {
                guard Site.isWebsite(u), let host = Site.host(of: u) else { continue }
                let rank = LoginRank.quickTypeRank(savedURL: u, lastUsedHere: usage[row.vaultId]?.lastUsed(itemId: row.id, host: host))
                if let i = at[host] { out[i].rank = max(out[i].rank, rank) } else { at[host] = out.count; out.append((row, host, rank)) }
            }
        }
        if let last {
            for i in out.indices where out[i].row.id == last.itemId && out[i].row.vaultId == last.vaultId && RankBoost.related(out[i].host, last.host) {
                out[i].rank = RankBoost.boosted(out[i].rank)
            }
        }
        return out
    }

    /// Every identity of the given items (trashed and deleted ones are already gone: `Decode.items` drops them).
    static func all(_ items: [VaultItem], usage: [String: LoginUsage], last: LastFill? = LastFill.current(host: "")) -> [any ASCredentialIdentity] {
        buildPasswords(items, usage: usage, last: last) + buildOneTimeCodes(items, usage: usage, last: last) + build(items)
    }

    /// Replaces the store's identities (passwords, one-time codes and passkeys, ONE write) with the unlocked vaults'. The
    /// extension calls it after it saved something and when a QuickType pick names a login that is gone. The vault list
    /// is read fresh each time, so a left vault's logins drop out, and every vault is pulled. The app uses `write` with
    /// the list it already loaded.
    static func sync(session s: PassSession) async {
        await write(session: s) {
            try await Task.detached(priority: .utility) {
                let vaults = try Decode.vaults(try s.listVaults())
                if vaults.isEmpty, !s.isLocal(), PassKnown.load()?.state != .full, !VaultRowsCache.mine(ItemCache.vaults()).isEmpty {
                    throw FetchError.Network(message: PassKnown.code)   // an ended plan: iOS keeps its suggestions, nothing is written over
                }
                var all: [VaultItem] = []
                for v in vaults {
                    if s.isLocal() {
                        all += try Decode.items(try s.pullItems(vaultId: v.id, since: 0), vault: v.id)
                    } else {
                        // Only what changed since the copy; a vault that gives no answer throws, so nothing is written.
                        let pulled = try ItemCache.pull(session: s, vaultId: v.id, shown: nil, live: true)
                        pulled.persist()
                        all += pulled.items
                    }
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
        let (ids, codes): ([any ASCredentialIdentity], [RankBoost.Entry]?) = await Task.detached(priority: .utility) {
            var usage: [String: LoginUsage] = [:]
            for v in Set(items.map(\.vaultId)) { usage[v] = LoginUsage.load(session: s, vaultId: v) }
            let last = LastFill.current(host: "")
            return (all(items, usage: usage, last: last), last.map { codeEntries(items, usage: usage, host: $0.host) })
        }.value
        await enqueue(ids, ifGeneration: g).value
        if let codes {   // the raise is still in the set above; the app ends it too, as iOS may have stopped the extension by then
            RankBoost.keep(codes: codes)
            Task.detached { try? await Task.sleep(for: .seconds(LastFill.ttl + 1)); await RankBoost.lowerIfExpired() }
        }
        else if LastFill.current(host: "") == nil { RankBoost.forget() }   // the full set above carries no raise any more
    }

    /// Voids every sync that started before now. Synchronous, so `lock()` can call it before anything else.
    static func invalidate() {
        gate.lock(); generation += 1
        let prev = tail
        // Lock: the last-fill raise ends with it (the identities stay). In the write queue, so a sign-out's clear lands behind it.
        tail = Task.detached { await prev?.value; await RankBoost.lower() }
        gate.unlock()
    }

    /// Sign-out, hand-off, remove-vault and AutoFill switched off: nothing of the vault stays in the system store (every
    /// identity type: passwords, one-time codes, passkeys). Not on lock (Guus 2026-11-27).
    /// Returns after the clear is queued (synchronously), so any later write lands behind it; await the task to wait for it.
    @discardableResult static func startClear() -> Task<Void, Never> { RankBoost.forget(); return enqueue([], ifGeneration: nil) }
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

/// pass-ios-launch 105: after a password fill the QuickType bar must offer the code of the login just used, not another
/// login of the same site. iOS ranks the one-time-code identities itself, by `rank`, and the extension used to write only
/// `LastFill` (read by Pass's own sheet), so the bar kept the order of the last full sync. `raise` rewrites, in the one place
/// iOS reads, the password and code identity of the filled login with bit 30 set (above every `quickTypeRank`, which fits
/// 30 bits) and lowers the login raised before. It needs no unlocked vault: the identity's public fields (host, label,
/// record, rank) come from the picked row and are kept in the app group (no password, no secret) so `lower` can put the
/// ranks back after 3 minutes, on lock, and `forget` drops them at sign-out. A full sync (`all`) applies the same rule
/// from `LastFill`, so it never undoes a raise early nor keeps one late.
nonisolated enum RankBoost {
    static let bit = 1 << 30

    struct Entry: Codable, Equatable { var host: String; var record: String; var label: String; var code: Bool; var base: Int }
    /// `codes`: every code identity of the site in item order, so `lower` can store that order again (108).
    struct Stored: Codable, Equatable { var entries: [Entry]; var at: TimeInterval; var codes: [Entry]? }

    static func boosted(_ rank: Int) -> Int { rank | bit }

    /// Same site rule as `LastFill.current`: the saved host, a subdomain of it, or its parent.
    static func related(_ a: String, _ b: String) -> Bool {
        let x = a.lowercased(), y = b.lowercased()
        return !x.isEmpty && !y.isEmpty && (x == y || x.hasSuffix("." + y) || y.hasSuffix("." + x))
    }

    /// The identities the filled login has for this site: one per saved website host that matches `host` (the identity's
    /// `.domain` is the saved host, not the asking page's), ranked as a just-used login.
    static func entries(record: String, label: String, code: Bool, urls: [String], host: String, now: Date) -> [Entry] {
        var at: [String: Int] = [:]
        for u in urls {
            guard let h = Site.host(of: u), related(h, host) else { continue }
            let rank = LoginRank.quickTypeRank(savedURL: u, lastUsedHere: now)
            at[h] = max(at[h] ?? 0, rank)
        }
        return at.keys.sorted().map { Entry(host: $0, record: record, label: label, code: code, base: at[$0] ?? 0) }
    }

    static func identities(_ entries: [Entry], raised: Bool) -> [any ASCredentialIdentity] {
        var out: [any ASCredentialIdentity] = []
        for e in entries {
            let sid = ASCredentialServiceIdentifier(identifier: e.host, type: .domain)
            let pw = ASPasswordCredentialIdentity(serviceIdentifier: sid, user: e.label, recordIdentifier: e.record)
            pw.rank = raised ? boosted(e.base) : e.base
            out.append(pw)
            if e.code {
                let c = ASOneTimeCodeCredentialIdentity(serviceIdentifier: sid, label: e.label, recordIdentifier: e.record)
                c.rank = raised ? boosted(e.base) : e.base
                out.append(c)
            }
        }
        return out
    }

    private static func defaults() -> UserDefaults? { UserDefaults(suiteName: GroupStorage.groupId) }

    static func load(in d: UserDefaults? = defaults()) -> Stored? {
        d?.data(forKey: LastFill.rankKey).flatMap { try? JSONDecoder().decode(Stored.self, from: $0) }
    }
    private static func store(_ s: Stored?, in d: UserDefaults?) {
        if let s, let data = try? JSONEncoder().encode(s) { d?.set(data, forKey: LastFill.rankKey) } else { d?.removeObject(forKey: LastFill.rankKey) }
    }
    /// Drops the record without touching the store (sign-out / AutoFill off clear the store themselves).
    static func forget(in d: UserDefaults? = defaults()) { d?.removeObject(forKey: LastFill.rankKey) }

    /// The system-store write; a test swaps it for a recorder.
    nonisolated(unsafe) static var saver: ([any ASCredentialIdentity]) async throws -> Void = {
        try await ASCredentialIdentityStore.shared.saveCredentialIdentities($0)
    }
    nonisolated(unsafe) static var isEnabled: () async -> Bool = { await ASCredentialIdentityStore.shared.state().isEnabled }

    /// A password fill of the login `record` on `host`: raise its identities, lower the ones raised before (another login of the site).
    static func raise(record: String, label: String, code: Bool, urls: [String], host: String, codes: [Entry]? = nil, now: Date = .now, in d: UserDefaults? = defaults()) async {
        guard !host.isEmpty else { return }
        let new = entries(record: record, label: label, code: code, urls: urls, host: host, now: now)
        guard !new.isEmpty else { return }
        let old = (load(in: d)?.entries ?? []).filter { o in !new.contains { $0.host == o.host && $0.record == o.record } }
        store(Stored(entries: new, at: now.timeIntervalSince1970, codes: codes), in: d)
        guard await isEnabled() else { return }
        try? await saver(identities(old, raised: false) + identities(new, raised: true))
    }

    /// The app wrote the full set during a raise: its item order is the newest one.
    static func keep(codes: [Entry], in d: UserDefaults? = defaults()) {
        guard var s = load(in: d) else { return }
        s.codes = codes
        store(s, in: d)
    }

    /// Puts the raised ranks and the codes' item order back, and forgets the record.
    static func lower(in d: UserDefaults? = defaults()) async {
        guard let s = load(in: d) else { return }
        store(nil, in: d)
        guard await isEnabled() else { return }
        try? await saver(identities(s.entries, raised: false))
        if let codes = s.codes { await CodeOrder.store(codes, first: nil) }
    }

    /// Lowers once the raise is 3 minutes old (the extension and the app call it when they start; the extension also
    /// schedules it 3 minutes after a fill for as long as its process lives).
    static func lowerIfExpired(now: Date = .now, in d: UserDefaults? = defaults()) async {
        guard let s = load(in: d), now.timeIntervalSince1970 - s.at >= LastFill.ttl || now.timeIntervalSince1970 < s.at else { return }
        await lower(in: d)
    }

    /// For the extension's fill: waits (at most `timeout`) so the identities are written before the fill is handed over.
    static func raiseAndWait(record: String, label: String, code: Bool, urls: [String], host: String, codes: [Entry], timeout: TimeInterval) {
        let sem = DispatchSemaphore(value: 0)
        Task.detached { await raise(record: record, label: label, code: code, urls: urls, host: host, codes: codes); sem.signal() }
        _ = sem.wait(timeout: .now() + timeout)
    }
}

/// pass-ios-launch 108: the bar above the keyboard offers ONE one-time code, and iOS 26.5 takes the identity stored first for the
/// website: it ignores `rank` there (it honours it for passwords), and saving an identity that exists updates it in place. So
/// `RankBoost`'s raise never moved the code, and the bar kept offering another account's. The one order rule, for the app's full
/// write and the extension's fill: the filled login's code first (3 minutes), the others in item order. Public fields only, no secret.
nonisolated enum CodeOrder {
    static func filledFirst<T>(_ codes: [T], isFilled: (T) -> Bool) -> [T] { codes.filter(isFilled) + codes.filter { !isFilled($0) } }

    /// Stores a website's codes again in the order they must have: removed, then saved. `first` is the filled login's record.
    static func store(_ codes: [RankBoost.Entry], first: String?) async {
        let store = ASCredentialIdentityStore.shared
        guard await store.state().isEnabled else { return }
        for group in Dictionary(grouping: codes, by: \.host).values where group.count > 1 {
            let ids: [any ASCredentialIdentity] = filledFirst(group) { $0.record == first }.map { e in
                let c = ASOneTimeCodeCredentialIdentity(serviceIdentifier: ASCredentialServiceIdentifier(identifier: e.host, type: .domain),
                                                        label: e.label, recordIdentifier: e.record)
                c.rank = e.record == first ? RankBoost.boosted(e.base) : e.base
                return c
            }
            guard (try? await store.removeCredentialIdentities(ids)) != nil else { continue }
            // A removed code must come back: one more try when the save fails.
            if (try? await store.saveCredentialIdentities(ids)) == nil { try? await store.saveCredentialIdentities(ids) }
        }
    }
}
